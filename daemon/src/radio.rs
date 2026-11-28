//! owlyd's radio, shared by visibility, browsing and sending.
//!
//! The daemon holds at most one lease. The first user takes it, the others
//! share it, and the last one to leave gives it back. The lease is taken
//! with no limit of its own: each user keeps its own timer. If the daemon
//! dies, owlyd ends the lease when the daemon's bus connection goes away.

use std::sync::{Arc, Mutex};

use futures_util::StreamExt;
use owly_awdl::MacAddr;
use owlyd::api::{self, LinkInfo, RadioProxy};
use tokio::sync::watch;

use crate::wifi;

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
}

pub struct Radio {
    /// Held while taking or giving back the lease, so that users come and
    /// go one at a time.
    held: tokio::sync::Mutex<Option<Held>>,
    /// The system bus connection leases belong to, kept for the daemon's
    /// lifetime.
    proxy: Mutex<Option<RadioProxy<'static>>>,
    /// The id of the last lease the radio ended on its own.
    lost: watch::Sender<u64>,
}

struct Held {
    id: u64,
    link: LinkInfo,
    users: usize,
    /// Wi-Fi connections that were up before the lease.
    wifi: Vec<wifi::Connection>,
}

/// A share of the lease. Dropping it, or `release`, gives the share back.
pub struct Hold {
    radio: Arc<Radio>,
    pub id: u64,
    pub link: LinkInfo,
    done: bool,
}

impl Radio {
    pub fn new() -> Arc<Self> {
        Arc::new(Radio {
            held: tokio::sync::Mutex::new(None),
            proxy: Mutex::new(None),
            lost: watch::Sender::new(0),
        })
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
                link: h.link.clone(),
                done: false,
            });
        }
        let radio = self.proxy().await?;
        let wifi = wifi::active().await;
        let (id, link) = radio.acquire(0).await.map_err(start_error)?;
        let Some(link) = LinkInfo::from_dict(&link) else {
            let _ = radio.release(id).await;
            wifi::restore(wifi).await;
            return Err(StartError::NoRadio(
                "owlyd gave no link for the lease.".into(),
            ));
        };
        tracing::info!(
            lease = id,
            "took the radio: {} ({})",
            link.interface,
            link.address
        );
        *held = Some(Held {
            id,
            link: link.clone(),
            users: 1,
            wifi,
        });
        Ok(Hold {
            radio: self.clone(),
            id,
            link,
            done: false,
        })
    }

    /// Follows the leases the radio ends on its own: the card went away,
    /// or another failure. The value is the lease's id.
    pub fn lost(&self) -> watch::Receiver<u64> {
        self.lost.subscribe()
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

    /// Gives back one share of lease `id`, and the lease with the last one.
    async fn put_back(&self, id: u64) {
        let mut held = self.held.lock().await;
        let Some(h) = held.as_mut().filter(|h| h.id == id) else {
            // That lease is already over.
            return;
        };
        h.users -= 1;
        if h.users > 0 {
            return;
        }
        let Some(h) = held.take() else { return };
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
    }

    async fn on_lost(&self, id: u64, reason: &str) {
        let h = {
            let mut held = self.held.lock().await;
            match &*held {
                Some(h) if h.id == id => held.take(),
                _ => None,
            }
        };
        let Some(h) = h else {
            return;
        };
        tracing::warn!(lease = id, "the radio went down: {reason}");
        self.lost.send_replace(id);
        wifi::restore(h.wifi).await;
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
    /// Gives the share back and waits until it is done.
    pub async fn release(mut self) {
        self.done = true;
        self.radio.put_back(self.id).await;
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        if self.done {
            return;
        }
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            let (radio, id) = (self.radio.clone(), self.id);
            runtime.spawn(async move { radio.put_back(id).await });
        }
    }
}

fn start_error(e: zbus::Error) -> StartError {
    match api::api_error(&e) {
        Some(("Busy", m)) => StartError::Busy(m),
        Some(("NotNow", m)) => StartError::NotNow(m),
        Some(("NotAuthorized", m)) => StartError::NotAuthorized(m),
        Some((_, m)) => StartError::NoRadio(m),
        None if api::unreachable(&e) => {
            StartError::Unavailable(format!("owlyd can't be reached ({e}). Is owly installed?"))
        }
        None => StartError::NoRadio(e.to_string()),
    }
}
