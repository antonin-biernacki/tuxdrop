//! `tuxdrop send`: finds a receiver, sends files, a link or a text, and
//! follows the transfer.

use std::io::IsTerminal;
use std::path::PathBuf;
use std::time::Duration;

use tokio::signal::unix::{Signal, SignalKind, signal};

use futures_util::StreamExt;
use tuxdrop_common::client::{DaemonProxy, PeerFoundStream, PeerLostStream};
use tuxdrop_common::i18n::gettext;

use crate::Outcome;
use crate::daemon::{self, fail, stopped};
use crate::picker::{self, Peer};

/// How long each `Browse` lasts. It is renewed while the user chooses.
pub const BROWSE_SECONDS: u32 = 60;

/// How long `--to` looks for its receiver.
const FIND_TIMEOUT: Duration = Duration::from_secs(30);
/// How long `--to` waits, once its receiver answered, for another device
/// with the same name.
const SAME_NAME_WAIT: Duration = Duration::from_secs(2);

/// How long the outcome of a cancel can take before giving up on it.
const CANCEL_TIMEOUT: Duration = Duration::from_secs(10);

/// What to send, as given on the command line.
pub enum What {
    Files(Vec<PathBuf>),
    Url(String),
    /// The text, or `-` to read it from the standard input.
    Text(String),
}

/// What to send, checked before looking for a receiver.
enum Prepared {
    /// Absolute paths, opened when sending.
    Files(Vec<String>),
    Url(String),
    /// The text in a file in memory, with its name.
    Text(Vec<(String, std::fs::File)>),
}

fn prepare(what: What) -> Result<Prepared, String> {
    Ok(match what {
        What::Files(files) => Prepared::Files(absolute(files)?),
        What::Url(url) => Prepared::Url(tuxdrop_common::share::check_url(&url)?),
        What::Text(text) => {
            let text = if text == "-" { read_stdin()? } else { text };
            Prepared::Text(vec![tuxdrop_common::share::text_file(&text)?])
        }
    })
}

/// The standard input, as text, refused when longer than a text sent.
fn read_stdin() -> Result<String, String> {
    use std::io::Read;
    let limit = tuxdrop_common::share::MAX_TEXT_BYTES as u64;
    let mut bytes = Vec::new();
    std::io::stdin()
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > limit {
        return Err(tuxdrop_common::share::too_long());
    }
    String::from_utf8(bytes).map_err(|_| gettext("The standard input is not text in UTF-8."))
}

pub async fn run(what: What, to: Option<String>, yes: bool) -> Outcome {
    let prepared = match prepare(what) {
        Ok(prepared) => prepared,
        Err(message) => return fail(Outcome::Usage, &message),
    };
    let interactive = std::io::stdin().is_terminal() && std::io::stderr().is_terminal();
    if to.is_none() && !interactive {
        return fail(
            Outcome::Usage,
            &gettext("No terminal to choose a device in. Use --to NAME."),
        );
    }

    let daemon = match daemon::ready().await {
        Ok(daemon) => daemon,
        Err(outcome) => return outcome,
    };
    if let Err(outcome) = daemon::bluetooth_ready(&daemon).await {
        return outcome;
    }
    if let Err(outcome) =
        daemon::confirm_wifi(&daemon, tuxdrop_common::wifi::WHILE_SENDING, yes).await
    {
        return outcome;
    }
    // Subscribe before browsing, so that no receiver is missed.
    let (mut found, mut lost) = match subscribe_peers(&daemon).await {
        Ok(streams) => streams,
        Err(e) => return daemon::failed(&e),
    };
    if let Err(e) = daemon.browse(BROWSE_SECONDS).await {
        return daemon::failed(&e);
    }
    // From now on, Ctrl-C is caught to give back what was asked. A single
    // stream keeps a Ctrl-C that comes between two waits.
    let mut interrupt = match signal(SignalKind::interrupt()) {
        Ok(interrupt) => interrupt,
        Err(e) => {
            let _ = daemon.browse(0).await;
            return fail(Outcome::Failed, &e.to_string());
        }
    };
    // Those an earlier browse, still running, already found.
    let known = match daemon.peers().await {
        Ok(known) => known,
        Err(e) => {
            let _ = daemon.browse(0).await;
            return daemon::failed(&e);
        }
    };

    let peer = match &to {
        Some(name) => find(&known, &mut found, &mut interrupt, name).await,
        None => match picker::pick(&daemon, &known, &mut found, &mut lost).await {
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
    send(&daemon, &prepared, &peer, &mut interrupt).await
}

async fn subscribe_peers(
    daemon: &DaemonProxy<'_>,
) -> zbus::Result<(PeerFoundStream, PeerLostStream)> {
    Ok((
        daemon.receive_peer_found().await?,
        daemon.receive_peer_lost().await?,
    ))
}

/// The receiver called `name`: among the `known` ones, or the first to
/// answer. Names are not checked by anyone: a device can take another's.
/// So once one answers, the others have a moment to answer too, and two
/// devices with that name are refused rather than picked from.
async fn find(
    known: &[(String, String, String)],
    found: &mut PeerFoundStream,
    interrupt: &mut Signal,
    name: &str,
) -> Result<Peer, Outcome> {
    let mut matches: Vec<Peer> = known
        .iter()
        .filter(|p| matches_name(&p.1, name))
        .map(|(id, announced, model)| Peer::new(id, announced, model))
        .collect();
    if matches.is_empty() {
        eprintln!(
            "{}",
            gettext("Looking for {name}...")
                .replace("{name}", &tuxdrop_common::client::clean(name))
        );
    }
    let mut next = async || {
        while let Some(signal) = found.next().await {
            let Ok(args) = signal.args() else { continue };
            if matches_name(args.name, name) {
                return Some(Peer::new(args.id, args.name, args.model));
            }
        }
        None
    };
    if matches.is_empty() {
        tokio::select! {
            result = tokio::time::timeout(FIND_TIMEOUT, next()) => match result {
                Ok(Some(peer)) => matches.push(peer),
                Ok(None) => return Err(stopped()),
                Err(_) => return Err(fail(Outcome::NotFound, &not_found(name))),
            },
            _ = interrupt.recv() => return Err(Outcome::Cancelled),
        }
    }
    let others = async {
        while let Some(peer) = next().await {
            matches.push(peer);
        }
    };
    tokio::select! {
        _ = tokio::time::timeout(SAME_NAME_WAIT, others) => {}
        _ = interrupt.recv() => return Err(Outcome::Cancelled),
    }
    let first = matches.swap_remove(0);
    if matches.iter().any(|p| p.id != first.id) {
        return Err(fail(Outcome::Failed, &same_name(name)));
    }
    Ok(first)
}

/// Whether a receiver's `announced` name, as `tuxdrop devices` shows it,
/// is exactly the `wanted` one: a name that only looks alike must not get
/// the files.
fn matches_name(announced: &str, wanted: &str) -> bool {
    let shown = tuxdrop_common::client::clean(announced);
    !shown.is_empty() && shown == wanted
}

/// Sends to `peer` and follows the transfer to its end.
async fn send(
    daemon: &DaemonProxy<'_>,
    prepared: &Prepared,
    peer: &Peer,
    interrupt: &mut Signal,
) -> Outcome {
    let streams = async {
        Ok::<_, zbus::Error>((
            daemon.receive_send_accepted().await?,
            daemon.receive_send_progress().await?,
            daemon.receive_send_declined().await?,
            daemon.receive_send_done().await?,
            daemon.receive_send_failed().await?,
            daemon.inner().receive_owner_changed().await?,
        ))
    };
    let (mut accepted, mut progress, mut declined, mut done, mut failed, mut owner) =
        match streams.await {
            Ok(streams) => streams,
            Err(e) => return daemon::failed(&e),
        };
    let sent = match prepared {
        Prepared::Files(files) => match tuxdrop_common::client::open_files(files) {
            Ok(opened) => {
                daemon
                    .send(&tuxdrop_common::client::send_args(&opened), &peer.id)
                    .await
            }
            Err(message) => {
                let _ = daemon.browse(0).await;
                return fail(Outcome::Failed, &message);
            }
        },
        Prepared::Url(url) => daemon.send_urls(&[url.as_str()], &peer.id).await,
        Prepared::Text(text) => {
            daemon
                .send(&tuxdrop_common::client::send_args(text), &peer.id)
                .await
        }
    };
    // The transfer doesn't need browsing.
    let _ = daemon.browse(0).await;
    let id = match sent {
        Ok(id) => id,
        Err(e) => return daemon::failed(&e),
    };

    let name = &peer.name;
    eprintln!(
        "{}",
        gettext("Waiting for {name} to accept...").replace("{name}", name)
    );
    // The progress shows on one line that updates, only in a terminal.
    let mut line = Line {
        live: std::io::stderr().is_terminal(),
        open: false,
    };
    let mut cancelling = false;
    let cancel_timeout = tokio::time::sleep(Duration::MAX);
    tokio::pin!(cancel_timeout);
    loop {
        tokio::select! {
            // In order: what the daemon said before it stopped comes first.
            biased;
            signal = accepted.next() => match signal {
                Some(s) if s.args().is_ok_and(|a| a.id == id) => {
                    if !cancelling {
                        line.update(&sending_to(name));
                    }
                }
                Some(_) => {}
                None => return stopped(),
            },
            signal = progress.next() => match signal {
                Some(s) => {
                    let Ok(args) = s.args() else { continue };
                    if args.id == id && !cancelling && line.live {
                        line.update(&sending_progress(name, args.sent, args.total));
                    }
                }
                None => return stopped(),
            },
            signal = declined.next() => match signal {
                Some(s) if s.args().is_ok_and(|a| a.id == id) => {
                    line.end();
                    eprintln!("{}", declined_by(name));
                    return Outcome::Declined;
                }
                Some(_) => {}
                None => return stopped(),
            },
            signal = done.next() => match signal {
                Some(s) if s.args().is_ok_and(|a| a.id == id) => {
                    line.replace(&sent_to(name));
                    return Outcome::Success;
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
                    line.end();
                    if cancelling {
                        eprintln!("{}", gettext("Cancelled."));
                        return Outcome::Cancelled;
                    }
                    return fail(
                        Outcome::Failed,
                        &not_sent(args.reason),
                    );
                }
                None => return stopped(),
            },
            // It crashed, or was stopped: the transfer went with it.
            Some(None) = owner.next() => {
                line.end();
                return stopped();
            },
            _ = interrupt.recv() => {
                if cancelling {
                    // A second Ctrl-C: don't wait any longer.
                    return Outcome::Cancelled;
                }
                cancelling = true;
                line.end();
                eprintln!("{}", gettext("Cancelling..."));
                if let Err(e) = daemon.cancel(id).await {
                    // Most likely the transfer ended meanwhile: its
                    // outcome is on its way.
                    eprintln!("tuxdrop: {}", tuxdrop_common::client::error_message(&e));
                }
                cancel_timeout
                    .as_mut()
                    .reset(tokio::time::Instant::now() + CANCEL_TIMEOUT);
            },
            () = &mut cancel_timeout => return Outcome::Cancelled,
        }
    }
}

/// The line that says how the transfer goes. In a terminal it is written
/// over as the transfer goes; elsewhere each message is a line of its own.
struct Line {
    live: bool,
    /// A message without its line break is on screen.
    open: bool,
}

impl Line {
    /// Shows `text` in place of the last message, in a terminal.
    fn update(&mut self, text: &str) {
        use std::io::Write;
        if self.live {
            // Back to the start of the line, which is cleared.
            eprint!("\r\x1b[K{text}");
            let _ = std::io::stderr().flush();
            self.open = true;
        } else {
            eprintln!("{text}");
        }
    }

    /// Ends the line, so that the next message has its own.
    fn end(&mut self) {
        if self.open {
            eprintln!();
            self.open = false;
        }
    }

    /// Writes `text` over the last message, and ends the line.
    fn replace(&mut self, text: &str) {
        if self.open {
            eprintln!("\r\x1b[K{text}");
            self.open = false;
        } else {
            eprintln!("{text}");
        }
    }
}

// The messages said inside `tokio::select!`, which xgettext doesn't read.

fn same_name(name: &str) -> String {
    gettext("Several devices are called {name}. Run the command without --to to choose one in the list.")
        .replace("{name}", &tuxdrop_common::client::clean(name))
}

fn not_found(name: &str) -> String {
    gettext("No device called {name} was found. {check}")
        .replace("{name}", &tuxdrop_common::client::clean(name))
        .replace("{check}", &gettext(picker::CHECK))
}

fn sending_to(name: &str) -> String {
    gettext("Sending to {name}...").replace("{name}", name)
}

fn sent_to(name: &str) -> String {
    gettext("Sent to {name}.").replace("{name}", name)
}

/// "Sending to X... 42 % (12.3 / 29.1 MB)"
fn sending_progress(name: &str, sent: u64, total: u64) -> String {
    format!(
        "{} {}",
        sending_to(name),
        tuxdrop_common::text::progress(sent, total)
    )
}

fn declined_by(name: &str) -> String {
    gettext("{name} declined.").replace("{name}", name)
}

fn not_sent(reason: &str) -> String {
    gettext("Not sent: {reason}").replace("{reason}", &tuxdrop_common::client::clean(reason))
}

/// The files to send, absolute and in UTF-8, and not folders, which can't
/// be sent yet. They are opened when sending.
fn absolute(files: Vec<PathBuf>) -> Result<Vec<String>, String> {
    if files.len() > tuxdrop_common::client::MAX_FILES {
        return Err(tuxdrop_common::client::too_many(files.len()));
    }
    files
        .into_iter()
        .map(|file| {
            if !file.exists() {
                return Err(gettext("{file}: no such file or folder.")
                    .replace("{file}", &file.display().to_string()));
            }
            if file.is_dir() {
                return Err(gettext(
                    "{name} is a folder. Folders can't be sent yet. Send the files in it.",
                )
                .replace("{name}", &file.display().to_string()));
            }
            if !file.is_file() {
                return Err(
                    gettext("{name} is not a file.").replace("{name}", &file.display().to_string())
                );
            }
            let path =
                std::path::absolute(&file).map_err(|e| format!("{}: {e}", file.display()))?;
            path.into_os_string().into_string().map_err(|_| {
                gettext("{file}: the name is not valid UTF-8.")
                    .replace("{file}", &file.display().to_string())
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_match_exactly() {
        assert!(matches_name("My iPhone", "My iPhone"));
        assert!(!matches_name("My iPhone", "my iphone"));
        assert!(!matches_name("My iPhone", "My"));
    }

    #[test]
    fn names_match_as_devices_shows_them() {
        assert!(matches_name("My iPhone ", "My iPhone"));
        assert!(matches_name("My\u{7} iPhone", "My iPhone"));
        assert!(!matches_name("\u{7}", ""));
    }

    #[test]
    fn relative_paths_become_absolute() {
        let dir = std::env::current_dir().unwrap();
        let files = absolute(vec![PathBuf::from("Cargo.toml")]).unwrap();
        assert_eq!(files, [dir.join("Cargo.toml").to_str().unwrap()]);
    }

    #[test]
    fn folders_are_refused() {
        let e = absolute(vec![PathBuf::from("src")]).unwrap_err();
        assert!(e.contains("Folders can't be sent yet"), "{e}");
    }

    #[test]
    fn missing_files_are_refused() {
        let e = absolute(vec![PathBuf::from("no-such-file")]).unwrap_err();
        assert!(e.contains("no such file"));
    }
}
