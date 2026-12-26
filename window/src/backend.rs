//! The window's side of the daemon. It runs on the tokio runtime, which
//! zbus needs, and talks with the window through channels.

use std::collections::HashSet;
use std::time::Duration;

use async_channel::{Receiver, Sender};
use futures_util::StreamExt;
use tuxdrop_common::client::{DaemonProxy, Kind, clean, error_message, not_running};
use tuxdrop_common::compat::{self, Blocker};
use tuxdrop_common::i18n::gettext;

use crate::outgoing::Outgoing;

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
        let kind = Kind::new(model, &name);
        Peer {
            id: id.to_owned(),
            name: if name.is_empty() {
                gettext("Unnamed device")
            } else {
                name
            },
            kind,
        }
    }
}

/// What the daemon says, for the window.
#[derive(Debug, PartialEq)]
pub enum Event {
    /// The radio can't be used.
    Blocked(Blocker),
    /// Looking for devices turns off the Wi-Fi connection that is up: to
    /// confirm with `Command::TurnOffWifi`, or close the window.
    TurnsWifiOff,
    /// Something failed for good: the daemon's message.
    Failed(String),
    Found(Peer),
    Lost(String),
    /// The transfer is slow unless it leaves the Wi-Fi network in use: to
    /// answer with another `Command::Send`.
    LeaveWifi {
        receiver: String,
    },
    /// The transfer started: the receiver has to accept.
    Waiting,
    /// The receiver accepted: the upload runs.
    Accepted,
    /// Bytes uploaded so far, out of `total`.
    Progress {
        sent: u64,
        total: u64,
    },
    /// The receiver declined, or did not answer in time.
    Declined,
    Done,
    /// The transfer failed or was cancelled, or could not start: why.
    NotSent(String),
}

/// What the window asks.
#[derive(Debug)]
pub enum Command {
    Send {
        what: Outgoing,
        receiver: String,
        /// Whether it may leave the Wi-Fi network in use. `None`: ask if it
        /// matters.
        leave_wifi: Option<bool>,
    },
    /// Cancel the transfer that runs.
    Cancel,
    /// Start again after a failure.
    Retry,
    /// Go on after `Event::TurnsWifiOff`.
    TurnOffWifi,
    /// The window closes: cancel the transfer that runs, stop browsing.
    Close,
}

/// Browses until the window closes, and sends when asked. After a
/// failure, starts again when asked.
pub async fn run(events: Sender<Event>, commands: Receiver<Command>) {
    while let Err(event) = session(&events, &commands).await {
        let _ = events.send(event).await;
        loop {
            match commands.recv().await {
                Ok(Command::Retry) => break,
                Ok(Command::Close) | Err(_) => return,
                Ok(_) => {}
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
    // An older daemon doesn't say: browsing then says what is wrong.
    if let Ok(state) = daemon.bluetooth().await
        && let Some(blocker) = tuxdrop_common::bluetooth::blocker(&state)
    {
        return Err(Event::Blocked(blocker));
    }
    if tuxdrop_common::wifi::turns_off(&daemon)
        .await
        .map_err(|e| failed(&e))?
    {
        let _ = events.send(Event::TurnsWifiOff).await;
        loop {
            match commands.recv().await {
                Ok(Command::TurnOffWifi) => break,
                Ok(Command::Close) | Err(_) => return Ok(()),
                Ok(_) => {}
            }
        }
    }

    // Browsing goes on while sending, until the window closes: the list
    // stays up to date for the next transfer, and the radio is taken once.
    // Subscribe before browsing and sending, so that nothing is missed.
    // Signals that come while a call runs wait in their stream.
    let subscribed = async {
        Ok::<_, zbus::Error>((
            daemon.receive_peer_found().await?,
            daemon.receive_peer_lost().await?,
            daemon.receive_send_accepted().await?,
            daemon.receive_send_progress().await?,
            daemon.receive_send_declined().await?,
            daemon.receive_send_done().await?,
            daemon.receive_send_failed().await?,
            daemon.inner().receive_owner_changed().await?,
        ))
    };
    let (
        mut found,
        mut lost,
        mut accepted,
        mut progress,
        mut declined,
        mut done,
        mut not_sent,
        mut owner,
    ) = subscribed.await.map_err(|e| failed(&e))?;
    daemon
        .browse(BROWSE_SECONDS)
        .await
        .map_err(|e| failed(&e))?;
    // Those an earlier browse, still running, already found.
    let known = match daemon.peers().await {
        Ok(known) => known,
        Err(e) => {
            let _ = daemon.browse(0).await;
            return Err(failed(&e));
        }
    };
    // The receivers in the window's list.
    let mut listed = HashSet::new();
    for (id, name, model) in known {
        listed.insert(id.clone());
        let _ = events
            .send(Event::Found(Peer::new(&id, &name, &model)))
            .await;
    }
    let mut renew =
        tokio::time::interval_at(tokio::time::Instant::now() + RENEW_EVERY, RENEW_EVERY);
    // The id of the transfer that runs.
    let mut transfer: Option<u64> = None;
    let ours = |id: u64, transfer: Option<u64>| transfer == Some(id);

    let result = loop {
        let event = tokio::select! {
            // In order: what the daemon said before it stopped comes first.
            biased;
            signal = found.next() => {
                let Some(signal) = signal else { break Err(stopped()) };
                let Ok(args) = signal.args() else { continue };
                listed.insert(args.id.to_owned());
                Event::Found(Peer::new(args.id, args.name, args.model))
            }
            signal = lost.next() => {
                let Some(signal) = signal else { break Err(stopped()) };
                let Ok(args) = signal.args() else { continue };
                listed.remove(args.id);
                Event::Lost(args.id.to_owned())
            }
            signal = accepted.next() => {
                let Some(signal) = signal else { break Err(stopped()) };
                let Ok(args) = signal.args() else { continue };
                if !ours(args.id, transfer) { continue }
                Event::Accepted
            }
            signal = progress.next() => {
                let Some(signal) = signal else { break Err(stopped()) };
                let Ok(args) = signal.args() else { continue };
                if !ours(args.id, transfer) { continue }
                Event::Progress { sent: args.sent, total: args.total }
            }
            signal = declined.next() => {
                let Some(signal) = signal else { break Err(stopped()) };
                let Ok(args) = signal.args() else { continue };
                if !ours(args.id, transfer) { continue }
                transfer = None;
                Event::Declined
            }
            signal = done.next() => {
                let Some(signal) = signal else { break Err(stopped()) };
                let Ok(args) = signal.args() else { continue };
                if !ours(args.id, transfer) { continue }
                transfer = None;
                Event::Done
            }
            signal = not_sent.next() => {
                let Some(signal) = signal else { break Err(stopped()) };
                let Ok(args) = signal.args() else { continue };
                if !ours(args.id, transfer) { continue }
                transfer = None;
                Event::NotSent(args.reason.to_owned())
            }
            change = owner.next() => {
                // Started again, or the connection closed, which the
                // others say.
                if !matches!(change, Some(None)) { continue }
                // It crashed, or was stopped: its transfer and its
                // receivers went with it. Browsing starts it again.
                for id in listed.drain() {
                    let _ = events.send(Event::Lost(id)).await;
                }
                renew.reset_immediately();
                if transfer.take().is_none() { continue }
                Event::NotSent(service_stopped())
            }
            _ = renew.tick() => {
                // The list only helps the next transfer: a failure must not
                // end the one that runs.
                if let Err(e) = daemon.browse(BROWSE_SECONDS).await
                    && transfer.is_none()
                {
                    break Err(failed(&e));
                }
                continue;
            }
            command = commands.recv() => match command {
                Ok(Command::Send {
                    what,
                    receiver,
                    leave_wifi,
                }) => {
                    if transfer.is_some() {
                        continue;
                    }
                    let is_link = matches!(what, Outgoing::Url(_));
                    match leave_wifi {
                        // An error: a daemon without it.
                        None if !is_link
                            && daemon.needs_wifi_left(&receiver).await.unwrap_or(false) =>
                        {
                            let _ = events.send(Event::LeaveWifi { receiver }).await;
                            continue;
                        }
                        Some(true) => {
                            let _ = daemon.may_leave_wifi().await;
                        }
                        _ => {}
                    }
                    let sent = match what {
                        Outgoing::Reading => continue,
                        Outgoing::Url(url) => daemon.send_urls(&[url.as_str()], &receiver).await,
                        what => {
                            let opened = match what {
                                Outgoing::Files(files) => {
                                    tuxdrop_common::client::open_files(&files)
                                }
                                Outgoing::Text(text) => {
                                    tuxdrop_common::share::text_file(&text).map(|f| vec![f])
                                }
                                Outgoing::Image { png, .. } => tuxdrop_common::share::memory_file(
                                    Outgoing::image_name(),
                                    &[&png],
                                )
                                .map(|f| vec![f]),
                                Outgoing::Reading | Outgoing::Url(_) => continue,
                            };
                            let opened = match opened {
                                Ok(opened) => opened,
                                Err(message) => {
                                    let _ = events.send(Event::NotSent(message)).await;
                                    continue;
                                }
                            };
                            daemon
                                .send(&tuxdrop_common::client::send_args(&opened), &receiver)
                                .await
                        }
                    };
                    match sent {
                        Ok(id) => {
                            transfer = Some(id);
                            Event::Waiting
                        }
                        Err(e) => match failed(&e) {
                            Event::Failed(message) => Event::NotSent(message),
                            blocked => break Err(blocked),
                        },
                    }
                }
                Ok(Command::Cancel) => {
                    if let Some(id) = transfer {
                        // An error means the transfer just ended: its
                        // outcome is on its way.
                        let _ = daemon.cancel(id).await;
                    }
                    continue;
                }
                Ok(Command::Retry | Command::TurnOffWifi) => continue,
                Ok(Command::Close) | Err(_) => break Ok(()),
            },
        };
        let _ = events.send(event).await;
    };
    if let Some(id) = transfer {
        let _ = daemon.cancel(id).await;
    }
    let _ = daemon.browse(0).await;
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
    Event::Failed(service_stopped())
}

fn service_stopped() -> String {
    gettext("The TuxDrop service stopped.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_cleaned() {
        assert_eq!(Peer::new("a", " My\x1b iPhone ", "").name, "My iPhone");
        assert_eq!(Peer::new("a", "\x07", "").name, "Unnamed device");
        assert_eq!(Peer::new("a", "x", "iPad8,1").kind, Kind::Tablet);
    }
}
