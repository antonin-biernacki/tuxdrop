//! Receiving: owly-airdrop's receiver and mDNS announcement on the radio's
//! link, while visible.
//!
//! Every string in a request comes from the sender. It is passed on as is,
//! and whoever displays it has to escape it.

use std::collections::HashMap;
use std::io;
use std::net::{Ipv6Addr, SocketAddrV6};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use owly_airdrop::driver::mdns::{Mdns, Registration};
use owly_airdrop::driver::receiver::{Options, Receiver, ReceiverEvent, Request};
use owly_airdrop::driver::tls::Identity;
use owly_airdrop::proto::mdns::{self, RECEIVER_FLAGS, Service};
use owly_airdrop::proto::messages::Offer;
use owly_airdrop::proto::receiver::Config;
use owlyd::api::LinkInfo;
use tokio::sync::mpsc;
use tokio::task::AbortHandle;

use crate::transfers::{Transfers, UnderWay};

/// The port to receive on. Apple senders find it through mDNS. It is the
/// one owly's packages open in the firewall on `awdl0`.
const RECEIVE_PORT: u16 = 8771;

/// How long a request waits for an answer before it is declined. Senders
/// wait about 45 s (owly's docs/SPEC.md, ASK-2a).
const ASK_TIMEOUT: Duration = Duration::from_secs(30);

/// The longest visibility period, in seconds, during which requests can be
/// accepted without asking, when the user chose not to be asked.
pub const UNASKED_MAX_SECONDS: u32 = 600;

/// The longest sender or model name passed on, in characters. A sender can
/// send megabytes.
const NAME_MAX_CHARS: usize = 128;

/// What happened, for the session API. Ids are unique for the daemon's
/// lifetime, across visibility periods.
#[derive(Debug)]
pub enum Notice {
    Incoming(Incoming),
    /// Accepted without asking: the user chose not to be asked, and the
    /// computer is visible for a short while.
    Accepted(Incoming),
    /// The sender left, or the request timed out, before an answer.
    Withdrawn {
        id: u64,
    },
    Done {
        id: u64,
        paths: Vec<String>,
    },
    /// An accepted link share. Offered to the user, never opened unasked.
    Urls {
        id: u64,
        urls: Vec<String>,
    },
    Failed {
        id: u64,
        reason: String,
    },
}

#[derive(Debug)]
pub struct Incoming {
    pub id: u64,
    pub sender: String,
    pub model: String,
    /// Name, type (a UTI such as `public.jpeg`) and size, 0 if unknown.
    pub files: Vec<(String, String, u64)>,
    pub urls: Vec<String>,
    /// The preview the sender attached: always empty for now.
    pub thumbnail: Vec<u8>,
}

/// Requests waiting for an answer, and those accepted until they end, by
/// id.
pub struct Inbox {
    pending: Mutex<HashMap<u64, Request>>,
    accepted: Mutex<HashMap<u64, UnderWay>>,
    transfers: Arc<Transfers>,
}

impl Inbox {
    fn new(transfers: Arc<Transfers>) -> Self {
        Inbox {
            pending: Mutex::default(),
            accepted: Mutex::default(),
            transfers,
        }
    }

    /// Answers request `id`. False if there is no such request any more.
    pub fn answer(&self, id: u64, accept: bool) -> bool {
        let Some(request) = self.pending.lock().unwrap().remove(&id) else {
            return false;
        };
        if accept {
            self.accept(id, request);
        } else {
            request.decline();
        }
        true
    }

    /// Accepts `request`, under way until `remove`. Noted first: it may end
    /// at once.
    fn accept(&self, id: u64, request: Request) {
        let transfer = self.transfers.begin();
        self.accepted.lock().unwrap().insert(id, transfer);
        request.accept();
    }

    fn insert(&self, id: u64, request: Request) {
        self.pending.lock().unwrap().insert(id, request);
    }

    /// Forgets request `id`, which ended.
    fn remove(&self, id: u64) {
        self.pending.lock().unwrap().remove(&id);
        self.accepted.lock().unwrap().remove(&id);
    }

    /// Declines everything still waiting, and forgets what was accepted.
    fn clear(&self) {
        self.pending.lock().unwrap().clear();
        self.accepted.lock().unwrap().clear();
    }
}

/// Where received files go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Destination {
    /// Where the daemon writes them: in its sandbox, the receive folder is
    /// mounted under `$XDG_RUNTIME_DIR`, since the home folder is hidden.
    pub written: PathBuf,
    /// The receive folder, as the user's programs see it.
    pub folder: PathBuf,
}

impl Destination {
    /// The path of a received file for the user's programs.
    fn shown(&self, path: &Path) -> PathBuf {
        match path.strip_prefix(&self.written) {
            Ok(inside) => self.folder.join(inside),
            Err(_) => path.to_owned(),
        }
    }
}

/// Whether `dir`, still open through its mount, was deleted.
fn deleted(dir: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(dir).is_ok_and(|m| m.nlink() == 0)
}

/// What receiving needs, set up once for the daemon.
pub struct Receiving {
    pub inbox: Arc<Inbox>,
    notices: mpsc::UnboundedSender<Notice>,
    destination: Destination,
    state_dir: PathBuf,
    /// Gives each visibility period its own range of ids.
    periods: AtomicU64,
    /// Woken when the receive folder was deleted, renamed or moved: the
    /// daemon restarts, so that `--prepare` uses the folder set again, and
    /// the unit mounts it.
    pub folder_gone: Arc<tokio::sync::Notify>,
    /// The folder was renamed or moved, to the trash or elsewhere.
    folder_moved: Arc<AtomicBool>,
    /// The visibility period running is short enough to accept requests
    /// without asking, if the user chose not to be asked.
    short_period: Arc<AtomicBool>,
}

impl Receiving {
    pub fn new(
        notices: mpsc::UnboundedSender<Notice>,
        destination: Destination,
        state_dir: PathBuf,
        transfers: Arc<Transfers>,
    ) -> Self {
        Receiving {
            inbox: Arc::new(Inbox::new(transfers)),
            notices,
            destination,
            state_dir,
            periods: AtomicU64::new(0),
            folder_gone: Arc::default(),
            folder_moved: Arc::default(),
            short_period: Arc::default(),
        }
    }

    /// Sets the visibility period: `seconds`, 0 meaning until turned off.
    pub fn set_period(&self, seconds: u32) {
        let short = (1..=UNASKED_MAX_SECONDS).contains(&seconds);
        self.short_period.store(short, Ordering::Relaxed);
    }

    /// Whether requests are accepted without asking now, while visible.
    pub fn accepts_without_asking(&self) -> bool {
        self.short_period.load(Ordering::Relaxed) && !crate::settings::asks_before_receiving()
    }

    /// Whether the folder mounted for receiving was deleted while the
    /// daemon ran: the mount keeps the deleted folder, which takes no new
    /// file.
    pub fn folder_deleted(&self) -> bool {
        deleted(&self.destination.written)
    }

    /// Whether the folder was renamed or moved while the daemon ran: the
    /// mount follows it, and received files would go to the new place, or
    /// the trash, while the daemon reports them in the old one.
    pub fn folder_moved(&self) -> bool {
        self.folder_moved.load(Ordering::Relaxed)
    }

    /// Watches the folder, on a thread of its own, and wakes `folder_gone`
    /// when it is renamed or moved. The sandbox hides the folder's path, but
    /// inotify follows the folder itself, wherever it goes, and is told
    /// when it moves. Not when it is deleted: the mount keeps it alive, so
    /// the kernel says nothing; `folder_deleted` tells instead.
    pub fn watch_folder(&self) {
        use rustix::fs::inotify;
        let dir = self.destination.written.clone();
        let watch = inotify::init(inotify::CreateFlags::CLOEXEC).and_then(|fd| {
            inotify::add_watch(&fd, &dir, inotify::WatchFlags::MOVE_SELF)?;
            Ok(fd)
        });
        let fd = match watch {
            Ok(fd) => fd,
            Err(e) => {
                tracing::warn!("cannot watch {}: {e}", dir.display());
                return;
            }
        };
        let gone = self.folder_gone.clone();
        let moved = self.folder_moved.clone();
        std::thread::spawn(move || {
            let mut buf = [std::mem::MaybeUninit::uninit(); 1024];
            let mut events = inotify::Reader::new(&fd, &mut buf);
            loop {
                match events.next() {
                    Ok(event) if event.events().contains(inotify::ReadFlags::MOVE_SELF) => {
                        tracing::info!("the receive folder was renamed or moved");
                        moved.store(true, Ordering::Relaxed);
                        gone.notify_one();
                    }
                    // The watch ended with the folder.
                    Ok(event) if event.events().contains(inotify::ReadFlags::IGNORED) => return,
                    Ok(_) => {}
                    Err(rustix::io::Errno::INTR) => {}
                    Err(e) => {
                        tracing::warn!("cannot watch {}: {e}", dir.display());
                        return;
                    }
                }
            }
        });
    }

    /// Starts receiving on the lease's link, until the session is dropped.
    pub async fn start(&self, link: &LinkInfo) -> io::Result<Session> {
        let addr: Ipv6Addr = link
            .address
            .parse()
            .map_err(|e| io::Error::other(format!("bad link address {}: {e}", link.address)))?;
        tokio::fs::create_dir_all(&self.destination.written).await?;
        tokio::fs::create_dir_all(&self.state_dir).await?;
        let identity = Identity::load_or_generate(&self.state_dir)?;
        // Before the receiver runs, so that a failure here leaves nothing
        // behind.
        let service_id = load_or_generate_service_id(&self.state_dir).await?;

        let name = crate::settings::display_name().await;
        let mut config = Config::new(name.clone());
        config.ask_timeout = ASK_TIMEOUT;
        let options = Options::new(config, self.destination.written.clone());
        let socket = SocketAddrV6::new(addr, RECEIVE_PORT, 0, link.index);
        let (receiver, events) = Receiver::bind(socket, &identity, options).await?;
        let serve = tokio::spawn(receiver.run()).abort_handle();

        let burst = link.announce.as_ref().map(|a| mdns::Burst {
            count: a.count,
            interval: a.interval,
            pause: a.pause,
        });
        let registration = Mdns::new(link.index)
            .with_burst(burst)
            .register(Service {
                instance: service_id.clone(),
                host: format!("tuxdrop-{service_id}"),
                port: RECEIVE_PORT,
                addr,
                flags: RECEIVER_FLAGS,
            })
            .await
            .inspect_err(|_| serve.abort())?;

        let base = self.periods.fetch_add(1, Ordering::Relaxed) << 32;
        let forward = tokio::spawn(forward(
            events,
            base,
            self.short_period.clone(),
            self.inbox.clone(),
            self.notices.clone(),
            self.destination.clone(),
        ))
        .abort_handle();
        tracing::info!(
            "receiving as {name:?} ({service_id}) on [{addr}]:{RECEIVE_PORT}, into {}",
            self.destination.folder.display()
        );
        Ok(Session {
            _registration: registration,
            tasks: [serve, forward],
            inbox: self.inbox.clone(),
        })
    }
}

/// A running receiver. Dropping it stops the receiver and the mDNS
/// announcement, and declines what is still waiting.
pub struct Session {
    _registration: Registration,
    tasks: [AbortHandle; 2],
    inbox: Arc<Inbox>,
}

impl Drop for Session {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
        self.inbox.clear();
    }
}

/// Turns the receiver's events into notices, keeping requests in the inbox.
async fn forward(
    mut events: mpsc::Receiver<ReceiverEvent>,
    base: u64,
    short_period: Arc<AtomicBool>,
    inbox: Arc<Inbox>,
    notices: mpsc::UnboundedSender<Notice>,
    destination: Destination,
) {
    while let Some(event) = events.recv().await {
        let notice = match event {
            ReceiverEvent::Discovered { peer, .. } => {
                tracing::debug!(%peer, "discovered");
                continue;
            }
            ReceiverEvent::Request(request) => {
                let id = base + request.id;
                let incoming = describe(id, &request);
                // Checked for each request: the setting or the period may
                // have changed since visibility started. A request that
                // offers nothing is left to the user's client to decline.
                let unasked = short_period.load(Ordering::Relaxed)
                    && !crate::settings::asks_before_receiving()
                    && !(incoming.files.is_empty() && incoming.urls.is_empty());
                tracing::info!(
                    id,
                    sender = ?incoming.sender,
                    files = incoming.files.len(),
                    urls = incoming.urls.len(),
                    unasked,
                    "incoming request"
                );
                if unasked {
                    inbox.accept(id, request);
                    Notice::Accepted(incoming)
                } else {
                    inbox.insert(id, request);
                    Notice::Incoming(incoming)
                }
            }
            ReceiverEvent::Withdrawn { id } => {
                let id = base + id;
                inbox.remove(id);
                tracing::info!(id, "request withdrawn or timed out");
                Notice::Withdrawn { id }
            }
            ReceiverEvent::Received { id, paths } => {
                let id = base + id;
                inbox.remove(id);
                tracing::info!(id, files = paths.len(), "received");
                Notice::Done {
                    id,
                    paths: paths
                        .iter()
                        .map(|p| unhide(p))
                        .map(|p| destination.shown(&p).to_string_lossy().into_owned())
                        .collect(),
                }
            }
            ReceiverEvent::Urls { id, urls } => {
                let id = base + id;
                inbox.remove(id);
                Notice::Urls { id, urls }
            }
            ReceiverEvent::Failed { id, reason } => {
                let id = base + id;
                inbox.remove(id);
                tracing::warn!(id, "transfer failed: {reason}");
                Notice::Failed {
                    id,
                    reason: crate::transfers::explain(&reason),
                }
            }
        };
        if notices.send(notice).is_err() {
            return;
        }
    }
}

fn describe(id: u64, request: &Request) -> Incoming {
    let ask = &request.ask;
    let (files, urls) = match &ask.offer {
        Offer::Files(files) => (
            files
                .iter()
                .map(|f| (f.name.clone(), f.file_type.clone(), f.size.unwrap_or(0)))
                .collect(),
            Vec::new(),
        ),
        Offer::Urls(urls) => (Vec::new(), urls.clone()),
    };
    Incoming {
        id,
        sender: cut(&ask.sender_computer_name, NAME_MAX_CHARS),
        model: cut(&ask.sender_model_name, NAME_MAX_CHARS),
        files,
        urls,
        // Left out: iPhones send a JPEG 2000 image, which GNOME Shell can't
        // show, and nothing from another device is decoded in GNOME Shell.
        thumbnail: Vec::new(),
    }
}

/// A sender's name, at most as long as one passed on.
pub fn shorten_name(name: &str) -> String {
    cut(name, NAME_MAX_CHARS)
}

fn cut(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

/// Renames a received item whose name starts with a dot: hidden, it would
/// go unseen, and some are read by programs run in that folder, such as a
/// `.git` folder whose settings run a command at the next `git status`.
/// `.git` becomes `_git`, or `_git (2)` if taken. Returns where it is.
fn unhide(path: &Path) -> PathBuf {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str())) else {
        return path.to_owned();
    };
    let Some(rest) = name.strip_prefix('.') else {
        return path.to_owned();
    };
    for n in 1..100 {
        let new = if n == 1 {
            format!("_{rest}")
        } else {
            format!("_{rest} ({n})")
        };
        let to = dir.join(new);
        let cwd = rustix::fs::CWD;
        match rustix::fs::renameat_with(cwd, path, cwd, &to, rustix::fs::RenameFlags::NOREPLACE) {
            Ok(()) => return to,
            Err(rustix::io::Errno::EXIST) => {}
            Err(e) => {
                tracing::warn!("cannot rename {}: {e}", path.display());
                break;
            }
        }
    }
    path.to_owned()
}

/// GNOME's device name (`PrettyHostname`), else the host name: the name
/// nearby devices show unless another one is set.
pub(crate) async fn computer_name() -> String {
    if let Some(name) = pretty_hostname().await {
        return name;
    }
    let host = rustix::system::uname();
    Some(host.nodename().to_string_lossy().trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Linux".into())
}

async fn pretty_hostname() -> Option<String> {
    let conn = zbus::Connection::system().await.ok()?;
    // Read once, without the cache's GetAll: the D-Bus filter only lets
    // `Get` through.
    let proxy = zbus::proxy::Builder::<zbus::Proxy>::new(&conn)
        .destination("org.freedesktop.hostname1")
        .ok()?
        .path("/org/freedesktop/hostname1")
        .ok()?
        .interface("org.freedesktop.hostname1")
        .ok()?
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
        .ok()?;
    let name: String = proxy.get_property("PrettyHostname").await.ok()?;
    let name = name.trim().to_owned();
    (!name.is_empty()).then_some(name)
}

/// File in the state directory that keeps the service ID.
const SERVICE_ID_FILE: &str = "service-id";

/// The mDNS service ID, kept from one start to the next. A sender that
/// still remembers an earlier announcement then updates that entry instead
/// of listing the computer twice.
pub(crate) async fn load_or_generate_service_id(state_dir: &Path) -> io::Result<String> {
    let path = state_dir.join(SERVICE_ID_FILE);
    match tokio::fs::read_to_string(&path).await {
        Ok(text) if is_service_id(text.trim()) => return Ok(text.trim().to_owned()),
        Ok(_) => tracing::warn!("{} is not a service ID, replacing it", path.display()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let mut bytes = [0; 6];
    getrandom::fill(&mut bytes).map_err(|e| io::Error::other(e.to_string()))?;
    let id = mdns::service_id(bytes);
    tokio::fs::write(&path, format!("{id}\n")).await?;
    Ok(id)
}

/// 12 lowercase hexadecimal digits, as `mdns::service_id` makes them.
fn is_service_id(text: &str) -> bool {
    text.len() == 12 && text.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn service_ids_are_twelve_hex_digits() {
        assert!(is_service_id(&mdns::service_id([0xab, 1, 2, 3, 4, 0xff])));
        assert!(!is_service_id(""));
        assert!(!is_service_id("ABCDEF012345"));
        assert!(!is_service_id("abcdef01234"));
        assert!(!is_service_id("../../etc/xx"));
    }

    #[tokio::test]
    async fn the_service_id_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let first = load_or_generate_service_id(dir.path()).await.unwrap();
        let second = load_or_generate_service_id(dir.path()).await.unwrap();
        assert_eq!(first, second);
        std::fs::write(dir.path().join(SERVICE_ID_FILE), "garbage").unwrap();
        let third = load_or_generate_service_id(dir.path()).await.unwrap();
        assert!(is_service_id(&third));
    }

    #[test]
    fn hidden_items_are_renamed() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        std::fs::create_dir(d.join(".git")).unwrap();
        std::fs::create_dir(d.join("_git")).unwrap();
        std::fs::write(d.join(".cargo"), b"x").unwrap();
        std::fs::write(d.join("photo.jpg"), b"x").unwrap();
        assert_eq!(unhide(&d.join(".git")), d.join("_git (2)"));
        assert!(d.join("_git (2)").is_dir());
        assert_eq!(unhide(&d.join(".cargo")), d.join("_cargo"));
        assert_eq!(unhide(&d.join("photo.jpg")), d.join("photo.jpg"));
        assert!(!d.join(".git").exists() && !d.join(".cargo").exists());
    }

    #[test]
    fn received_paths_are_shown_in_the_receive_folder() {
        let d = Destination {
            written: "/run/user/1000/tuxdrop-receive".into(),
            folder: "/home/me/TuxDrop".into(),
        };
        assert_eq!(
            d.shown(Path::new("/run/user/1000/tuxdrop-receive/a/photo.jpg")),
            Path::new("/home/me/TuxDrop/a/photo.jpg")
        );
        assert_eq!(
            d.shown(Path::new("/elsewhere/x")),
            Path::new("/elsewhere/x")
        );
    }
}
