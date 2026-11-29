//! The window's side of the daemon. It runs on the tokio runtime, which
//! zbus needs, and talks with the window through channels.

use std::time::Duration;

use async_channel::{Receiver, Sender};
use futures_util::StreamExt;
use owlypost_common::client::{DaemonProxy, Kind, clean, error_message, not_running};
use owlypost_common::compat::{self, Blocker};

/// How long each `Browse` lasts. It is renewed while the window is open.
const BROWSE_SECONDS: u32 = 60;

/// How often to renew the browse.
const RENEW_EVERY: Duration = Duration::from_secs(BROWSE_SECONDS as u64 / 2);

/// A receiver found by browsing. `name` is ready to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peer {
    pub id: String,
    pub name: String,
    pub kind: Kind,
}

impl Peer {
    pub fn new(id: &str, name: &str, model: &str) -> Peer {
        let name = clean(name);
        Peer {
            id: id.to_owned(),
            name: if name.is_empty() {
                "Unnamed device".to_owned()
            } else {
                name
            },
            kind: Kind::from_model(model),
        }
    }
}

/// What the daemon says, for the window.
#[derive(Debug)]
pub enum Event {
    /// The radio can't be used.
    Blocked(Blocker),
    /// Something failed: the daemon's message.
    Failed(String),
    Found(Peer),
    Lost(String),
    /// The transfer started.
    Sending,
}

/// What the window asks.
#[derive(Debug)]
pub enum Command {
    Send {
        files: Vec<String>,
        receiver: String,
    },
    /// The window closes: stop browsing.
    Close,
}

/// Browses until the window closes, and sends when asked.
pub async fn run(events: Sender<Event>, commands: Receiver<Command>) {
    if let Err(event) = session(&events, &commands).await {
        let _ = events.send(event).await;
        // Wait for the window to close, so that browsing stops if it began.
        while let Ok(command) = commands.recv().await {
            if matches!(command, Command::Close) {
                break;
            }
        }
    }
}

async fn session(events: &Sender<Event>, commands: &Receiver<Command>) -> Result<(), Event> {
    let connection = zbus::Connection::session()
        .await
        .map_err(|e| Event::Failed(e.to_string()))?;
    let daemon = DaemonProxy::new(&connection)
        .await
        .map_err(|e| failed(&e))?;
    match daemon.compatibility().await {
        Ok(state) if state == compat::READY => {}
        Ok(state) => {
            if let Some(blocker) = compat::blocker(&state) {
                return Err(Event::Blocked(blocker));
            }
        }
        Err(e) => return Err(failed(&e)),
    }

    // Subscribe before browsing, so that no receiver is missed.
    let mut found = daemon.receive_peer_found().await.map_err(|e| failed(&e))?;
    let mut lost = daemon.receive_peer_lost().await.map_err(|e| failed(&e))?;
    daemon
        .browse(BROWSE_SECONDS)
        .await
        .map_err(|e| failed(&e))?;
    let mut browsing = true;
    let mut renew =
        tokio::time::interval_at(tokio::time::Instant::now() + RENEW_EVERY, RENEW_EVERY);

    let result = loop {
        tokio::select! {
            signal = found.next() => {
                let Some(signal) = signal else { break Err(stopped()) };
                if let Ok(args) = signal.args() {
                    let _ = events.send(Event::Found(Peer::new(args.id, args.name, args.model))).await;
                }
            }
            signal = lost.next() => {
                let Some(signal) = signal else { break Err(stopped()) };
                if let Ok(args) = signal.args() {
                    let _ = events.send(Event::Lost(args.id.to_owned())).await;
                }
            }
            _ = renew.tick(), if browsing => {
                if let Err(e) = daemon.browse(BROWSE_SECONDS).await {
                    break Err(failed(&e));
                }
            }
            command = commands.recv() => match command {
                Ok(Command::Send { files, receiver }) => {
                    let paths: Vec<&str> = files.iter().map(String::as_str).collect();
                    let sent = daemon.send(&paths, &receiver).await;
                    // The transfer doesn't need browsing.
                    let _ = daemon.browse(0).await;
                    browsing = false;
                    match sent {
                        Ok(_) => {
                            let _ = events.send(Event::Sending).await;
                        }
                        Err(e) => break Err(failed(&e)),
                    }
                }
                Ok(Command::Close) | Err(_) => break Ok(()),
            },
        }
    };
    if browsing {
        let _ = daemon.browse(0).await;
    }
    result
}

fn failed(e: &zbus::Error) -> Event {
    if not_running(e) {
        return Event::Blocked(
            compat::blocker(compat::NOT_RUNNING).expect("NOT_RUNNING has a blocker"),
        );
    }
    Event::Failed(error_message(e))
}

fn stopped() -> Event {
    Event::Failed("The OwlyPost service stopped.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_cleaned() {
        assert_eq!(Peer::new("a", " iPhone\x1b A12 ", "").name, "iPhone A12");
        assert_eq!(Peer::new("a", "\x07", "").name, "Unnamed device");
        assert_eq!(Peer::new("a", "x", "iPad8,1").kind, Kind::Tablet);
    }
}
