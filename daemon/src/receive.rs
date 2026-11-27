//! Receiving: owly-airdrop's receiver and mDNS announcement on the radio's
//! link, while visible.
//!
//! Every string in a request comes from the sender. It is passed on as is,
//! and whoever displays it has to escape it.

use std::collections::HashMap;
use std::io;
use std::net::{Ipv6Addr, SocketAddrV6};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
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

/// The port to receive on. Apple senders find it through mDNS. It is the
/// one owly's packages open in the firewall on `awdl0`.
const RECEIVE_PORT: u16 = 8771;

/// How long a request waits for an answer before it is declined. Senders
/// wait about 45 s (owly's docs/SPEC.md, ASK-2a).
const ASK_TIMEOUT: Duration = Duration::from_secs(30);

/// What happened, for the session API. Ids are unique for the daemon's
/// lifetime, across visibility periods.
#[derive(Debug)]
pub enum Notice {
    Incoming(Incoming),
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
    /// The preview the sender attached, possibly empty.
    pub thumbnail: Vec<u8>,
}

/// Requests waiting for an answer, by id.
#[derive(Default)]
pub struct Inbox {
    pending: Mutex<HashMap<u64, Request>>,
}

impl Inbox {
    /// Answers request `id`. False if there is no such request any more.
    pub fn answer(&self, id: u64, accept: bool) -> bool {
        let Some(request) = self.pending.lock().unwrap().remove(&id) else {
            return false;
        };
        if accept {
            request.accept();
        } else {
            request.decline();
        }
        true
    }

    fn insert(&self, id: u64, request: Request) {
        self.pending.lock().unwrap().insert(id, request);
    }

    fn remove(&self, id: u64) {
        self.pending.lock().unwrap().remove(&id);
    }

    /// Declines everything still waiting.
    fn clear(&self) {
        self.pending.lock().unwrap().clear();
    }
}

/// What receiving needs, set up once for the daemon.
pub struct Receiving {
    pub inbox: Arc<Inbox>,
    notices: mpsc::UnboundedSender<Notice>,
    destination: PathBuf,
    state_dir: PathBuf,
    /// Gives each visibility period its own range of ids.
    periods: AtomicU64,
}

impl Receiving {
    pub fn new(
        notices: mpsc::UnboundedSender<Notice>,
        destination: PathBuf,
        state_dir: PathBuf,
    ) -> Self {
        Receiving {
            inbox: Arc::default(),
            notices,
            destination,
            state_dir,
            periods: AtomicU64::new(0),
        }
    }

    /// Starts receiving on the lease's link, until the session is dropped.
    pub async fn start(&self, link: &LinkInfo) -> io::Result<Session> {
        let addr: Ipv6Addr = link
            .address
            .parse()
            .map_err(|e| io::Error::other(format!("bad link address {}: {e}", link.address)))?;
        tokio::fs::create_dir_all(&self.destination).await?;
        tokio::fs::create_dir_all(&self.state_dir).await?;
        let identity = Identity::load_or_generate(&self.state_dir)?;

        let name = computer_name().await;
        let mut config = Config::new(name.clone());
        config.ask_timeout = ASK_TIMEOUT;
        let options = Options::new(config, self.destination.clone());
        let socket = SocketAddrV6::new(addr, RECEIVE_PORT, 0, link.index);
        let (receiver, events) = Receiver::bind(socket, &identity, options).await?;
        let serve = tokio::spawn(receiver.run()).abort_handle();

        let service_id = random_service_id()?;
        let burst = link.announce.as_ref().map(|a| mdns::Burst {
            count: a.count,
            interval: a.interval,
            pause: a.pause,
        });
        let registration = Mdns::new(link.index)
            .with_burst(burst)
            .register(Service {
                instance: service_id.clone(),
                host: format!("owlypost-{service_id}"),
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
            self.inbox.clone(),
            self.notices.clone(),
        ))
        .abort_handle();
        tracing::info!(
            "receiving as {name:?} ({service_id}) on [{addr}]:{RECEIVE_PORT}, into {}",
            self.destination.display()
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
    inbox: Arc<Inbox>,
    notices: mpsc::UnboundedSender<Notice>,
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
                tracing::info!(
                    id,
                    sender = ?incoming.sender,
                    files = incoming.files.len(),
                    urls = incoming.urls.len(),
                    "incoming request"
                );
                inbox.insert(id, request);
                Notice::Incoming(incoming)
            }
            ReceiverEvent::Withdrawn { id } => {
                let id = base + id;
                inbox.remove(id);
                tracing::info!(id, "request withdrawn or timed out");
                Notice::Withdrawn { id }
            }
            ReceiverEvent::Received { id, paths } => {
                let id = base + id;
                tracing::info!(id, files = paths.len(), "received");
                Notice::Done {
                    id,
                    paths: paths
                        .iter()
                        .map(|p| p.to_string_lossy().into_owned())
                        .collect(),
                }
            }
            ReceiverEvent::Urls { id, urls } => Notice::Urls {
                id: base + id,
                urls,
            },
            ReceiverEvent::Failed { id, reason } => {
                let id = base + id;
                tracing::warn!(id, "transfer failed: {reason}");
                Notice::Failed { id, reason }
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
        sender: ask.sender_computer_name.clone(),
        model: ask.sender_model_name.clone(),
        files,
        urls,
        thumbnail: ask.file_icon.clone().unwrap_or_default(),
    }
}

/// The name nearby devices show: GNOME's device name (`PrettyHostname`),
/// else the host name.
async fn computer_name() -> String {
    if let Some(name) = pretty_hostname().await {
        return name;
    }
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .map(|s| s.trim().to_owned())
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Linux".into())
}

async fn pretty_hostname() -> Option<String> {
    let conn = zbus::Connection::system().await.ok()?;
    let proxy = zbus::Proxy::new(
        &conn,
        "org.freedesktop.hostname1",
        "/org/freedesktop/hostname1",
        "org.freedesktop.hostname1",
    )
    .await
    .ok()?;
    let name: String = proxy.get_property("PrettyHostname").await.ok()?;
    let name = name.trim().to_owned();
    (!name.is_empty()).then_some(name)
}

fn random_service_id() -> io::Result<String> {
    let mut bytes = [0; 6];
    getrandom::fill(&mut bytes).map_err(|e| io::Error::other(e.to_string()))?;
    Ok(mdns::service_id(bytes))
}
