//! Sending files or links to a receiver found by browsing.
//!
//! Each transfer takes a share of the radio and sends the Bluetooth LE
//! advertisement for its whole length, so sending does not require being
//! visible or browsing. Both are given back when the transfer ends.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::net::SocketAddrV6;
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::fs::FileExt;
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
use crate::transfers::{Transfers, explain};
use tuxdrop_common::i18n::gettext;

/// How long a receiver has to answer `/Discover` before sending. An iPhone
/// opens its port some seconds after the advertisement reached it.
const KNOCK_TIMEOUT: Duration = Duration::from_secs(30);

/// The pause between two `/Discover` attempts.
const KNOCK_PAUSE: Duration = Duration::from_millis(500);

/// How long the connection's close has to leave before the radio is given
/// back after a cancel. Without it, the receiver keeps showing the request.
const CLOSE_DELAY: Duration = Duration::from_secs(1);

/// The shortest time between two progress notices of a transfer: owly
/// reports every 64 KiB.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(250);

/// What happened to a transfer, for the session API.
#[derive(Debug)]
pub enum Notice {
    /// The receiver accepted. The upload starts.
    Accepted {
        id: u64,
    },
    /// Bytes uploaded so far, out of `total`, at most every
    /// `PROGRESS_INTERVAL`, and always once all are sent.
    Progress {
        id: u64,
        sent: u64,
        total: u64,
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

/// The most transfers running at once, and for one client.
const MAX_TRANSFERS: usize = 16;
const MAX_TRANSFERS_PER_CLIENT: usize = 4;

/// Why a transfer could not start.
#[derive(Debug)]
pub enum SendError {
    /// The caller runs as many transfers as it may.
    TooMany(String),
    UnknownPeer(String),
    InvalidFiles(String),
    InvalidUrls(String),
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
    transfers: Arc<Transfers>,
}

struct Running {
    /// The D-Bus name of the client that asked for it: only it may cancel.
    client: String,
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
    content: Content,
}

/// What a transfer sends.
enum Content {
    Files(Staged),
    Urls(Vec<String>),
}

/// The most links one transfer sends.
const MAX_URLS: usize = 16;

/// The files of a transfer, opened by the client. owly-airdrop takes paths:
/// each file has a link, under its name, to `/proc/self/fd/N` in a folder
/// of the daemon's private `/tmp`, which goes away with the transfer.
struct Staged {
    /// Kept open for the links.
    _files: Vec<File>,
    /// Removed, with the links, when the transfer ends.
    _dir: tempfile::TempDir,
    paths: Vec<PathBuf>,
}

impl Sending {
    pub fn new(
        radio: Arc<Radio>,
        browsing: Arc<Browsing>,
        notices: mpsc::UnboundedSender<Notice>,
        state_dir: PathBuf,
        transfers: Arc<Transfers>,
    ) -> Arc<Self> {
        Arc::new(Sending {
            radio,
            browsing,
            notices,
            state_dir,
            next: AtomicU64::new(1),
            running: Mutex::default(),
            transfers,
        })
    }

    /// Starts sending `files`, each a name and a file the client opened,
    /// to the receiver `receiver` found by browsing. Returns the
    /// transfer's id at once: its outcome comes as a notice.
    pub async fn send(
        self: &Arc<Self>,
        client: &str,
        files: Vec<(String, OwnedFd)>,
        receiver: &str,
    ) -> Result<u64, SendError> {
        self.start(client, || Ok(Content::Files(stage(files)?)), receiver)
            .await
    }

    /// Starts sending web links to `receiver`, as `send` does files.
    pub async fn send_urls(
        self: &Arc<Self>,
        client: &str,
        urls: Vec<String>,
        receiver: &str,
    ) -> Result<u64, SendError> {
        self.start(client, || Ok(Content::Urls(check_urls(urls)?)), receiver)
            .await
    }

    /// `content` is checked once the caller may start a transfer.
    async fn start(
        self: &Arc<Self>,
        client: &str,
        content: impl FnOnce() -> Result<Content, SendError>,
        receiver: &str,
    ) -> Result<u64, SendError> {
        // Each transfer keeps its files open until it ends.
        {
            let running = self.running.lock().unwrap();
            if running.len() >= MAX_TRANSFERS
                || running.values().filter(|r| r.client == client).count()
                    >= MAX_TRANSFERS_PER_CLIENT
            {
                return Err(SendError::TooMany(gettext(
                    "Too many transfers are running. Wait for one to end.",
                )));
            }
        }
        let peer = self.browsing.peer(receiver).ok_or_else(|| {
            SendError::UnknownPeer(
                gettext("No receiver {id} was found. Browse first.")
                    .replace("{id}", &format!("{receiver:?}")),
            )
        })?;
        let content = content()?;
        let advert = ble::advertise().await.map_err(SendError::Bluetooth)?;
        let sender = browse::new_sender(&self.state_dir)
            .await
            .map_err(|e| SendError::Failed(e.to_string()))?;
        let hold = self.radio.hold().await.map_err(SendError::Radio)?;
        // The link may have been set up again since browsing: use its
        // index now.
        let addr = SocketAddrV6::new(*peer.addr.ip(), peer.addr.port(), 0, hold.link.index);
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (files, urls) = match &content {
            Content::Files(staged) => (staged.paths.len(), 0),
            Content::Urls(urls) => (0, urls.len()),
        };
        tracing::info!(
            id,
            files,
            urls,
            "sending to {receiver} ({:?}) at {addr}",
            peer.name
        );
        let transfer = Transfer {
            id,
            sender,
            peer,
            addr,
            content,
        };
        let (cancel, cancelled) = oneshot::channel();
        // Locked while spawning, so that a transfer that ends at once finds
        // itself in the table to remove.
        let mut running = self.running.lock().unwrap();
        let task = tokio::spawn(self.clone().run(transfer, hold, advert, cancelled));
        running.insert(
            id,
            Running {
                client: client.to_owned(),
                cancel: Some(cancel),
                task: Some(task),
            },
        );
        Ok(id)
    }

    /// Cancels transfer `id`, if `client` started it. False if it is not
    /// running, or another client's.
    pub fn cancel(&self, id: u64, client: &str) -> bool {
        let cancel = self
            .running
            .lock()
            .unwrap()
            .get_mut(&id)
            .filter(|r| r.client == client)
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
        let under_way = self.transfers.begin();
        let outcome = tokio::select! {
            outcome = self.transfer(transfer) => {
                match &outcome {
                    Notice::Done { .. } => tracing::info!(id, "sent"),
                    Notice::Declined { .. } => tracing::info!(id, "declined"),
                    Notice::Failed { reason, .. } => tracing::warn!(id, "sending failed: {reason}"),
                    Notice::Accepted { .. } | Notice::Progress { .. } => {}
                }
                // Logged above as owly said it.
                match outcome {
                    Notice::Failed { id, reason } => Notice::Failed { id, reason: explain(&reason) },
                    outcome => outcome,
                }
            }
            Ok(()) = cancelled => {
                // The transfer, and its connection, are dropped: leave the
                // close time to reach the receiver.
                tracing::info!(id, "sending cancelled");
                tokio::time::sleep(CLOSE_DELAY).await;
                Notice::Failed { id, reason: gettext("Cancelled.") }
            }
        };
        drop(under_way);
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
        let payload = match &t.content {
            Content::Files(staged) => Payload::Files(staged.paths.clone()),
            Content::Urls(urls) => Payload::Urls(urls.clone()),
        };
        let send = t.sender.send(t.addr, &payload, t.peer.flags, Some(events));
        tokio::pin!(send);
        let mut last = None;
        let result = loop {
            tokio::select! {
                result = &mut send => break result,
                Some(event) = updates.recv() => self.on_event(id, event, &mut last),
            }
        };
        // Events sent just before the end.
        while let Ok(event) = updates.try_recv() {
            self.on_event(id, event, &mut last);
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

    /// `last`: when the last progress notice of this transfer went out.
    fn on_event(&self, id: u64, event: Event, last: &mut Option<tokio::time::Instant>) {
        match event {
            Event::Accepted => {
                tracing::info!(id, "accepted");
                let _ = self.notices.send(Notice::Accepted { id });
            }
            Event::Progress(p) => {
                tracing::trace!(id, "{} / {} bytes", p.sent, p.total);
                let now = tokio::time::Instant::now();
                let due = last.is_none_or(|t| now - t >= PROGRESS_INTERVAL);
                if due || p.sent >= p.total {
                    *last = Some(now);
                    let _ = self.notices.send(Notice::Progress {
                        id,
                        sent: p.sent,
                        total: p.total,
                    });
                }
            }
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
            Ok(Ok(None)) => return Err(gettext("The receiver does not list this computer.")),
            Ok(Err(e)) if tokio::time::Instant::now() < deadline => {
                tracing::debug!("waiting for the receiver to open its port: {e}");
                tokio::time::sleep(KNOCK_PAUSE).await;
            }
            Ok(Err(_)) | Err(_) => {
                return Err(gettext(
                    "The receiver did not answer within {seconds} s. Is it unlocked, with AirDrop on?",
                )
                .replace("{seconds}", &KNOCK_TIMEOUT.as_secs().to_string()));
            }
        }
    }
}

/// At least one file, each a regular file opened for reading, with a name
/// that no other one has and that is a single path component: what
/// owly-airdrop checks once the receiver has accepted, checked before
/// asking. Then links them for owly-airdrop (see `Staged`).
///
/// A folder is refused: its descriptor would lead to its parents through
/// `..`, which the sandbox hides.
/// The links to send, as `tuxdrop_common::share::check_url` allows them.
fn check_urls(urls: Vec<String>) -> Result<Vec<String>, SendError> {
    if urls.is_empty() {
        return Err(SendError::InvalidUrls(gettext("No link to send.")));
    }
    if urls.len() > MAX_URLS {
        return Err(SendError::InvalidUrls(
            gettext("At most {max} links can be sent at once.")
                .replace("{max}", &MAX_URLS.to_string()),
        ));
    }
    urls.iter()
        .map(|u| tuxdrop_common::share::check_url(u).map_err(SendError::InvalidUrls))
        .collect()
}

fn stage(files: Vec<(String, OwnedFd)>) -> Result<Staged, SendError> {
    let invalid = |m: String| SendError::InvalidFiles(m);
    // A file's name, quoted, in a message.
    let with = |m: &str, name: &str| gettext(m).replace("{name}", &format!("{name:?}"));
    if files.is_empty() {
        return Err(invalid(gettext("No file to send.")));
    }
    let mut names = HashSet::new();
    let mut opened = Vec::with_capacity(files.len());
    for (name, fd) in files {
        if name.is_empty()
            || name == "."
            || name == ".."
            || name.contains('/')
            || name.chars().any(char::is_control)
            || name.chars().any(tuxdrop_common::text::is_format)
        {
            return Err(invalid(with("{name} is not a file name.", &name)));
        }
        if !names.insert(name.clone()) {
            return Err(invalid(with("Two files are called {name}.", &name)));
        }
        let file = File::from(fd);
        let meta = file
            .metadata()
            .map_err(|e| invalid(format!("{name:?}: {e}")))?;
        if meta.is_dir() {
            return Err(invalid(with(
                "{name} is a folder. Folders can't be sent yet.",
                &name,
            )));
        }
        if !meta.is_file() {
            return Err(invalid(with("{name} is not a file.", &name)));
        }
        // Fails on a file opened for writing only, or with O_PATH.
        file.read_at(&mut [0], 0).map_err(|e| {
            invalid(with("{name} can't be read: {error}", &name).replace("{error}", &e.to_string()))
        })?;
        opened.push((name, file));
    }
    let failed = |e: std::io::Error| SendError::Failed(format!("cannot stage the files: {e}"));
    let dir = tempfile::Builder::new()
        .prefix("send-")
        .tempdir()
        .map_err(failed)?;
    let mut paths = Vec::with_capacity(opened.len());
    for (name, file) in &opened {
        let path = dir.path().join(name);
        let target = format!("/proc/self/fd/{}", file.as_raw_fd());
        std::os::unix::fs::symlink(target, &path).map_err(failed)?;
        paths.push(path);
    }
    Ok(Staged {
        _files: opened.into_iter().map(|(_, f)| f).collect(),
        _dir: dir,
        paths,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(path: &std::path::Path) -> OwnedFd {
        File::open(path).unwrap().into()
    }

    #[test]
    fn files_are_linked_under_their_names() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        std::fs::write(&file, b"hello").unwrap();
        let staged = stage(vec![("photo.jpg".into(), open(&file))]).unwrap();
        assert_eq!(staged.paths.len(), 1);
        let path = &staged.paths[0];
        assert_eq!(path.file_name().unwrap(), "photo.jpg");
        assert!(path.starts_with(staged._dir.path()));
        assert_eq!(std::fs::read(path).unwrap(), b"hello");
        assert!(std::fs::metadata(path).unwrap().is_file());
        let gone = staged._dir.path().to_owned();
        drop(staged);
        assert!(!gone.exists());
    }

    #[test]
    fn bad_files_and_names_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        std::fs::write(&file, b"x").unwrap();
        assert!(stage(vec![]).is_err());
        for name in ["", ".", "..", "a/b", "two\nlines"] {
            assert!(stage(vec![(name.into(), open(&file))]).is_err(), "{name:?}");
        }
        let twice = vec![("a".into(), open(&file)), ("a".into(), open(&file))];
        assert!(stage(twice).is_err());
        // A folder, and what isn't a regular file.
        assert!(stage(vec![("d".into(), open(dir.path()))]).is_err());
        assert!(stage(vec![("n".into(), open(std::path::Path::new("/dev/null")))]).is_err());
        // Opened for writing only.
        let write_only = std::fs::OpenOptions::new().write(true).open(&file).unwrap();
        assert!(stage(vec![("w".into(), write_only.into())]).is_err());
    }
}
