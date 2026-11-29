//! `owlypost send`: finds a receiver, sends, and follows the transfer.

use std::io::IsTerminal;
use std::path::PathBuf;
use std::time::Duration;

use futures_util::StreamExt;
use owlypost_common::client::{
    DaemonProxy, PeerFoundStream, PeerLostStream, error_message, not_running,
};
use owlypost_common::compat::{self, Blocker};

use crate::Outcome;
use crate::picker::{self, Peer};

/// How long each `Browse` lasts. It is renewed while the user chooses.
pub const BROWSE_SECONDS: u32 = 60;

/// How long `--to` looks for its receiver.
const FIND_TIMEOUT: Duration = Duration::from_secs(30);

/// How long the outcome of a cancel can take before giving up on it.
const CANCEL_TIMEOUT: Duration = Duration::from_secs(10);

pub async fn run(files: Vec<PathBuf>, to: Option<String>) -> Outcome {
    let files = match absolute(files) {
        Ok(files) => files,
        Err(message) => return fail(Outcome::Usage, &message),
    };
    let interactive = std::io::stdin().is_terminal() && std::io::stderr().is_terminal();
    if to.is_none() && !interactive {
        return fail(
            Outcome::Usage,
            "No terminal to choose a device in: use --to NAME.",
        );
    }

    let daemon = match connect().await {
        Ok(daemon) => daemon,
        Err(outcome) => return outcome,
    };
    // Subscribe before browsing, so that no receiver is missed.
    let (mut found, mut lost) = match subscribe_peers(&daemon).await {
        Ok(streams) => streams,
        Err(e) => return fail(Outcome::Failed, &error_message(&e)),
    };
    if let Err(e) = daemon.browse(BROWSE_SECONDS).await {
        return fail(Outcome::Failed, &error_message(&e));
    }

    let peer = match &to {
        Some(name) => find(&mut found, name).await,
        None => match picker::pick(&daemon, &mut found, &mut lost).await {
            Ok(Some(peer)) => Ok(peer),
            Ok(None) => Err(Outcome::Cancelled),
            Err(e) => Err(fail(Outcome::Failed, &e.to_string())),
        },
    };
    let peer = match peer {
        Ok(peer) => peer,
        Err(outcome) => {
            let _ = daemon.browse(0).await;
            return outcome;
        }
    };
    send(&daemon, &files, &peer).await
}

/// The daemon, once it is known to be able to send.
async fn connect() -> Result<DaemonProxy<'static>, Outcome> {
    let connection = zbus::Connection::session()
        .await
        .map_err(|e| fail(Outcome::Failed, &e.to_string()))?;
    let daemon = DaemonProxy::new(&connection)
        .await
        .map_err(|e| fail(Outcome::Failed, &e.to_string()))?;
    match daemon.compatibility().await {
        Ok(state) if state == compat::READY => Ok(daemon),
        Ok(state) => match compat::blocker(&state) {
            Some(blocker) => Err(blocked(&blocker)),
            // A word this version doesn't know: let the daemon tell.
            None => Ok(daemon),
        },
        Err(e) if not_running(&e) => Err(blocked(
            &compat::blocker(compat::NOT_RUNNING).expect("NOT_RUNNING has a blocker"),
        )),
        Err(e) => Err(fail(Outcome::Failed, &error_message(&e))),
    }
}

async fn subscribe_peers(
    daemon: &DaemonProxy<'_>,
) -> zbus::Result<(PeerFoundStream, PeerLostStream)> {
    Ok((
        daemon.receive_peer_found().await?,
        daemon.receive_peer_lost().await?,
    ))
}

/// Waits for the receiver called `name`.
async fn find(found: &mut PeerFoundStream, name: &str) -> Result<Peer, Outcome> {
    eprintln!("Looking for {}...", picker::clean(name));
    let search = async {
        while let Some(signal) = found.next().await {
            let Ok(args) = signal.args() else { continue };
            if matches_name(args.name, name) {
                return Ok(Peer::new(args.id, args.name, args.model));
            }
        }
        Err(fail(Outcome::Failed, "The OwlyPost service stopped."))
    };
    tokio::select! {
        result = tokio::time::timeout(FIND_TIMEOUT, search) => match result {
            Ok(result) => result,
            Err(_) => {
                Err(fail(
                    Outcome::NotFound,
                    &format!(
                        "No device called {} was found. Check that it is unlocked, \
                         with its screen on, and that AirDrop is set to Everyone for 10 Minutes.",
                        picker::clean(name)
                    ),
                ))
            }
        },
        _ = tokio::signal::ctrl_c() => Err(Outcome::Cancelled),
    }
}

/// Whether a receiver's `announced` name is exactly the `wanted` one: a
/// name that only looks alike must not get the files.
fn matches_name(announced: &str, wanted: &str) -> bool {
    announced == wanted
}

/// Sends `files` to `peer` and follows the transfer to its end.
async fn send(daemon: &DaemonProxy<'_>, files: &[String], peer: &Peer) -> Outcome {
    let streams = async {
        Ok::<_, zbus::Error>((
            daemon.receive_send_accepted().await?,
            daemon.receive_send_declined().await?,
            daemon.receive_send_done().await?,
            daemon.receive_send_failed().await?,
        ))
    };
    let (mut accepted, mut declined, mut done, mut failed) = match streams.await {
        Ok(streams) => streams,
        Err(e) => return fail(Outcome::Failed, &error_message(&e)),
    };
    let paths: Vec<&str> = files.iter().map(String::as_str).collect();
    let sent = daemon.send(&paths, &peer.id).await;
    // The transfer doesn't need browsing.
    let _ = daemon.browse(0).await;
    let id = match sent {
        Ok(id) => id,
        Err(e) => return fail(Outcome::Failed, &error_message(&e)),
    };

    let name = &peer.name;
    eprintln!("Waiting for {name} to accept...");
    let mut cancelling = false;
    let cancel_timeout = tokio::time::sleep(Duration::MAX);
    tokio::pin!(cancel_timeout);
    loop {
        tokio::select! {
            signal = accepted.next() => match signal {
                Some(s) if s.args().is_ok_and(|a| a.id == id) => {
                    if !cancelling {
                        eprintln!("Sending to {name}...");
                    }
                }
                Some(_) => {}
                None => return stopped(),
            },
            signal = declined.next() => match signal {
                Some(s) if s.args().is_ok_and(|a| a.id == id) => {
                    eprintln!("{name} declined.");
                    return Outcome::Declined;
                }
                Some(_) => {}
                None => return stopped(),
            },
            signal = done.next() => match signal {
                Some(s) if s.args().is_ok_and(|a| a.id == id) => {
                    eprintln!("Sent to {name}.");
                    return Outcome::Sent;
                }
                Some(_) => {}
                None => return stopped(),
            },
            signal = failed.next() => match signal {
                Some(s) => {
                    let Ok(args) = s.args() else { continue };
                    if args.id != id {
                        continue;
                    }
                    if cancelling {
                        eprintln!("Cancelled.");
                        return Outcome::Cancelled;
                    }
                    return fail(Outcome::Failed, &format!("Not sent: {}", args.reason));
                }
                None => return stopped(),
            },
            _ = tokio::signal::ctrl_c() => {
                if cancelling {
                    // A second Ctrl-C: don't wait any longer.
                    return Outcome::Cancelled;
                }
                cancelling = true;
                eprintln!("Cancelling...");
                if let Err(e) = daemon.cancel(id).await {
                    // Most likely the transfer ended meanwhile: its
                    // outcome is on its way.
                    eprintln!("owlypost: {}", error_message(&e));
                }
                cancel_timeout
                    .as_mut()
                    .reset(tokio::time::Instant::now() + CANCEL_TIMEOUT);
            },
            () = &mut cancel_timeout => return Outcome::Cancelled,
        }
    }
}

/// The paths the daemon wants: absolute and in UTF-8.
fn absolute(files: Vec<PathBuf>) -> Result<Vec<String>, String> {
    files
        .into_iter()
        .map(|file| {
            if !file.exists() {
                return Err(format!("{}: no such file or folder.", file.display()));
            }
            let path =
                std::path::absolute(&file).map_err(|e| format!("{}: {e}", file.display()))?;
            path.into_os_string()
                .into_string()
                .map_err(|_| format!("{}: the name is not valid UTF-8.", file.display()))
        })
        .collect()
}

fn blocked(blocker: &Blocker) -> Outcome {
    match &blocker.help {
        Some(help) => eprintln!("owlypost: {}\nSee {help}", blocker.reason),
        None => eprintln!("owlypost: {}", blocker.reason),
    }
    Outcome::Failed
}

fn stopped() -> Outcome {
    fail(Outcome::Failed, "The OwlyPost service stopped.")
}

fn fail(outcome: Outcome, message: &str) -> Outcome {
    eprintln!("owlypost: {message}");
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_match_exactly() {
        assert!(matches_name("iPhone A12", "iPhone A12"));
        assert!(!matches_name("iPhone A12", "iphone a12"));
        assert!(!matches_name("iPhone A12 ", "iPhone A12"));
        assert!(!matches_name("iPhone A12", "iPhone"));
    }

    #[test]
    fn relative_paths_become_absolute() {
        let dir = std::env::current_dir().unwrap();
        let files = absolute(vec![PathBuf::from("Cargo.toml")]).unwrap();
        assert_eq!(files, [dir.join("Cargo.toml").to_str().unwrap()]);
    }

    #[test]
    fn missing_files_are_refused() {
        let e = absolute(vec![PathBuf::from("no-such-file")]).unwrap_err();
        assert!(e.contains("no such file"));
    }
}
