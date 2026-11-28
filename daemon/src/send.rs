//! Sending files to a receiver found by browsing.
//!
//! Each transfer takes a share of the radio and sends the Bluetooth LE
//! advertisement for its whole length, so sending does not require being
//! visible or browsing. Both are given back when the transfer ends.

use std::collections::{HashMap, HashSet};
use std::net::SocketAddrV6;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use owly_airdrop::driver::sender::{Event, Payload, Sender};
use owly_airdrop::proto::sender::Outcome;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::ble;
use crate::browse::{self, Browsing, Peer};
use crate::radio::{Hold, Radio, StartError};

/// How long a receiver has to answer `/Discover` before sending. An iPhone
/// opens its port some seconds after the advertisement reached it.
const KNOCK_TIMEOUT: Duration = Duration::from_secs(30);

/// The pause between two `/Discover` attempts.
const KNOCK_PAUSE: Duration = Duration::from_millis(500);

/// How long the connection's close has to leave before the radio is given
/// back after a cancel. Without it, the receiver keeps showing the request.
const CLOSE_DELAY: Duration = Duration::from_secs(1);

/// What happened to a transfer, for the session API.
#[derive(Debug)]
pub enum Notice {
    /// The receiver accepted. The upload starts.
    Accepted {
        id: u64,
    },
    /// The receiver declined, or did not answer in time.
    Declined {
        id: u64,
    },
    Done {
        id: u64,
    },
    Failed {
        id: u64,
        reason: String,
    },
}

/// Why a transfer could not start.
#[derive(Debug)]
pub enum SendError {
    UnknownPeer(String),
    InvalidFiles(String),
    Bluetooth(ble::Error),
    Radio(StartError),
    Failed(String),
}

pub struct Sending {
    radio: Arc<Radio>,
    browsing: Arc<Browsing>,
    notices: mpsc::UnboundedSender<Notice>,
    state_dir: PathBuf,
    next: AtomicU64,
    /// Transfers still running, by id. Each removes itself when it ends.
    running: Mutex<HashMap<u64, Running>>,
}

struct Running {
    /// Taken by the first `cancel`.
    cancel: Option<oneshot::Sender<()>>,
    task: Option<JoinHandle<()>>,
}

/// What a transfer needs once it runs.
struct Transfer {
    id: u64,
    sender: Sender,
    peer: Peer,
    addr: SocketAddrV6,
    paths: Vec<PathBuf>,
}

impl Sending {
    pub fn new(
        radio: Arc<Radio>,
        browsing: Arc<Browsing>,
        notices: mpsc::UnboundedSender<Notice>,
        state_dir: PathBuf,
    ) -> Arc<Self> {
        Arc::new(Sending {
            radio,
            browsing,
            notices,
            state_dir,
            next: AtomicU64::new(1),
            running: Mutex::default(),
        })
    }

    /// Starts sending `files`, absolute paths, to the receiver `receiver`
    /// found by browsing. Returns the transfer's id at once: its outcome
    /// comes as a notice.
    pub async fn send(
        self: &Arc<Self>,
        files: Vec<String>,
        receiver: &str,
    ) -> Result<u64, SendError> {
        let peer = self.browsing.peer(receiver).ok_or_else(|| {
            SendError::UnknownPeer(format!("No receiver {receiver:?} was found: browse first."))
        })?;
        let paths = check_files(files).await?;
        let advert = ble::advertise().await.map_err(SendError::Bluetooth)?;
        let sender = browse::new_sender(&self.state_dir)
            .await
            .map_err(|e| SendError::Failed(e.to_string()))?;
        let hold = self.radio.hold().await.map_err(SendError::Radio)?;
        // The link may have been set up again since browsing: use its
        // index now.
        let addr = SocketAddrV6::new(*peer.addr.ip(), peer.addr.port(), 0, hold.link.index);
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        tracing::info!(
            id,
            files = paths.len(),
            "sending to {receiver} ({:?}) at {addr}",
            peer.name
        );
        let transfer = Transfer {
            id,
            sender,
            peer,
            addr,
            paths,
        };
        let (cancel, cancelled) = oneshot::channel();
        // Locked while spawning, so that a transfer that ends at once finds
        // itself in the table to remove.
        let mut running = self.running.lock().unwrap();
        let task = tokio::spawn(self.clone().run(transfer, hold, advert, cancelled));
        running.insert(
            id,
            Running {
                cancel: Some(cancel),
                task: Some(task),
            },
        );
        Ok(id)
    }

    /// Cancels transfer `id`. False if it is not running.
    pub fn cancel(&self, id: u64) -> bool {
        let cancel = self
            .running
            .lock()
            .unwrap()
            .get_mut(&id)
            .and_then(|r| r.cancel.take());
        let Some(cancel) = cancel else {
            return false;
        };
        // The transfer ends with a `Failed` notice.
        let _ = cancel.send(());
        true
    }

    /// Cancels every transfer and waits, for a while, until they have given
    /// back the radio and the advertisement, when the daemon stops.
    pub async fn shutdown(&self) {
        let tasks: Vec<JoinHandle<()>> = {
            let mut running = self.running.lock().unwrap();
            running
                .values_mut()
                .filter_map(|r| {
                    if let Some(cancel) = r.cancel.take() {
                        let _ = cancel.send(());
                    }
                    r.task.take()
                })
                .collect()
        };
        let all = async {
            for task in tasks {
                let _ = task.await;
            }
        };
        let _ = tokio::time::timeout(browse::SHUTDOWN_WAIT, all).await;
    }

    async fn run(
        self: Arc<Self>,
        transfer: Transfer,
        hold: Hold,
        advert: ble::Registration,
        cancelled: oneshot::Receiver<()>,
    ) {
        let id = transfer.id;
        let outcome = tokio::select! {
            outcome = self.transfer(transfer) => {
                match &outcome {
                    Notice::Done { .. } => tracing::info!(id, "sent"),
                    Notice::Declined { .. } => tracing::info!(id, "declined"),
                    Notice::Failed { reason, .. } => tracing::warn!(id, "sending failed: {reason}"),
                    Notice::Accepted { .. } => {}
                }
                outcome
            }
            Ok(()) = cancelled => {
                // The transfer, and its connection, are dropped: leave the
                // close time to reach the receiver.
                tracing::info!(id, "sending cancelled");
                tokio::time::sleep(CLOSE_DELAY).await;
                Notice::Failed { id, reason: "Cancelled.".into() }
            }
        };
        advert.withdraw().await;
        hold.release().await;
        self.running.lock().unwrap().remove(&id);
        let _ = self.notices.send(outcome);
    }

    async fn transfer(&self, t: Transfer) -> Notice {
        let id = t.id;
        if let Err(reason) = knock(&t.sender, t.addr).await {
            return Notice::Failed { id, reason };
        }
        let (events, mut updates) = mpsc::unbounded_channel();
        let payload = Payload::Files(t.paths);
        let send = t.sender.send(t.addr, &payload, t.peer.flags, Some(events));
        tokio::pin!(send);
        let result = loop {
            tokio::select! {
                result = &mut send => break result,
                Some(event) = updates.recv() => self.on_event(id, event),
            }
        };
        // Events sent just before the end.
        while let Ok(event) = updates.try_recv() {
            self.on_event(id, event);
        }
        match result {
            Ok(Outcome::Delivered) => Notice::Done { id },
            Ok(Outcome::Declined) => Notice::Declined { id },
            Ok(Outcome::Failed(reason)) => Notice::Failed { id, reason },
            Err(e) => Notice::Failed {
                id,
                reason: e.to_string(),
            },
        }
    }

    fn on_event(&self, id: u64, event: Event) {
        match event {
            Event::Accepted => {
                tracing::info!(id, "accepted");
                let _ = self.notices.send(Notice::Accepted { id });
            }
            Event::Progress(p) => tracing::trace!(id, "{} / {} bytes", p.sent, p.total),
        }
    }
}

/// `/Discover` until the receiver answers, as `owly send` does: an iPhone
/// refuses the connection, or does not answer, until it is awake.
async fn knock(sender: &Sender, addr: SocketAddrV6) -> Result<(), String> {
    let deadline = tokio::time::Instant::now() + KNOCK_TIMEOUT;
    loop {
        match tokio::time::timeout_at(deadline, sender.discover(addr)).await {
            Ok(Ok(Some(_))) => return Ok(()),
            Ok(Ok(None)) => return Err("The receiver does not list this computer.".into()),
            Ok(Err(e)) if tokio::time::Instant::now() < deadline => {
                tracing::debug!("waiting for the receiver to open its port: {e}");
                tokio::time::sleep(KNOCK_PAUSE).await;
            }
            Ok(Err(_)) | Err(_) => {
                return Err(format!(
                    "The receiver did not answer within {} s: is it unlocked, with AirDrop on?",
                    KNOCK_TIMEOUT.as_secs()
                ));
            }
        }
    }
}

/// At least one file, every path absolute, readable, a regular file or a
/// folder, with a UTF-8 name that no other one has: what owly-airdrop
/// checks once the receiver has accepted, checked before asking.
async fn check_files(files: Vec<String>) -> Result<Vec<PathBuf>, SendError> {
    let invalid = |m: String| SendError::InvalidFiles(m);
    if files.is_empty() {
        return Err(invalid("No file to send.".into()));
    }
    let mut paths = Vec::with_capacity(files.len());
    let mut names = HashSet::new();
    for file in files {
        let path = PathBuf::from(&file);
        if !path.is_absolute() {
            return Err(invalid(format!("{file:?} is not an absolute path.")));
        }
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| invalid(format!("{file:?} has no UTF-8 file name.")))?;
        if !names.insert(name.to_owned()) {
            return Err(invalid(format!("Two files are called {name:?}.")));
        }
        let meta = tokio::fs::metadata(&path)
            .await
            .map_err(|e| invalid(format!("{file:?}: {e}")))?;
        let readable = if meta.is_file() {
            tokio::fs::File::open(&path).await.map(drop)
        } else if meta.is_dir() {
            tokio::fs::read_dir(&path).await.map(drop)
        } else {
            return Err(invalid(format!("{file:?} is neither a file nor a folder.")));
        };
        readable.map_err(|e| invalid(format!("{file:?}: {e}")))?;
        paths.push(path);
    }
    Ok(paths)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn files_must_be_absolute_and_exist() {
        assert!(check_files(vec![]).await.is_err());
        assert!(check_files(vec!["relative.txt".into()]).await.is_err());
        assert!(check_files(vec!["/nonexistent/file".into()]).await.is_err());
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("photo.jpg");
        std::fs::write(&file, b"x").unwrap();
        let paths = check_files(vec![file.to_string_lossy().into()])
            .await
            .unwrap();
        assert_eq!(paths, vec![file.clone()]);
        let twice = file.to_string_lossy().into_owned();
        assert!(check_files(vec![twice.clone(), twice]).await.is_err());
        assert!(check_files(vec!["/dev/null".into()]).await.is_err());
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();
        // Root reads it anyway.
        if std::fs::File::open(&file).is_err() {
            assert!(
                check_files(vec![file.to_string_lossy().into()])
                    .await
                    .is_err()
            );
        }
    }
}
