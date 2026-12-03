//! owlyd's radio, shared by visibility, browsing and sending.
//!
//! The daemon holds at most one lease. The first user takes it, the others
//! share it, and the last one to leave gives it back. The lease is taken
//! with no limit of its own: each user keeps its own timer. If the daemon
//! dies, owlyd ends the lease when the daemon's bus connection goes away.

use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use futures_util::StreamExt;
use owly_awdl::MacAddr;
use owlyd::api::{self, LinkInfo, RadioProxy};
use tokio::sync::watch;

use crate::wifi;
use tuxdrop_common::i18n::gettext;

/// Why the radio could not be taken, mapped to the session API's errors.
#[derive(Debug)]
pub enum StartError {
    /// Already starting, or another program holds the radio.
    Busy(String),
    /// owlyd says to try again later, for example on the wrong channel.
    NotNow(String),
    /// No usable radio, or it failed to come up.
    NoRadio(String),
    /// polkit refused the lease.
    NotAuthorized(String),
    /// owlyd can't be reached.
    Unavailable(String),
    /// Stopped while starting: not an error for the caller.
    Cancelled,
}

pub struct Radio {
    /// Held while taking or giving back the lease, so that users come and
    /// go one at a time.
    held: tokio::sync::Mutex<Option<Held>>,
    /// The system bus connection leases belong to, kept for the daemon's
    /// lifetime.
    proxy: Mutex<Option<RadioProxy<'static>>>,
    /// The generation of the last lease the radio ended on its own.
    /// Generations are the daemon's own count of leases: owlyd's ids may
    /// start again when it restarts.
    lost: watch::Sender<u64>,
    generations: AtomicU64,
    /// Whether the daemon holds a lease, or is taking one.
    busy: watch::Sender<bool>,
    /// Set, under `held`, once the daemon is restarting: no lease is taken
    /// any more.
    closed: AtomicBool,
}

/// `busy` while a lease is being taken: back to false when dropped before
/// `done`, as when taking it fails or is cancelled.
struct Taking<'a> {
    busy: &'a watch::Sender<bool>,
    done: bool,
}

impl<'a> Taking<'a> {
    fn start(busy: &'a watch::Sender<bool>) -> Self {
        busy.send_replace(true);
        Taking { busy, done: false }
    }

    /// The lease is held: `busy` stays true until it is given back.
    fn done(&mut self) {
        self.done = true;
    }
}

impl Drop for Taking<'_> {
    fn drop(&mut self) {
        if !self.done {
            self.busy.send_replace(false);
        }
    }
}

struct Held {
    id: u64,
    generation: u64,
    link: LinkInfo,
    users: usize,
    /// Wi-Fi connections that were up before the lease.
    wifi: Vec<wifi::Connection>,
}

/// A share of the lease. Dropping it, or `release`, gives the share back.
pub struct Hold {
    radio: Arc<Radio>,
    pub id: u64,
    generation: u64,
    pub link: LinkInfo,
    done: bool,
}

impl Radio {
    pub fn new() -> Arc<Self> {
        Arc::new(Radio {
            held: tokio::sync::Mutex::new(None),
            proxy: Mutex::new(None),
            lost: watch::Sender::new(0),
            generations: AtomicU64::new(1),
            busy: watch::Sender::new(false),
            closed: AtomicBool::new(false),
        })
    }

    /// Stops taking leases if nobody holds one, so that the daemon can
    /// restart without a request starting meanwhile. False if a lease is
    /// held.
    pub async fn close_if_idle(&self) -> bool {
        let held = self.held.lock().await;
        if held.is_some() {
            return false;
        }
        self.closed.store(true, Ordering::Relaxed);
        true
    }

    /// Takes a share of the lease, taking the lease first if nobody holds
    /// it.
    pub async fn hold(self: &Arc<Self>) -> Result<Hold, StartError> {
        let mut held = self.held.lock().await;
        if let Some(h) = held.as_mut() {
            h.users += 1;
            return Ok(Hold {
                radio: self.clone(),
                id: h.id,
                generation: h.generation,
                link: h.link.clone(),
                done: false,
            });
        }
        if self.closed.load(Ordering::Relaxed) {
            return Err(StartError::NotNow(gettext(
                "TuxDrop is restarting to use the new receive folder. Try again in a few seconds.",
            )));
        }
        let radio = self.proxy().await?;
        let wifi = wifi::active().await;
        // Busy from now on: while owlyd sets the card up, NetworkManager
        // sees it go, and a compatibility probe would report no card.
        let mut taking = Taking::start(&self.busy);
        let (id, link) = radio.acquire(0).await.map_err(start_error)?;
        let Some(link) = LinkInfo::from_dict(&link) else {
            let _ = radio.release(id).await;
            wifi::restore(wifi).await;
            return Err(StartError::NoRadio(
                "owlyd gave no link for the lease.".into(),
            ));
        };
        taking.done();
        tracing::info!(
            lease = id,
            "took the radio: {} ({})",
            link.interface,
            link.address
        );
        let generation = self.generations.fetch_add(1, Ordering::Relaxed);
        *held = Some(Held {
            id,
            generation,
            link: link.clone(),
            users: 1,
            wifi,
        });
        Ok(Hold {
            radio: self.clone(),
            id,
            generation,
            link,
            done: false,
        })
    }

    /// Follows whether the daemon holds a lease. Turns false once Wi-Fi is
    /// back.
    pub fn busy(&self) -> watch::Receiver<bool> {
        self.busy.subscribe()
    }

    /// The AWDL peers the radio hears now. Empty if it can't say.
    pub async fn peers(&self) -> Vec<MacAddr> {
        let Some(radio) = self.proxy.lock().unwrap().clone() else {
            return Vec::new();
        };
        let peers = radio.peers().await.unwrap_or_default();
        peers
            .iter()
            .filter_map(|p| p.get("mac")?.downcast_ref::<String>().ok()?.parse().ok())
            .collect()
    }

    /// Gives back one share of lease `generation`, and the lease with the
    /// last one.
    async fn put_back(&self, generation: u64) {
        let mut held = self.held.lock().await;
        let Some(h) = held.as_mut().filter(|h| h.generation == generation) else {
            // That lease is already over.
            return;
        };
        h.users -= 1;
        if h.users > 0 {
            return;
        }
        let Some(h) = held.take() else { return };
        let id = h.id;
        let radio = self.proxy.lock().unwrap().clone();
        if let Some(radio) = radio
            && let Err(e) = radio.release(id).await
        {
            // The lease may already be over, for example after a radio
            // failure: nothing else to do.
            tracing::debug!(lease = id, "release: {e}");
        }
        tracing::info!(lease = id, "gave the radio back");
        wifi::restore(h.wifi).await;
        self.busy.send_replace(false);
    }

    /// Gives the lease back whoever still holds a share, when the daemon
    /// stops: shares dropped just before give theirs back from tasks that
    /// may not get to run.
    pub async fn shutdown(&self) {
        let Some(h) = self.held.lock().await.take() else {
            return;
        };
        let radio = self.proxy.lock().unwrap().clone();
        if let Some(radio) = radio {
            let _ = radio.release(h.id).await;
        }
        tracing::info!(lease = h.id, "gave the radio back");
        wifi::restore(h.wifi).await;
        self.busy.send_replace(false);
    }

    async fn on_lost(&self, id: u64, reason: &str) {
        // Locked until Wi-Fi is back, so that a new lease notes it as it
        // was before.
        let mut held = self.held.lock().await;
        let Some(h) = held.take_if(|h| h.id == id) else {
            return;
        };
        tracing::warn!(lease = id, "the radio went down: {reason}");
        self.lost.send_replace(h.generation);
        wifi::restore(h.wifi).await;
        self.busy.send_replace(false);
    }

    /// The proxy to owlyd, connecting on first use and following the
    /// radio's state from then on.
    async fn proxy(self: &Arc<Self>) -> Result<RadioProxy<'static>, StartError> {
        if let Some(radio) = self.proxy.lock().unwrap().clone() {
            return Ok(radio);
        }
        let conn = api::connect(None).await.map_err(start_error)?;
        let radio = api::radio(&conn).await.map_err(start_error)?;
        let mut states = radio.receive_radio_state().await.map_err(start_error)?;
        let this = Arc::downgrade(self);
        tokio::spawn(async move {
            while let Some(signal) = states.next().await {
                let Ok(args) = signal.args() else { continue };
                if args.state != "idle" {
                    continue;
                }
                let Some(this) = this.upgrade() else { return };
                this.on_lost(args.lease, &args.reason).await;
            }
        });
        *self.proxy.lock().unwrap() = Some(radio.clone());
        Ok(radio)
    }
}

impl Hold {
    /// Gives the share back and waits until it is done. Cancelling the wait
    /// does not cancel giving it back.
    pub async fn release(mut self) {
        self.done = true;
        let (radio, generation) = (self.radio.clone(), self.generation);
        let _ = tokio::spawn(async move { radio.put_back(generation).await }).await;
    }

    /// Whether the radio ended this lease on its own.
    pub fn is_gone(&self) -> bool {
        *self.radio.lost.borrow() >= self.generation
    }

    /// Ends when the radio ends this lease on its own, including before
    /// this is called.
    pub fn gone(&self) -> impl Future<Output = ()> + Send + 'static {
        let mut lost = self.radio.lost.subscribe();
        let generation = self.generation;
        async move {
            loop {
                if *lost.borrow_and_update() >= generation {
                    return;
                }
                if lost.changed().await.is_err() {
                    std::future::pending::<()>().await;
                }
            }
        }
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        if self.done {
            return;
        }
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            let (radio, generation) = (self.radio.clone(), self.generation);
            runtime.spawn(async move { radio.put_back(generation).await });
        }
    }
}

fn start_error(e: zbus::Error) -> StartError {
    match api::api_error(&e) {
        Some(("Busy", m)) => StartError::Busy(m),
        Some(("NotNow", m)) => StartError::NotNow(m),
        Some(("NotAuthorized", m)) => StartError::NotAuthorized(m),
        Some((_, m)) => StartError::NoRadio(m),
        None if api::unreachable(&e) => StartError::Unavailable(
            gettext("owlyd can't be reached ({error}). Is owly installed?")
                .replace("{error}", &e.to_string()),
        ),
        None => StartError::NoRadio(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busy_while_taking_a_lease() {
        let busy = watch::Sender::new(false);
        // Failed or cancelled: busy again false.
        drop(Taking::start(&busy));
        assert!(!*busy.borrow());
        // Held: busy until the lease is given back.
        let mut taking = Taking::start(&busy);
        assert!(*busy.borrow());
        taking.done();
        drop(taking);
        assert!(*busy.borrow());
    }
}
