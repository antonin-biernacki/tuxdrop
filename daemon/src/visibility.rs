//! Visibility: receiving on a share of owlyd's radio for a while.
//!
//! The daemon keeps the timer, so that a visibility period can be changed
//! while it runs.

use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::task::AbortHandle;

use crate::radio::{Hold, Radio, StartError};
use crate::receive::{Receiving, Session};
use tuxdrop_common::i18n::gettext;

/// How long the mDNS goodbye has to leave before the radio is given back.
const GOODBYE_DELAY: Duration = Duration::from_secs(1);

/// Where visibility stands, as the `State` property says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Off,
    Starting,
    Visible,
    /// Visibility ended, and the radio is being given back: owly can take
    /// several seconds to bring Wi-Fi back.
    Stopping,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Off => "off",
            State::Starting => "starting",
            State::Visible => "visible",
            State::Stopping => "stopping",
        }
    }
}

/// Called after every change, to emit the properties that changed.
pub type Notify = Arc<dyn Fn() + Send + Sync>;

pub struct Visibility {
    inner: Mutex<Inner>,
    notify: Notify,
    radio: Arc<Radio>,
    receiving: Arc<Receiving>,
}

#[derive(Default)]
struct Inner {
    starting: bool,
    /// `stop` was called while starting.
    stop_starting: bool,
    /// `stop` is giving the radio back.
    stopping: bool,
    visible: Option<Visible>,
}

struct Visible {
    hold: Hold,
    /// `None`: until turned off.
    until: Option<SystemTime>,
    timer: Option<AbortHandle>,
    /// Ends visibility if the radio ends the lease on its own.
    watch: AbortHandle,
    /// The receiver on the lease's link. Dropped before the share is given
    /// back.
    session: Option<Session>,
}

impl Visibility {
    pub fn new(notify: Notify, radio: Arc<Radio>, receiving: Arc<Receiving>) -> Arc<Self> {
        Arc::new(Visibility {
            inner: Mutex::new(Inner::default()),
            notify,
            radio,
            receiving,
        })
    }

    pub fn state(&self) -> State {
        let inner = self.inner.lock().unwrap();
        if inner.visible.is_some() {
            State::Visible
        } else if inner.starting {
            State::Starting
        } else if inner.stopping {
            State::Stopping
        } else {
            State::Off
        }
    }

    /// Seconds since the Unix epoch. 0 when off, or visible until turned
    /// off.
    pub fn visible_until(&self) -> u64 {
        let inner = self.inner.lock().unwrap();
        inner
            .visible
            .as_ref()
            .and_then(|v| v.until)
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs())
    }

    /// Becomes visible for `seconds`, 0 meaning until turned off. When
    /// already visible, only the end changes.
    pub async fn set_visible(self: &Arc<Self>, seconds: u32) -> Result<(), StartError> {
        {
            let mut inner = self.inner.lock().unwrap();
            if inner.starting {
                return Err(StartError::Busy(gettext("Visibility is already starting.")));
            }
            if inner.stopping {
                return Err(StartError::NotNow(gettext(
                    "TuxDrop is stopping. Try again in a few seconds.",
                )));
            }
            if let Some(visible) = inner.visible.as_mut() {
                self.set_timer(visible, seconds);
                drop(inner);
                tracing::info!("visibility changed: {}", describe(seconds));
                (self.notify)();
                return Ok(());
            }
            inner.starting = true;
            inner.stop_starting = false;
        }
        (self.notify)();

        let result = self.start().await;
        // Checked under the lock that `lost` takes, so that a lease that
        // ends from now on is seen there.
        let failed = {
            let mut inner = self.inner.lock().unwrap();
            inner.starting = false;
            match result {
                Err(e) => Err(e),
                Ok(visible) if visible.hold.is_gone() => Ok(Some((
                    visible,
                    StartError::NoRadio(gettext("The radio went down.")),
                ))),
                Ok(visible) if inner.stop_starting => Ok(Some((visible, StartError::Cancelled))),
                Ok(mut visible) => {
                    tracing::info!(
                        lease = visible.hold.id,
                        "visible on {}: {}",
                        visible.hold.link.interface,
                        describe(seconds)
                    );
                    self.set_timer(&mut visible, seconds);
                    inner.visible = Some(visible);
                    Ok(None)
                }
            }
        };
        let outcome = match failed {
            Ok(None) => Ok(()),
            Ok(Some((visible, e))) => {
                visible.watch.abort();
                drop(visible.session);
                visible.hold.release().await;
                Err(e)
            }
            Err(e) => Err(e),
        };
        (self.notify)();
        match outcome {
            Err(StartError::Cancelled) => {
                tracing::info!("visibility stopped while starting");
                Ok(())
            }
            Err(e) => {
                tracing::warn!("visibility didn't start: {e:?}");
                Err(e)
            }
            Ok(()) => Ok(()),
        }
    }

    /// Stops being visible and gives the share of the radio back. Nothing
    /// happens when already off.
    pub async fn stop(&self, reason: &str) {
        let visible = {
            let mut inner = self.inner.lock().unwrap();
            if inner.starting {
                // `set_visible` gives back what it took once it is done.
                inner.stop_starting = true;
            }
            let visible = inner.visible.take();
            inner.stopping |= visible.is_some();
            visible
        };
        let Some(mut visible) = visible else {
            return;
        };
        if let Some(timer) = &visible.timer {
            timer.abort();
        }
        visible.watch.abort();
        let had_session = visible.session.take().is_some();
        (self.notify)();
        tracing::info!(lease = visible.hold.id, "visibility stopped: {reason}");
        if had_session {
            // Dropping the session sends the mDNS goodbye. Leave it time to
            // go out on awdl0 before the link may go away.
            tokio::time::sleep(GOODBYE_DELAY).await;
        }
        visible.hold.release().await;
        self.inner.lock().unwrap().stopping = false;
        (self.notify)();
    }

    /// The radio ended lease `id` on its own.
    fn lost(&self, id: u64) {
        let visible = self
            .inner
            .lock()
            .unwrap()
            .visible
            .take_if(|v| v.hold.id == id);
        let Some(visible) = visible else {
            return;
        };
        if let Some(timer) = &visible.timer {
            timer.abort();
        }
        tracing::warn!(lease = id, "visibility stopped: the radio went down");
        drop(visible);
        (self.notify)();
    }

    async fn start(self: &Arc<Self>) -> Result<Visible, StartError> {
        if self.receiving.folder_deleted() {
            self.receiving.folder_gone.notify_one();
            return Err(StartError::NotNow(gettext(
                "The receive folder was deleted. TuxDrop is restarting to create it again. Try again in a few seconds.",
            )));
        }
        if self.receiving.folder_moved() {
            return Err(StartError::NotNow(gettext(
                "The receive folder was renamed or moved. TuxDrop is restarting to use the folder set. Try again in a few seconds.",
            )));
        }
        let hold = self.radio.hold().await?;
        let session = match self.receiving.start(&hold.link).await {
            Ok(session) => session,
            Err(e) => {
                let message = gettext("Cannot receive on {interface}: {error}")
                    .replace("{interface}", &hold.link.interface)
                    .replace("{error}", &e.to_string());
                hold.release().await;
                return Err(StartError::NoRadio(message));
            }
        };
        let (gone, id) = (hold.gone(), hold.id);
        let this = Arc::downgrade(self);
        let watch = tokio::spawn(async move {
            gone.await;
            if let Some(this) = this.upgrade() {
                this.lost(id);
            }
        })
        .abort_handle();
        Ok(Visible {
            hold,
            until: None,
            timer: None,
            watch,
            session: Some(session),
        })
    }

    /// Whether requests are accepted without asking now.
    pub fn accepts_without_asking(&self) -> bool {
        self.inner.lock().unwrap().visible.is_some() && self.receiving.accepts_without_asking()
    }

    fn set_timer(self: &Arc<Self>, visible: &mut Visible, seconds: u32) {
        self.receiving.set_period(seconds);
        if let Some(timer) = visible.timer.take() {
            timer.abort();
        }
        if seconds == 0 {
            visible.until = None;
            return;
        }
        let duration = Duration::from_secs(seconds.into());
        visible.until = Some(SystemTime::now() + duration);
        let this = Arc::downgrade(self);
        let task = tokio::spawn(async move {
            tokio::time::sleep(duration).await;
            // `stop` aborts this timer: it runs in a task of its own, or it
            // would be cancelled before giving the radio back.
            if let Some(this) = this.upgrade() {
                tokio::spawn(async move { this.stop("time is up").await });
            }
        });
        visible.timer = Some(task.abort_handle());
    }
}

fn describe(seconds: u32) -> String {
    if seconds == 0 {
        "until turned off".into()
    } else {
        format!("for {seconds} s")
    }
}
