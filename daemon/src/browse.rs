//! Browsing: finding nearby receivers, as `owly browse` does.
//!
//! Receivers are found two ways at once: over mDNS on the radio's link,
//! and by `/Discover` at each AWDL peer the radio hears. An iPhone's mDNS
//! does not reach `awdl0`, so the second way is the one that finds iPhones,
//! once the Bluetooth LE advertisement has woken them.
//!
//! Found receivers stay known after browsing ends, so that they can be sent
//! to, until the next browse starts.
//!
//! Several programs may browse at once, such as the receiver picker and the
//! command line. Each asks for its own end, by its D-Bus name, and browsing
//! lasts until the latest one. A program that stops only takes back its
//! own end.

use std::collections::{HashMap, HashSet};
use std::io;
use std::net::SocketAddrV6;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use owly_airdrop::driver::mdns::Mdns;
use owly_airdrop::driver::sender::Sender;
use owly_airdrop::proto::mdns::{BrowseEvent, RECEIVER_FLAGS, SUPPORTS_DVZIP};
use owly_airdrop::proto::sender::{self, Receiver};
use owly_awdl::MacAddr;
use tokio::sync::{Notify as Wake, mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::ble;
use crate::radio::{Hold, Radio, StartError};
use crate::receive;
use crate::visibility::Notify;
use tuxdrop_common::i18n::gettext;

/// The longest a browse lasts without being asked again, in seconds.
pub const BROWSE_MAX_SECONDS: u32 = 120;

/// Apple's receivers listen here, and an AWDL peer with no mDNS is tried
/// here (owly's docs/SPEC.md, MDNS-1 and DISC-5).
pub const AIRDROP_PORT: u16 = 8770;

/// How long a silent AWDL peer may hold up the others.
const PEER_TIMEOUT: Duration = Duration::from_secs(3);

/// How long the daemon waits, when it stops, for a browse to give back the
/// radio and the advertisement.
pub const SHUTDOWN_WAIT: Duration = Duration::from_secs(3);

/// The pause between two rounds over the AWDL peers.
const ROUND_PAUSE: Duration = Duration::from_millis(500);

/// A receiver that answered `/Discover`.
#[derive(Debug, Clone)]
pub struct Peer {
    pub name: String,
    pub model: String,
    pub addr: SocketAddrV6,
    /// Its mDNS TXT flags, which decide how files are compressed.
    pub flags: u32,
}

/// What browsing found, for the session API. Every string but `id` comes
/// from the receiver.
#[derive(Debug)]
pub enum Notice {
    Found {
        id: String,
        name: String,
        model: String,
    },
    Lost {
        id: String,
    },
}

/// Why browsing could not start.
#[derive(Debug)]
pub enum BrowseError {
    Radio(StartError),
    Bluetooth(ble::Error),
    Failed(String),
}

pub struct Browsing {
    radio: Arc<Radio>,
    notices: mpsc::UnboundedSender<Notice>,
    notify: Notify,
    state_dir: PathBuf,
    inner: Mutex<Inner>,
    /// Receivers found, by id: the mDNS instance, or the AWDL peer's MAC
    /// address.
    peers: Mutex<HashMap<String, Peer>>,
    runs: AtomicU64,
    /// Wakes the callers that wait for a browse to start.
    started: Wake,
}

#[derive(Default)]
struct Inner {
    /// The end each program asked for.
    clients: Clients,
    starting: bool,
    /// `stop` was called while starting.
    stop_starting: bool,
    run: Option<Run>,
}

struct Run {
    number: u64,
    end: watch::Sender<Instant>,
    stop: oneshot::Sender<()>,
    task: JoinHandle<()>,
}

impl Browsing {
    pub fn new(
        radio: Arc<Radio>,
        notices: mpsc::UnboundedSender<Notice>,
        notify: Notify,
        state_dir: PathBuf,
    ) -> Arc<Self> {
        Arc::new(Browsing {
            radio,
            notices,
            notify,
            state_dir,
            inner: Mutex::default(),
            peers: Mutex::default(),
            runs: AtomicU64::new(0),
            started: Wake::new(),
        })
    }

    /// Whether browsing is starting or running.
    pub fn active(&self) -> bool {
        let inner = self.inner.lock().unwrap();
        inner.starting || inner.run.is_some()
    }

    /// A receiver found by browsing.
    pub fn peer(&self, id: &str) -> Option<Peer> {
        self.peers.lock().unwrap().get(id).cloned()
    }

    /// The receivers found by the running or the last browse: id, name and
    /// model, sorted by id.
    pub fn peers(&self) -> Vec<(String, String, String)> {
        let mut peers: Vec<_> = self
            .peers
            .lock()
            .unwrap()
            .iter()
            .map(|(id, p)| (id.clone(), p.name.clone(), p.model.clone()))
            .collect();
        peers.sort();
        peers
    }

    /// Browses for `seconds` on behalf of `client`, a D-Bus name, 0 meaning
    /// that `client` is done. When already browsing, `client`'s end counts
    /// along with the others': browsing lasts until the latest one. While
    /// another browse is starting, waits for it and joins it.
    pub async fn browse(self: &Arc<Self>, client: &str, seconds: u32) -> Result<(), BrowseError> {
        if seconds == 0 {
            self.leave(client);
            return Ok(());
        }
        // Clients renew their browse while they need it: a longer one would
        // hold the radio for nothing after they are gone.
        let seconds = seconds.min(BROWSE_MAX_SECONDS);
        let end = Instant::now() + Duration::from_secs(seconds.into());
        loop {
            let started = self.started.notified();
            tokio::pin!(started);
            let joined = {
                let mut inner = self.inner.lock().unwrap();
                if inner.starting {
                    inner.clients.set(client, end);
                    // Before the lock goes, so that the wake isn't missed.
                    started.as_mut().enable();
                    None
                } else if inner.run.is_some() {
                    let latest = inner.clients.set(client, end);
                    let run = inner.run.as_ref().expect("checked above");
                    Some(move_end(&run.end, latest))
                } else {
                    // Ends from an earlier browse are over.
                    inner.clients = Clients::default();
                    inner.clients.set(client, end);
                    inner.starting = true;
                    inner.stop_starting = false;
                    break;
                }
            };
            match joined {
                Some(moved) => {
                    if moved {
                        tracing::info!("browsing changed: for {seconds} s");
                    }
                    return Ok(());
                }
                // Then joins the browse that started, or starts one if it
                // failed.
                None => started.await,
            }
        }
        (self.notify)();

        let result = self.start().await;
        let started = {
            let mut inner = self.inner.lock().unwrap();
            inner.starting = false;
            // Those who joined while starting may want a later end.
            let end = inner.clients.latest().unwrap_or(end);
            match result {
                Err(e) => Err(e),
                Ok(started) if inner.stop_starting => Ok(Some((started, None))),
                Ok(started) if started.1.is_gone() => Ok(Some((
                    started,
                    Some(BrowseError::Radio(StartError::NoRadio(gettext(
                        "The radio went down.",
                    )))),
                ))),
                Ok((sender, hold, advert)) => {
                    tracing::info!(
                        lease = hold.id,
                        "browsing for {} s",
                        end.saturating_duration_since(Instant::now()).as_secs()
                    );
                    let number = self.runs.fetch_add(1, Ordering::Relaxed);
                    let (end_tx, end_rx) = watch::channel(end);
                    let (stop_tx, stop_rx) = oneshot::channel();
                    let task = tokio::spawn(
                        self.clone()
                            .run(number, sender, hold, advert, end_rx, stop_rx),
                    );
                    inner.run = Some(Run {
                        number,
                        end: end_tx,
                        stop: stop_tx,
                        task,
                    });
                    Ok(None)
                }
            }
        };
        let result = match started {
            Ok(None) => Ok(()),
            // Stopped, or the radio went down, while starting: give back
            // what was taken.
            Ok(Some(((_, hold, advert), error))) => {
                advert.withdraw().await;
                hold.release().await;
                match error {
                    None => {
                        tracing::info!("browsing stopped while starting");
                        Ok(())
                    }
                    Some(e) => Err(e),
                }
            }
            Err(e) => Err(e),
        };
        self.started.notify_waiters();
        if let Err(e) = &result {
            tracing::warn!("browsing didn't start: {e:?}");
        }
        (self.notify)();
        result
    }

    /// `client` is done browsing, or left the bus: browsing goes on until
    /// the others' end, or stops if none is left. Nothing happens for a
    /// program that isn't browsing.
    pub fn leave(&self, client: &str) {
        let stop = {
            let mut inner = self.inner.lock().unwrap();
            match inner.clients.remove(client) {
                Removed::NotThere => false,
                Removed::Others(latest) => {
                    if let Some(run) = &inner.run {
                        move_end(&run.end, latest);
                    }
                    false
                }
                Removed::Last => true,
            }
        };
        if stop {
            let _ = self.stop("asked to stop");
        }
    }

    /// Stops browsing. Nothing happens when not browsing. Returns the task
    /// that gives back the radio and the advertisement.
    pub fn stop(&self, reason: &str) -> Option<JoinHandle<()>> {
        let run = {
            let mut inner = self.inner.lock().unwrap();
            if inner.starting {
                // `browse` gives back what it took once it is done.
                inner.stop_starting = true;
            }
            inner.clients = Clients::default();
            inner.run.take()
        };
        let run = run?;
        let _ = run.stop.send(());
        tracing::info!("browsing stopped: {reason}");
        (self.notify)();
        Some(run.task)
    }

    /// Stops browsing and waits, for a while, until the radio and the
    /// advertisement are given back.
    pub async fn shutdown(&self) {
        if let Some(task) = self.stop("the daemon is stopping") {
            let _ = tokio::time::timeout(SHUTDOWN_WAIT, task).await;
        }
    }

    async fn start(&self) -> Result<(Sender, Hold, ble::Registration), BrowseError> {
        // Without the advertisement no iPhone answers: say so at once.
        let advert = ble::advertise().await.map_err(BrowseError::Bluetooth)?;
        let sender = new_sender(&self.state_dir)
            .await
            .map_err(|e| BrowseError::Failed(e.to_string()))?;
        let hold = self.radio.hold().await.map_err(BrowseError::Radio)?;
        self.forget_all();
        Ok((sender, hold, advert))
    }

    async fn run(
        self: Arc<Self>,
        number: u64,
        sender: Sender,
        hold: Hold,
        advert: ble::Registration,
        mut end: watch::Receiver<Instant>,
        stop: oneshot::Receiver<()>,
    ) {
        let index = hold.link.index;
        let finding =
            async { tokio::join!(self.by_mdns(&sender, index), self.by_peers(&sender, index)) };
        tokio::pin!(finding);
        let gone = hold.gone();
        tokio::pin!(gone);
        let mut stop = stop;
        let (ended, reason) = loop {
            let reason = tokio::select! {
                _ = &mut finding => Some("nothing left to browse with"),
                () = time_up(&mut end) => Some("time is up"),
                () = &mut gone => Some("the radio went down"),
                // `stop` already said it.
                _ = &mut stop => None,
            };
            let mut inner = self.inner.lock().unwrap();
            // A program may have asked for more time just as it was up.
            let extended = inner
                .run
                .as_ref()
                .is_some_and(|r| r.number == number && *r.end.borrow() > Instant::now());
            if reason == Some("time is up") && extended {
                continue;
            }
            // Done browsing from now on: a new browse may start while the
            // radio and the advertisement are given back.
            let ended = inner.run.take_if(|r| r.number == number).is_some();
            break (ended, reason);
        };
        if ended && let Some(reason) = reason {
            tracing::info!("browsing stopped: {reason}");
            (self.notify)();
        }
        advert.withdraw().await;
        hold.release().await;
    }

    /// Receivers announced over mDNS on the link.
    async fn by_mdns(&self, sender: &Sender, index: u32) {
        let mut browse = match Mdns::new(index).browse().await {
            Ok(browse) => browse,
            Err(e) => {
                tracing::warn!("not browsing mDNS: {e}");
                return;
            }
        };
        while let Some(event) = browse.events.recv().await {
            match event {
                BrowseEvent::Found(found) => {
                    let addr = SocketAddrV6::new(found.addr, found.port, 0, index);
                    match sender.discover(addr).await {
                        Ok(Some(receiver)) => {
                            self.found(found.instance, receiver, addr, found.flags);
                        }
                        Ok(None) => tracing::debug!("{} doesn't list us", found.instance),
                        Err(e) => tracing::debug!("{}: /Discover failed: {e}", found.instance),
                    }
                }
                BrowseEvent::Lost(instance) => self.forget(&instance),
            }
        }
    }

    /// `/Discover` at each AWDL peer the radio hears, round after round:
    /// peers come and go, and an iPhone only opens its port some seconds
    /// after the advertisement reached it.
    async fn by_peers(&self, sender: &Sender, index: u32) {
        let mut answered = HashSet::<MacAddr>::new();
        loop {
            let peers = self.radio.peers().await;
            for gone in answered
                .iter()
                .filter(|mac| !peers.contains(mac))
                .copied()
                .collect::<Vec<_>>()
            {
                answered.remove(&gone);
                self.forget(&gone.to_string());
            }
            for mac in peers {
                if answered.contains(&mac) {
                    continue;
                }
                let addr = SocketAddrV6::new(mac.link_local(), AIRDROP_PORT, 0, index);
                let Ok(Ok(Some(receiver))) =
                    tokio::time::timeout(PEER_TIMEOUT, sender.discover(addr)).await
                else {
                    continue;
                };
                // UP-1b: no TXT to say, and Apple receivers take DVZip.
                // One already listed over mDNS is tried again next round,
                // in case its announcement expires.
                if self.found(
                    mac.to_string(),
                    receiver,
                    addr,
                    RECEIVER_FLAGS | SUPPORTS_DVZIP,
                ) {
                    answered.insert(mac);
                }
            }
            tokio::time::sleep(ROUND_PAUSE).await;
        }
    }

    /// Lists a receiver. False if it is already listed under another id.
    fn found(&self, id: String, receiver: Receiver, addr: SocketAddrV6, flags: u32) -> bool {
        let peer = Peer {
            name: receiver.computer_name,
            model: receiver.model_name.unwrap_or_default(),
            addr,
            flags,
        };
        let mut peers = self.peers.lock().unwrap();
        // The same receiver, found the other way.
        if peers
            .iter()
            .any(|(other, p)| *other != id && p.addr.ip() == addr.ip())
        {
            return false;
        }
        let new = peers
            .get(&id)
            .is_none_or(|p| p.name != peer.name || p.model != peer.model);
        let notice = Notice::Found {
            id: id.clone(),
            name: peer.name.clone(),
            model: peer.model.clone(),
        };
        peers.insert(id.clone(), peer);
        drop(peers);
        if new {
            tracing::info!(id, "found a receiver");
            let _ = self.notices.send(notice);
        }
        true
    }

    fn forget(&self, id: &str) {
        if self.peers.lock().unwrap().remove(id).is_some() {
            tracing::info!(id, "lost a receiver");
            let _ = self.notices.send(Notice::Lost { id: id.into() });
        }
    }

    fn forget_all(&self) {
        let ids: Vec<String> = self
            .peers
            .lock()
            .unwrap()
            .drain()
            .map(|(id, _)| id)
            .collect();
        for id in ids {
            let _ = self.notices.send(Notice::Lost { id });
        }
    }
}

/// owly-airdrop's sender, under the name set, else the computer's.
pub async fn new_sender(state_dir: &Path) -> io::Result<Sender> {
    tokio::fs::create_dir_all(state_dir).await?;
    let name = crate::settings::display_name().await;
    // The service ID is reused as the sender's id (MDNS-3).
    let id = receive::load_or_generate_service_id(state_dir).await?;
    Sender::new(sender::Config::new(name, id))
}

/// Moves the end of a running browse to `end`, earlier or later. Whether
/// it moved.
fn move_end(current: &watch::Sender<Instant>, end: Instant) -> bool {
    current.send_if_modified(|current| {
        let moved = end != *current;
        *current = end;
        moved
    })
}

/// Ends when the time of the browse is up, following changes of its end.
async fn time_up(end: &mut watch::Receiver<Instant>) {
    loop {
        let deadline = *end.borrow_and_update();
        tokio::select! {
            () = tokio::time::sleep_until(deadline) => {
                if *end.borrow() <= Instant::now() {
                    return;
                }
            }
            changed = end.changed() => {
                if changed.is_err() {
                    return;
                }
            }
        }
    }
}

/// The end each program browsing asked for, by its D-Bus name.
#[derive(Debug, Default)]
struct Clients(HashMap<String, Instant>);

/// What `Clients::remove` did.
#[derive(Debug, PartialEq)]
enum Removed {
    /// The program wasn't browsing.
    NotThere,
    /// Others browse on, until this end.
    Others(Instant),
    /// It was the last one.
    Last,
}

impl Clients {
    /// Sets `client`'s end. Returns the latest end of all.
    fn set(&mut self, client: &str, end: Instant) -> Instant {
        self.0.insert(client.to_owned(), end);
        self.latest().expect("just inserted")
    }

    fn remove(&mut self, client: &str) -> Removed {
        if self.0.remove(client).is_none() {
            return Removed::NotThere;
        }
        match self.latest() {
            Some(latest) => Removed::Others(latest),
            None => Removed::Last,
        }
    }

    fn latest(&self) -> Option<Instant> {
        self.0.values().max().copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv6Addr;

    fn browsing() -> (Arc<Browsing>, mpsc::UnboundedReceiver<Notice>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let notify: Notify = Arc::new(|| {});
        let b = Browsing::new(Radio::new(), tx, notify, PathBuf::from("/nonexistent"));
        (b, rx)
    }

    fn receiver(name: &str) -> Receiver {
        Receiver {
            computer_name: name.into(),
            model_name: Some("iPhone13,2".into()),
            record: None,
        }
    }

    fn addr(last: u16) -> SocketAddrV6 {
        SocketAddrV6::new(Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, last), 8770, 0, 3)
    }

    #[test]
    fn a_receiver_is_announced_once() {
        let (b, mut rx) = browsing();
        b.found("a".into(), receiver("iPhone A12"), addr(1), 7);
        b.found("a".into(), receiver("iPhone A12"), addr(1), 7);
        assert!(matches!(rx.try_recv(), Ok(Notice::Found { id, .. }) if id == "a"));
        assert!(rx.try_recv().is_err());
        let peer = b.peer("a").unwrap();
        assert_eq!((peer.name.as_str(), peer.flags), ("iPhone A12", 7));
    }

    #[test]
    fn the_same_address_found_the_other_way_is_not_listed_twice() {
        let (b, mut rx) = browsing();
        assert!(b.found("instance".into(), receiver("Mac"), addr(1), 0));
        assert!(!b.found("02:00:00:00:00:01".into(), receiver("Mac"), addr(1), 0));
        assert!(rx.try_recv().is_ok());
        assert!(rx.try_recv().is_err());
        assert!(b.peer("02:00:00:00:00:01").is_none());
        // Once the mDNS entry expires, the AWDL address lists it again.
        b.forget("instance");
        assert!(b.found("02:00:00:00:00:01".into(), receiver("Mac"), addr(1), 0));
    }

    #[test]
    fn browsing_lasts_until_the_latest_client() {
        let now = Instant::now();
        let mut clients = Clients::default();
        assert_eq!(
            clients.set(":1.1", now + Duration::from_secs(60)),
            now + Duration::from_secs(60)
        );
        // A shorter end doesn't cut the other's.
        assert_eq!(
            clients.set(":1.2", now + Duration::from_secs(10)),
            now + Duration::from_secs(60)
        );
        assert_eq!(
            clients.set(":1.2", now + Duration::from_secs(90)),
            now + Duration::from_secs(90)
        );
    }

    #[test]
    fn a_client_that_stops_only_takes_back_its_own_end() {
        let now = Instant::now();
        let mut clients = Clients::default();
        clients.set(":1.1", now + Duration::from_secs(60));
        clients.set(":1.2", now + Duration::from_secs(10));
        assert_eq!(clients.remove(":1.9"), Removed::NotThere);
        assert_eq!(
            clients.remove(":1.1"),
            Removed::Others(now + Duration::from_secs(10))
        );
        assert_eq!(clients.remove(":1.2"), Removed::Last);
        assert_eq!(clients.remove(":1.2"), Removed::NotThere);
    }

    #[test]
    fn the_end_moves_both_ways() {
        let now = Instant::now();
        let (end, _rx) = watch::channel(now + Duration::from_secs(60));
        assert!(move_end(&end, now + Duration::from_secs(10)));
        assert_eq!(*end.borrow(), now + Duration::from_secs(10));
        assert!(!move_end(&end, now + Duration::from_secs(10)));
    }

    #[test]
    fn known_receivers_are_listed() {
        let (b, _rx) = browsing();
        assert!(b.peers().is_empty());
        b.found("b".into(), receiver("iPad"), addr(2), 0);
        b.found("a".into(), receiver("iPhone"), addr(1), 0);
        let peers = b.peers();
        assert_eq!(peers.len(), 2);
        assert_eq!(peers[0], ("a".into(), "iPhone".into(), "iPhone13,2".into()));
        b.forget_all();
        assert!(b.peers().is_empty());
    }

    #[test]
    fn a_new_browse_forgets_earlier_receivers() {
        let (b, mut rx) = browsing();
        b.found("a".into(), receiver("iPhone"), addr(1), 0);
        let _ = rx.try_recv();
        b.forget_all();
        assert!(matches!(rx.try_recv(), Ok(Notice::Lost { id }) if id == "a"));
        assert!(b.peer("a").is_none());
    }
}
