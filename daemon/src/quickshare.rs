//! Quick Share, beside AirDrop: a client of rquickshare's D-Bus service,
//! which speaks the protocol. Its devices, requests and transfers go through
//! the same API as AirDrop's.
//!
//! The service is a program of its own, installed or not: it opens the
//! network connections and parses what they bring, outside this daemon.
//! It uses the network the computer is on, not the radio.

use std::collections::{HashMap, HashSet};
use std::os::fd::OwnedFd;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures_util::StreamExt;
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;
use zbus::zvariant::Fd;

use crate::pause::{Pause, Paused};
use crate::receive::{Incoming, UNASKED_MAX_SECONDS};
use crate::transfers::{Transfers, UnderWay, explain};
use crate::visibility::Notify;
use crate::{ble, browse, receive, send, settings};
use tuxdrop_common::client::QUICK_SHARE;
use tuxdrop_common::i18n::gettext;

const SERVICE: &str = "dev.mandre.rquickshare.Service";

/// Added to the service's ids, to tell them from AirDrop's. JavaScript holds
/// integers up to 2^53, and AirDrop's never get here.
const FIRST_ID: u64 = 1 << 52;

/// How often to check whether the service is installed.
const REFRESH: Duration = Duration::from_secs(60);

#[zbus::proxy(
    interface = "dev.mandre.rquickshare.Share1",
    default_service = "dev.mandre.rquickshare.Service",
    default_path = "/dev/mandre/rquickshare/Service",
    gen_blocking = false
)]
trait Share {
    fn set_name(&self, name: &str) -> zbus::Result<()>;
    fn set_visible(&self, seconds: u32, folder: &str) -> zbus::Result<()>;
    fn stop(&self) -> zbus::Result<()>;
    fn browse(&self, seconds: u32) -> zbus::Result<()>;
    fn send(&self, files: &[(&str, Fd<'_>)], receiver: &str) -> zbus::Result<u64>;
    fn send_url(&self, url: &str, receiver: &str) -> zbus::Result<u64>;
    fn cancel(&self, id: u64) -> zbus::Result<()>;
    fn route(&self, receiver: &str) -> zbus::Result<String>;
    fn may_leave_wifi(&self) -> zbus::Result<()>;
    fn request_route(&self, id: u64) -> zbus::Result<String>;
    fn answer(&self, id: u64, accept: bool) -> zbus::Result<()>;

    #[zbus(signal)]
    fn incoming_request(
        &self,
        id: u64,
        sender: &str,
        kind: &str,
        files: Vec<(String, u64)>,
        urls: Vec<String>,
        pin: &str,
    ) -> zbus::Result<()>;
    #[zbus(signal)]
    fn request_withdrawn(&self, id: u64) -> zbus::Result<()>;
    #[zbus(signal)]
    fn transfer_done(&self, id: u64, paths: Vec<String>) -> zbus::Result<()>;
    #[zbus(signal)]
    fn urls_received(&self, id: u64, urls: Vec<String>) -> zbus::Result<()>;
    #[zbus(signal)]
    fn transfer_failed(&self, id: u64, reason: &str) -> zbus::Result<()>;
    #[zbus(signal)]
    fn peer_found(&self, id: &str, name: &str, kind: &str) -> zbus::Result<()>;
    #[zbus(signal)]
    fn peer_lost(&self, id: &str) -> zbus::Result<()>;
    #[zbus(signal)]
    fn send_accepted(&self, id: u64) -> zbus::Result<()>;
    #[zbus(signal)]
    fn send_progress(&self, id: u64, sent: u64, total: u64) -> zbus::Result<()>;
    #[zbus(signal)]
    fn send_declined(&self, id: u64) -> zbus::Result<()>;
    #[zbus(signal)]
    fn send_done(&self, id: u64) -> zbus::Result<()>;
    #[zbus(signal)]
    fn send_failed(&self, id: u64, reason: &str) -> zbus::Result<()>;
}

/// Where Quick Share stands, as the `QuickShare` property says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Ready,
    /// Turned off in the settings.
    Off,
    /// The service isn't installed.
    Missing,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Ready => "ready",
            State::Off => "off",
            State::Missing => "missing",
        }
    }
}

/// How a transfer to a device goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// Over a Wi-Fi network that it opens.
    Hotspot,
    /// The same, if the network in use may be left.
    LeavingWifi,
    /// Over the network, or Bluetooth only.
    Other,
}

/// Where the notices go: the same places as AirDrop's.
pub struct Notices {
    pub received: mpsc::UnboundedSender<receive::Notice>,
    pub found: mpsc::UnboundedSender<browse::Notice>,
    pub sent: mpsc::UnboundedSender<send::Notice>,
}

pub struct QuickShare {
    share: ShareProxy<'static>,
    notices: Notices,
    notify: Notify,
    transfers: Arc<Transfers>,
    inner: Mutex<Inner>,
    /// AirDrop's, once there is one.
    pub pause: OnceLock<Arc<Pause>>,
    /// Whether anything runs: the daemon doesn't restart meanwhile.
    busy: watch::Sender<bool>,
}

#[derive(Default)]
struct Inner {
    installed: bool,
    visible: Option<Visible>,
    /// Counts the visibility periods, for their timers.
    periods: u64,
    /// The end of the browse each program asked for, by its D-Bus name.
    clients: HashMap<String, Instant>,
    /// Name and kind, by the service's id.
    peers: HashMap<String, (String, String)>,
    /// Requests waiting for an answer, by the service's id.
    waiting: HashSet<u64>,
    /// Requests accepted, until they end.
    accepted: HashMap<u64, UnderWay>,
    /// Transfers sent, and the program that asked for each.
    sending: HashMap<u64, (String, UnderWay)>,
}

struct Visible {
    /// Seconds since the Unix epoch, 0 meaning until turned off.
    until: u64,
    period: u64,
    /// Short enough to accept without asking, if the user chose so.
    short: bool,
    /// Bluetooth, for the devices that aren't on the same network. `None`
    /// until it is on, or without an adapter.
    bluetooth: Option<ble::Powered>,
}

impl QuickShare {
    /// Follows the service. Awaited before the daemon takes its name, so that
    /// a client never reads a state that wasn't checked yet.
    pub async fn start(
        connection: &zbus::Connection,
        notices: Notices,
        notify: Notify,
        transfers: Arc<Transfers>,
    ) -> zbus::Result<Arc<Self>> {
        // No properties are read: caching them would start the service.
        let share = ShareProxy::builder(connection)
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .await?;
        let this = Arc::new(QuickShare {
            share,
            notices,
            notify,
            transfers,
            inner: Mutex::default(),
            pause: OnceLock::new(),
            busy: watch::Sender::new(false),
        });
        let mut signals = this.share.inner().receive_all_signals().await?;
        let mut owners = this.share.inner().receive_owner_changed().await?;
        this.refresh().await;
        let me = this.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    // In order: what the service said before it stopped comes
                    // first.
                    biased;
                    Some(message) = signals.next() => {
                        if let Err(e) = me.on_signal(&message) {
                            tracing::warn!("Quick Share: bad signal: {e}");
                        }
                    }
                    Some(owner) = owners.next() => {
                        if owner.is_none() {
                            me.on_gone();
                        }
                        me.refresh().await;
                    }
                    () = tokio::time::sleep(REFRESH) => me.refresh().await,
                }
            }
        });
        Ok(this)
    }

    /// Checks whether the service runs, or can be started.
    async fn refresh(&self) {
        let installed = match zbus::fdo::DBusProxy::new(self.share.inner().connection()).await {
            Ok(bus) => {
                let is =
                    |names: Vec<zbus::names::OwnedBusName>| names.iter().any(|n| *n == SERVICE);
                bus.list_activatable_names().await.is_ok_and(is)
                    || bus.list_names().await.is_ok_and(is)
            }
            Err(_) => false,
        };
        let changed = {
            let mut inner = self.inner.lock().unwrap();
            std::mem::replace(&mut inner.installed, installed) != installed
        };
        if changed {
            tracing::info!(installed, "Quick Share");
            (self.notify)();
        }
    }

    pub fn state(&self) -> State {
        if !settings::quick_share() {
            State::Off
        } else if self.inner.lock().unwrap().installed {
            State::Ready
        } else {
            State::Missing
        }
    }

    pub fn ready(&self) -> bool {
        self.state() == State::Ready
    }

    /// When visibility ends, in seconds since the Unix epoch, 0 meaning until
    /// turned off. `None`: not visible.
    pub fn visible_until(&self) -> Option<u64> {
        self.inner.lock().unwrap().visible.as_ref().map(|v| v.until)
    }

    pub fn accepts_without_asking(&self) -> bool {
        !settings::asks_before_receiving()
            && self
                .inner
                .lock()
                .unwrap()
                .visible
                .as_ref()
                .is_some_and(|v| v.short)
    }

    pub fn browsing(&self) -> bool {
        !self.inner.lock().unwrap().clients.is_empty()
    }

    /// Waits until nothing runs.
    pub async fn idle(&self) {
        let _ = self.busy.subscribe().wait_for(|busy| !busy).await;
    }

    /// After a change: `busy`, and the daemon's properties.
    fn changed(&self) {
        let busy = {
            let i = self.inner.lock().unwrap();
            i.visible.is_some()
                || !i.clients.is_empty()
                || !i.accepted.is_empty()
                || !i.sending.is_empty()
        };
        self.busy.send_replace(busy);
        (self.notify)();
    }

    /// Becomes visible for `seconds`, 0 meaning until turned off, and receives
    /// into `folder`: its real path, the service not being in the sandbox.
    pub async fn set_visible(self: &Arc<Self>, seconds: u32, folder: &str) -> zbus::Result<()> {
        self.share.set_name(&settings::display_name().await).await?;
        self.share.set_visible(seconds, folder).await?;
        let period = {
            let mut inner = self.inner.lock().unwrap();
            inner.periods += 1;
            let period = inner.periods;
            let duration = Duration::from_secs(seconds.into());
            let end = SystemTime::now() + duration;
            // Stays on from one period to the next.
            let bluetooth = inner.visible.take().and_then(|v| v.bluetooth);
            inner.visible = Some(Visible {
                bluetooth,
                until: if seconds == 0 {
                    0
                } else {
                    end.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
                },
                period,
                short: (1..=UNASKED_MAX_SECONDS).contains(&seconds),
            });
            period
        };
        self.changed();
        self.clone().keep_bluetooth_on(period);
        if seconds > 0 {
            // The service stops by itself: this only says so.
            let this = self.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(seconds.into())).await;
                let ended = {
                    let mut inner = this.inner.lock().unwrap();
                    inner.visible.take_if(|v| v.period == period).is_some()
                };
                if ended {
                    this.changed();
                }
            });
        }
        Ok(())
    }

    /// Turns Bluetooth on for this period of visibility, if it isn't yet. The
    /// computer is visible on the network meanwhile, and without it.
    fn keep_bluetooth_on(self: Arc<Self>, period: u64) {
        let is_on = |inner: &Inner| {
            inner
                .visible
                .as_ref()
                .is_some_and(|v| v.bluetooth.is_some())
        };
        if is_on(&self.inner.lock().unwrap()) {
            return;
        }
        tokio::spawn(async move {
            match ble::Powered::new().await {
                Ok(powered) => {
                    let mut inner = self.inner.lock().unwrap();
                    // Dropped, and turned off again, if the period is over.
                    if let Some(visible) = inner.visible.as_mut().filter(|v| v.period == period) {
                        visible.bluetooth = Some(powered);
                    }
                }
                Err(e) => tracing::info!("Quick Share: only on the network: {e}"),
            }
        });
    }

    /// Stops being visible. Nothing happens when not visible.
    pub async fn stop(&self) {
        if self.inner.lock().unwrap().visible.take().is_none() {
            return;
        }
        self.changed();
        if let Err(e) = self.share.stop().await {
            tracing::warn!("Quick Share: cannot stop: {e}");
        }
    }

    /// Browses for `seconds` on behalf of `client`, 0 meaning that it is done.
    pub async fn browse(self: &Arc<Self>, client: &str, seconds: u32) -> zbus::Result<()> {
        if seconds == 0 {
            self.leave(client).await;
            return Ok(());
        }
        let seconds = seconds.min(browse::BROWSE_MAX_SECONDS);
        let left = {
            let mut inner = self.inner.lock().unwrap();
            let end = Instant::now() + Duration::from_secs(seconds.into());
            inner.clients.insert(client.to_owned(), end);
            left(&mut inner.clients)
        };
        self.changed();
        let result = self.share.browse(left).await;
        if result.is_err() {
            self.inner.lock().unwrap().clients.remove(client);
            self.changed();
            return result;
        }
        // The service stops by itself: this only says so.
        let this = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(seconds.into())).await;
            this.end_browses();
        });
        result
    }

    /// `client` is done browsing, or left the bus.
    pub async fn leave(&self, client: &str) {
        let left = {
            let mut inner = self.inner.lock().unwrap();
            if inner.clients.remove(client).is_none() {
                return;
            }
            left(&mut inner.clients)
        };
        self.changed();
        let _ = self.share.browse(left).await;
    }

    /// Stops browsing, whoever asked for it, and forgets the receivers.
    pub async fn stop_browsing(&self) {
        let peers = {
            let mut inner = self.inner.lock().unwrap();
            if std::mem::take(&mut inner.clients).is_empty() && inner.peers.is_empty() {
                return;
            }
            std::mem::take(&mut inner.peers)
        };
        for id in peers.keys() {
            let id = prefixed(id);
            let _ = self.notices.found.send(browse::Notice::Lost { id });
        }
        self.changed();
        let _ = self.share.browse(0).await;
    }

    /// Forgets the programs whose browse is over: none has to say so.
    fn end_browses(&self) {
        let ended = {
            let mut inner = self.inner.lock().unwrap();
            let before = inner.clients.len();
            left(&mut inner.clients);
            before > 0 && inner.clients.is_empty()
        };
        if ended {
            self.changed();
        }
    }

    /// The receivers found, as `Browsing::peers` gives them.
    pub fn peers(&self) -> Vec<(String, String, String)> {
        let inner = self.inner.lock().unwrap();
        let mut peers: Vec<_> = inner
            .peers
            .iter()
            .map(|(id, (name, kind))| (prefixed(id), name.clone(), prefixed(kind)))
            .collect();
        peers.sort();
        peers
    }

    pub async fn send(
        &self,
        client: &str,
        files: Vec<(String, OwnedFd)>,
        receiver: &str,
    ) -> zbus::Result<u64> {
        let files: Vec<_> = files
            .iter()
            .map(|(name, fd)| (name.as_str(), Fd::from(fd)))
            .collect();
        let id = self.share.send(&files, receiver).await?;
        Ok(self.sent(client, id))
    }

    pub async fn send_url(&self, client: &str, url: &str, receiver: &str) -> zbus::Result<u64> {
        let id = self.share.send_url(url, receiver).await?;
        Ok(self.sent(client, id))
    }

    pub async fn route(&self, receiver: &str) -> Route {
        // An error: a service without it, or no such device.
        match self.share.route(receiver).await.as_deref() {
            Ok("hotspot") => Route::Hotspot,
            Ok("leaving-wifi") => Route::LeavingWifi,
            _ => Route::Other,
        }
    }

    pub async fn may_leave_wifi(&self) {
        if let Err(e) = self.share.may_leave_wifi().await {
            tracing::warn!("Quick Share: {e}");
        }
    }

    /// Keeps `paused` until transfer `id` has ended.
    pub fn hold_until_sent(self: &Arc<Self>, id: &zbus::Result<u64>, paused: Option<Paused>) {
        let (Ok(id), Some(paused)) = (id, paused) else {
            return;
        };
        let id = id - FIRST_ID;
        self.hold_while(paused, move |inner| inner.sending.contains_key(&id));
    }

    fn hold_while(
        self: &Arc<Self>,
        paused: Paused,
        under_way: impl Fn(&Inner) -> bool + Send + 'static,
    ) {
        let this = self.clone();
        tokio::spawn(async move {
            let _paused = paused;
            while under_way(&this.inner.lock().unwrap()) {
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        });
    }

    fn sent(&self, client: &str, id: u64) -> u64 {
        let under_way = self.transfers.begin();
        let entry = (client.to_owned(), under_way);
        self.inner.lock().unwrap().sending.insert(id, entry);
        self.changed();
        FIRST_ID + id
    }

    /// Cancels transfer `id`, one of ours, if `client` started it.
    pub async fn cancel(&self, id: u64, client: &str) -> bool {
        let id = id - FIRST_ID;
        let own = {
            let inner = self.inner.lock().unwrap();
            inner.sending.get(&id).is_some_and(|(c, _)| c == client)
        };
        own && self.share.cancel(id).await.is_ok()
    }

    /// Answers request `id`, one of ours. False if it isn't waiting any more.
    /// AirDrop pauses first if the transfer comes over a Wi-Fi network opened
    /// here.
    pub async fn answer(self: &Arc<Self>, id: u64, accept: bool) -> bool {
        let id = id - FIRST_ID;
        {
            let mut inner = self.inner.lock().unwrap();
            if !inner.waiting.remove(&id) {
                return false;
            }
            if accept {
                // Noted first: it may end at once.
                let under_way = self.transfers.begin();
                inner.accepted.insert(id, under_way);
            }
        }
        self.changed();
        if accept && self.share.request_route(id).await.as_deref() == Ok("hotspot") {
            if let Some(pause) = self.pause.get() {
                let paused = pause.start().await;
                self.hold_while(paused, move |inner| inner.accepted.contains_key(&id));
            }
        }
        let answered = self.share.answer(id, accept).await.is_ok();
        if !answered && self.inner.lock().unwrap().accepted.remove(&id).is_some() {
            self.changed();
        }
        answered
    }

    fn on_signal(self: &Arc<Self>, message: &zbus::Message) -> zbus::Result<()> {
        let header = message.header();
        let Some(member) = header.member() else {
            return Ok(());
        };
        let body = message.body();
        match member.as_str() {
            "PeerFound" => {
                let (id, name, kind): (String, String, String) = body.deserialize()?;
                let _ = self.notices.found.send(browse::Notice::Found {
                    id: prefixed(&id),
                    name: name.clone(),
                    model: prefixed(&kind),
                });
                self.inner.lock().unwrap().peers.insert(id, (name, kind));
            }
            "PeerLost" => {
                let id: String = body.deserialize()?;
                self.inner.lock().unwrap().peers.remove(&id);
                let id = prefixed(&id);
                let _ = self.notices.found.send(browse::Notice::Lost { id });
            }
            "IncomingRequest" => self.on_request(body.deserialize()?),
            "RequestWithdrawn" => {
                let id: u64 = body.deserialize()?;
                self.inner.lock().unwrap().waiting.remove(&id);
                self.received(receive::Notice::Withdrawn { id: FIRST_ID + id });
            }
            "TransferDone" => {
                let (id, paths): (u64, Vec<String>) = body.deserialize()?;
                self.ended(id);
                let id = FIRST_ID + id;
                tracing::info!(id, files = paths.len(), "received");
                self.received(receive::Notice::Done { id, paths });
            }
            "UrlsReceived" => {
                let (id, urls): (u64, Vec<String>) = body.deserialize()?;
                self.ended(id);
                let id = FIRST_ID + id;
                self.received(receive::Notice::Urls { id, urls });
            }
            "TransferFailed" => {
                let (id, reason): (u64, String) = body.deserialize()?;
                self.ended(id);
                let (id, reason) = (FIRST_ID + id, explain(&reason));
                self.received(receive::Notice::Failed { id, reason });
            }
            "SendAccepted" => {
                let id: u64 = body.deserialize()?;
                self.outcome(send::Notice::Accepted { id: FIRST_ID + id });
            }
            "SendProgress" => {
                let (id, sent, total): (u64, u64, u64) = body.deserialize()?;
                let id = FIRST_ID + id;
                self.outcome(send::Notice::Progress { id, sent, total });
            }
            "SendDeclined" => {
                let id: u64 = body.deserialize()?;
                self.outcome(send::Notice::Declined { id: FIRST_ID + id });
                self.sending_over(id);
            }
            "SendDone" => {
                let id: u64 = body.deserialize()?;
                self.outcome(send::Notice::Done { id: FIRST_ID + id });
                self.sending_over(id);
            }
            "SendFailed" => {
                let (id, reason): (u64, String) = body.deserialize()?;
                let reason = explain(&reason);
                self.outcome(send::Notice::Failed {
                    id: FIRST_ID + id,
                    reason,
                });
                self.sending_over(id);
            }
            _ => {}
        }
        Ok(())
    }

    fn on_request(self: &Arc<Self>, request: Request) {
        let (id, sender, kind, files, urls, _pin) = request;
        let incoming = Incoming {
            id: FIRST_ID + id,
            sender: receive::shorten_name(&sender),
            model: prefixed(&kind),
            files: files
                .into_iter()
                .map(|(name, size)| (name, String::new(), size))
                .collect(),
            urls,
            thumbnail: Vec::new(),
        };
        // A request that offers nothing is left to the user's client to
        // decline, as AirDrop's.
        let unasked = self.accepts_without_asking()
            && !(incoming.files.is_empty() && incoming.urls.is_empty());
        tracing::info!(
            id = incoming.id,
            sender = ?incoming.sender,
            files = incoming.files.len(),
            urls = incoming.urls.len(),
            unasked,
            "incoming request over Quick Share"
        );
        self.inner.lock().unwrap().waiting.insert(id);
        if unasked {
            self.received(receive::Notice::Accepted(incoming));
            let this = self.clone();
            tokio::spawn(async move { this.answer(FIRST_ID + id, true).await });
        } else {
            self.received(receive::Notice::Incoming(incoming));
        }
    }

    /// The service stopped: what it did went with it.
    fn on_gone(&self) {
        let (peers, waiting, accepted, sending) = {
            let mut inner = self.inner.lock().unwrap();
            inner.visible = None;
            inner.clients.clear();
            (
                std::mem::take(&mut inner.peers),
                std::mem::take(&mut inner.waiting),
                std::mem::take(&mut inner.accepted),
                std::mem::take(&mut inner.sending),
            )
        };
        let reason = || gettext("The Quick Share service stopped.");
        for id in peers.keys() {
            let id = prefixed(id);
            let _ = self.notices.found.send(browse::Notice::Lost { id });
        }
        for id in waiting {
            self.received(receive::Notice::Withdrawn { id: FIRST_ID + id });
        }
        for id in accepted.keys() {
            self.received(receive::Notice::Failed {
                id: FIRST_ID + id,
                reason: reason(),
            });
        }
        for id in sending.keys() {
            self.outcome(send::Notice::Failed {
                id: FIRST_ID + id,
                reason: reason(),
            });
        }
        drop((accepted, sending));
        self.changed();
    }

    fn received(&self, notice: receive::Notice) {
        let _ = self.notices.received.send(notice);
    }

    fn outcome(&self, notice: send::Notice) {
        let _ = self.notices.sent.send(notice);
    }

    fn ended(&self, id: u64) {
        let ended = self.inner.lock().unwrap().accepted.remove(&id);
        drop(ended);
        self.changed();
    }

    fn sending_over(self: &Arc<Self>, id: u64) {
        let ended = self.inner.lock().unwrap().sending.remove(&id);
        if ended.is_some() {
            drop(ended);
            self.changed();
            return;
        }
        // It ended before `send` had its id: forget it once it does.
        let this = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let late = this.inner.lock().unwrap().sending.remove(&id);
            drop(late);
            this.changed();
        });
    }
}

/// Id, sender, kind, files with their sizes, links and PIN.
type Request = (u64, String, String, Vec<(String, u64)>, Vec<String>, String);

/// Forgets the browses that are over. The seconds left until the last end, 0
/// if none is left.
fn left(clients: &mut HashMap<String, Instant>) -> u32 {
    let now = Instant::now();
    clients.retain(|_, end| *end > now);
    let last = clients.values().max();
    last.map_or(0, |end| (*end - now).as_secs_f32().ceil() as u32)
}

/// A device's id, or its kind, as the daemon's API gives it.
fn prefixed(text: &str) -> String {
    format!("{QUICK_SHARE}{text}")
}

/// The service's id of a receiver, `None` for one of AirDrop's.
pub fn receiver(id: &str) -> Option<&str> {
    id.strip_prefix(QUICK_SHARE)
}

/// Whether a request or a transfer is one of Quick Share's.
pub fn is_ours(id: u64) -> bool {
    id >= FIRST_ID
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_told_apart() {
        assert_eq!(receiver("quickshare:10.0.0.2:8772"), Some("10.0.0.2:8772"));
        assert_eq!(receiver("a6:5e:60:00:00:01"), None);
        assert!(is_ours(FIRST_ID + 1));
        // AirDrop's ids start again at each visibility period.
        assert!(!is_ours((10_000 << 32) + 5));
        // What JavaScript holds exactly.
        assert!(FIRST_ID + u64::from(u32::MAX) < 1 << 53);
    }

    #[tokio::test]
    async fn the_latest_browse_counts() {
        let mut clients = HashMap::new();
        assert_eq!(left(&mut clients), 0);
        let now = Instant::now();
        clients.insert("a".to_owned(), now + Duration::from_secs(10));
        clients.insert("b".to_owned(), now + Duration::from_secs(60));
        assert_eq!(left(&mut clients), 60);
        clients.insert("b".to_owned(), now);
        assert_eq!(left(&mut clients), 10);
        assert_eq!(clients.len(), 1);
    }
}
