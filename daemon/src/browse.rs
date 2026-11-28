//! Browsing: finding nearby receivers, as `owly browse` does.
//!
//! Receivers are found two ways at once: over mDNS on the radio's link,
//! and by `/Discover` at each AWDL peer the radio hears. An iPhone's mDNS
//! does not reach `awdl0`, so the second way is the one that finds iPhones,
//! once the Bluetooth LE advertisement has woken them.
//!
//! Found receivers stay known after browsing ends, so that they can be sent
//! to, until the next browse starts.

use std::collections::{HashMap, HashSet};
use std::io;
use std::net::SocketAddrV6;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use owly_airdrop::driver::mdns::Mdns;
use owly_airdrop::driver::sender::Sender;
use owly_airdrop::proto::mdns::{BrowseEvent, RECEIVER_FLAGS, SUPPORTS_DVZIP};
use owly_airdrop::proto::sender::{self, Receiver};
use owly_awdl::MacAddr;
use tokio::sync::{mpsc, watch};
use tokio::task::AbortHandle;
use tokio::time::Instant;

use crate::ble;
use crate::radio::{Hold, Radio, StartError};
use crate::receive;
use crate::visibility::Notify;

/// Apple's receivers listen here, and an AWDL peer with no mDNS is tried
/// here (owly's docs/SPEC.md, MDNS-1 and DISC-5).
const AIRDROP_PORT: u16 = 8770;

/// How long a silent AWDL peer may hold up the others.
const PEER_TIMEOUT: Duration = Duration::from_secs(3);

/// The pause between two rounds over the AWDL peers.
const ROUND_PAUSE: Duration = Duration::from_millis(500);

/// A receiver that answered `/Discover`.
#[derive(Debug, Clone)]
pub struct Peer {
    pub name: String,
    pub model: String,
    pub addr: SocketAddrV6,
    /// Its mDNS TXT flags, which decide how files are compressed.
    #[cfg_attr(not(test), expect(dead_code, reason = "used by sending, next"))]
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
    Busy(String),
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
}

#[derive(Default)]
struct Inner {
    starting: bool,
    run: Option<Run>,
}

struct Run {
    number: u64,
    end: watch::Sender<Instant>,
    task: AbortHandle,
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
        })
    }

    /// Whether browsing is starting or running.
    pub fn active(&self) -> bool {
        let inner = self.inner.lock().unwrap();
        inner.starting || inner.run.is_some()
    }

    /// A receiver found by browsing.
    #[cfg_attr(not(test), expect(dead_code, reason = "used by sending, next"))]
    pub fn peer(&self, id: &str) -> Option<Peer> {
        self.peers.lock().unwrap().get(id).cloned()
    }

    /// Browses for `seconds`, 0 meaning to stop. When already browsing,
    /// only the end changes.
    pub async fn browse(self: &Arc<Self>, seconds: u32) -> Result<(), BrowseError> {
        if seconds == 0 {
            self.stop("asked to stop");
            return Ok(());
        }
        let end = Instant::now() + Duration::from_secs(seconds.into());
        {
            let mut inner = self.inner.lock().unwrap();
            if inner.starting {
                return Err(BrowseError::Busy("Browsing is already starting.".into()));
            }
            if let Some(run) = &inner.run {
                run.end.send_replace(end);
                tracing::info!("browsing changed: for {seconds} s");
                return Ok(());
            }
            inner.starting = true;
        }
        (self.notify)();

        let result = self.start().await;
        let mut inner = self.inner.lock().unwrap();
        inner.starting = false;
        let result = result.map(|(sender, hold, advert)| {
            tracing::info!(lease = hold.id, "browsing for {seconds} s");
            let number = self.runs.fetch_add(1, Ordering::Relaxed);
            let (end_tx, end_rx) = watch::channel(end);
            let task = tokio::spawn(self.clone().run(number, sender, hold, advert, end_rx));
            inner.run = Some(Run {
                number,
                end: end_tx,
                task: task.abort_handle(),
            });
        });
        drop(inner);
        if let Err(e) = &result {
            tracing::warn!("browsing didn't start: {e:?}");
        }
        (self.notify)();
        result
    }

    /// Stops browsing. Nothing happens when not browsing.
    pub fn stop(&self, reason: &str) {
        let run = self.inner.lock().unwrap().run.take();
        if let Some(run) = run {
            // Aborting drops the advertisement and the share of the radio,
            // which gives them back.
            run.task.abort();
            tracing::info!("browsing stopped: {reason}");
            (self.notify)();
        }
    }

    async fn start(&self) -> Result<(Sender, Hold, ble::Registration), BrowseError> {
        // Without the advertisement no iPhone answers: say so at once.
        let advert = ble::advertise().await.map_err(BrowseError::Bluetooth)?;
        let sender = self
            .sender()
            .await
            .map_err(|e| BrowseError::Failed(e.to_string()))?;
        let hold = self.radio.hold().await.map_err(BrowseError::Radio)?;
        self.forget_all();
        Ok((sender, hold, advert))
    }

    async fn sender(&self) -> io::Result<Sender> {
        tokio::fs::create_dir_all(&self.state_dir).await?;
        let name = receive::computer_name().await;
        // The service ID is reused as the sender's id (MDNS-3).
        let id = receive::load_or_generate_service_id(&self.state_dir).await?;
        Sender::new(sender::Config::new(name, id))
    }

    async fn run(
        self: Arc<Self>,
        number: u64,
        sender: Sender,
        hold: Hold,
        advert: ble::Registration,
        mut end: watch::Receiver<Instant>,
    ) {
        let mut lost = self.radio.lost();
        let index = hold.link.index;
        let finding =
            async { tokio::join!(self.by_mdns(&sender, index), self.by_peers(&sender, index)) };
        let time_up = async {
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
        };
        let radio_down = async {
            while lost.changed().await.is_ok() {
                if *lost.borrow_and_update() == hold.id {
                    return;
                }
            }
            std::future::pending().await
        };
        let reason = tokio::select! {
            _ = finding => "nothing left to browse with",
            () = time_up => "time is up",
            () = radio_down => "the radio went down",
        };
        advert.withdraw().await;
        hold.release().await;
        let ended = {
            let mut inner = self.inner.lock().unwrap();
            let mine = inner.run.as_ref().is_some_and(|r| r.number == number);
            mine && inner.run.take().is_some()
        };
        if ended {
            tracing::info!("browsing stopped: {reason}");
            (self.notify)();
        }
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
                answered.insert(mac);
                // UP-1b: no TXT to say, and Apple receivers take DVZip.
                self.found(
                    mac.to_string(),
                    receiver,
                    addr,
                    RECEIVER_FLAGS | SUPPORTS_DVZIP,
                );
            }
            tokio::time::sleep(ROUND_PAUSE).await;
        }
    }

    fn found(&self, id: String, receiver: Receiver, addr: SocketAddrV6, flags: u32) {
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
            return;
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
        b.found("instance".into(), receiver("Mac"), addr(1), 0);
        b.found("02:00:00:00:00:01".into(), receiver("Mac"), addr(1), 0);
        assert!(rx.try_recv().is_ok());
        assert!(rx.try_recv().is_err());
        assert!(b.peer("02:00:00:00:00:01").is_none());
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
