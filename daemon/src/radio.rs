//! Visibility: holding owlyd's radio for a while, and giving it back.
//!
//! The lease is taken with no limit of its own. The daemon keeps the timer,
//! so that a visibility period can be changed while it runs. If the daemon
//! dies, owlyd ends the lease when the daemon's bus connection goes away.

use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures_util::StreamExt;
use owlyd::api::{self, LinkInfo, RadioProxy};
use tokio::task::AbortHandle;

use crate::receive::{Receiving, Session};

/// How long the mDNS goodbye has to leave before the radio is given back.
const GOODBYE_DELAY: Duration = Duration::from_secs(1);
use crate::wifi;

/// Where visibility stands, as the `State` property says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Off,
    Starting,
    Visible,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Off => "off",
            State::Starting => "starting",
            State::Visible => "visible",
        }
    }
}

/// Why visibility could not start, mapped to the session API's errors.
#[derive(Debug)]
pub enum StartError {
    /// Visibility is already starting.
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

/// Called after every change, to emit the properties that changed.
pub type Notify = Arc<dyn Fn() + Send + Sync>;

pub struct Visibility {
    inner: Mutex<Inner>,
    notify: Notify,
    receiving: Arc<Receiving>,
}

#[derive(Default)]
struct Inner {
    starting: bool,
    lease: Option<Lease>,
    /// The system bus connection the lease belongs to, kept for the
    /// daemon's lifetime.
    radio: Option<RadioProxy<'static>>,
}

struct Lease {
    id: u64,
    link: LinkInfo,
    /// `None`: until turned off.
    until: Option<SystemTime>,
    timer: Option<AbortHandle>,
    /// Wi-Fi connections that were up before the lease.
    wifi: Vec<wifi::Connection>,
    /// The receiver on the lease's link. Dropped before the lease ends.
    session: Option<Session>,
}

impl Visibility {
    pub fn new(notify: Notify, receiving: Arc<Receiving>) -> Arc<Self> {
        Arc::new(Visibility {
            inner: Mutex::new(Inner::default()),
            notify,
            receiving,
        })
    }

    pub fn state(&self) -> State {
        let inner = self.inner.lock().unwrap();
        if inner.lease.is_some() {
            State::Visible
        } else if inner.starting {
            State::Starting
        } else {
            State::Off
        }
    }

    /// Seconds since the Unix epoch. 0 when off, or visible until turned
    /// off.
    pub fn visible_until(&self) -> u64 {
        let inner = self.inner.lock().unwrap();
        inner
            .lease
            .as_ref()
            .and_then(|l| l.until)
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs())
    }

    /// Becomes visible for `seconds`, 0 meaning until turned off. When
    /// already visible, only the end changes.
    pub async fn set_visible(self: &Arc<Self>, seconds: u32) -> Result<(), StartError> {
        {
            let mut inner = self.inner.lock().unwrap();
            if inner.starting {
                return Err(StartError::Busy("Visibility is already starting.".into()));
            }
            if let Some(lease) = inner.lease.as_mut() {
                self.set_timer(lease, seconds);
                drop(inner);
                tracing::info!("visibility changed: {}", describe(seconds));
                (self.notify)();
                return Ok(());
            }
            inner.starting = true;
        }
        (self.notify)();

        let result = self.acquire().await;
        let mut inner = self.inner.lock().unwrap();
        inner.starting = false;
        match result {
            Ok((radio, mut lease)) => {
                tracing::info!(
                    lease = lease.id,
                    "visible on {} ({}): {}",
                    lease.link.interface,
                    lease.link.address,
                    describe(seconds)
                );
                self.set_timer(&mut lease, seconds);
                inner.radio = Some(radio);
                inner.lease = Some(lease);
                drop(inner);
                (self.notify)();
                Ok(())
            }
            Err(e) => {
                drop(inner);
                tracing::warn!("visibility didn't start: {e:?}");
                (self.notify)();
                Err(e)
            }
        }
    }

    /// Stops being visible and gives the radio back. Nothing happens when
    /// already off.
    pub async fn stop(&self, reason: &str) {
        let (lease, radio) = {
            let mut inner = self.inner.lock().unwrap();
            (inner.lease.take(), inner.radio.clone())
        };
        let Some(mut lease) = lease else {
            return;
        };
        if let Some(timer) = &lease.timer {
            timer.abort();
        }
        let had_session = lease.session.take().is_some();
        (self.notify)();
        tracing::info!(lease = lease.id, "visibility stopped: {reason}");
        if had_session {
            // Dropping the session sends the mDNS goodbye. Leave it time to
            // go out on awdl0 before the link goes away.
            tokio::time::sleep(GOODBYE_DELAY).await;
        }
        if let Some(radio) = radio
            && let Err(e) = radio.release(lease.id).await
        {
            // The lease may already be over, for example after a radio
            // failure: nothing else to do.
            tracing::debug!(lease = lease.id, "release: {e}");
        }
        wifi::restore(lease.wifi).await;
    }

    /// The radio ended the lease on its own: the card went away, or
    /// another failure.
    async fn lost(&self, id: u64, reason: &str) {
        let lease = {
            let mut inner = self.inner.lock().unwrap();
            match &inner.lease {
                Some(l) if l.id == id => inner.lease.take(),
                _ => None,
            }
        };
        let Some(mut lease) = lease else {
            return;
        };
        if let Some(timer) = &lease.timer {
            timer.abort();
        }
        drop(lease.session.take());
        tracing::warn!(lease = id, "the radio went down: {reason}");
        (self.notify)();
        wifi::restore(lease.wifi).await;
    }

    async fn acquire(self: &Arc<Self>) -> Result<(RadioProxy<'static>, Lease), StartError> {
        let radio = self.radio().await?;
        let wifi = wifi::active().await;
        let (id, link) = radio.acquire(0).await.map_err(start_error)?;
        let Some(link) = LinkInfo::from_dict(&link) else {
            let _ = radio.release(id).await;
            return Err(StartError::NoRadio(
                "owlyd gave no link for the lease.".into(),
            ));
        };
        let session = match self.receiving.start(&link).await {
            Ok(session) => session,
            Err(e) => {
                let _ = radio.release(id).await;
                wifi::restore(wifi).await;
                return Err(StartError::NoRadio(format!(
                    "Cannot receive on {}: {e}",
                    link.interface
                )));
            }
        };
        Ok((
            radio,
            Lease {
                id,
                link,
                until: None,
                timer: None,
                wifi,
                session: Some(session),
            },
        ))
    }

    /// The proxy to owlyd, connecting on first use and following the
    /// radio's state from then on.
    async fn radio(self: &Arc<Self>) -> Result<RadioProxy<'static>, StartError> {
        if let Some(radio) = self.inner.lock().unwrap().radio.clone() {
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
                this.lost(args.lease, &args.reason).await;
            }
        });
        self.inner.lock().unwrap().radio = Some(radio.clone());
        Ok(radio)
    }

    fn set_timer(self: &Arc<Self>, lease: &mut Lease, seconds: u32) {
        if let Some(timer) = lease.timer.take() {
            timer.abort();
        }
        if seconds == 0 {
            lease.until = None;
            return;
        }
        let duration = Duration::from_secs(seconds.into());
        lease.until = Some(SystemTime::now() + duration);
        let this = Arc::downgrade(self);
        let task = tokio::spawn(async move {
            tokio::time::sleep(duration).await;
            if let Some(this) = this.upgrade() {
                this.stop("time is up").await;
            }
        });
        lease.timer = Some(task.abort_handle());
    }
}

fn describe(seconds: u32) -> String {
    if seconds == 0 {
        "until turned off".into()
    } else {
        format!("for {seconds} s")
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
