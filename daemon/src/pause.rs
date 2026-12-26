//! AirDrop's pause while Quick Share uses a Wi-Fi network of its own, the
//! receiver's or one opened here: the card has a channel for that and for the Wi-Fi network in use,
//! and none left for AirDrop.

use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::browse::Browsing;
use crate::visibility::{State, Visibility};

pub struct Pause {
    visibility: Arc<Visibility>,
    browsing: Arc<Browsing>,
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    /// The transfers it is for.
    transfers: usize,
    /// Until when to be visible again afterwards, in seconds since the epoch,
    /// 0 meaning until turned off. `None`: not visible.
    until: Option<u64>,
}

/// Lasts until it is dropped, and the others with it.
pub struct Paused(Arc<Pause>);

fn now() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |d| d.as_secs())
}

/// The seconds left, 0 meaning no end. `None`: over.
fn left(until: u64, now: u64) -> Option<u32> {
    if until == 0 {
        return Some(0);
    }
    let left = until.saturating_sub(now);
    (left > 0).then(|| left.try_into().unwrap_or(u32::MAX))
}

impl Pause {
    pub fn new(visibility: Arc<Visibility>, browsing: Arc<Browsing>) -> Arc<Self> {
        Arc::new(Self {
            visibility,
            browsing,
            inner: Mutex::default(),
        })
    }

    pub fn active(&self) -> bool {
        self.inner.lock().unwrap().transfers > 0
    }

    /// Visibility was asked for meanwhile, or, with `None`, turned off. False
    /// when not paused: nothing is noted then.
    pub fn set_visible(&self, seconds: Option<u32>) -> bool {
        let mut inner = self.inner.lock().unwrap();
        if inner.transfers == 0 {
            return false;
        }
        inner.until = seconds.map(|s| if s == 0 { 0 } else { now() + u64::from(s) });
        true
    }

    /// Stops AirDrop and gives its radio back.
    pub async fn start(self: &Arc<Self>) -> Paused {
        {
            let mut inner = self.inner.lock().unwrap();
            if inner.transfers == 0 {
                let visible = self.visibility.state() == State::Visible;
                inner.until = visible.then(|| self.visibility.visible_until());
            }
            inner.transfers += 1;
        }
        let paused = Paused(self.clone());
        let reason = "Quick Share needs the Wi-Fi card";
        let browsing = async {
            if let Some(task) = self.browsing.stop(reason) {
                let _ = task.await;
            }
        };
        tokio::join!(self.visibility.stop(reason), browsing);
        paused
    }
}

impl Drop for Paused {
    fn drop(&mut self) {
        let until = {
            let mut inner = self.0.inner.lock().unwrap();
            inner.transfers -= 1;
            if inner.transfers > 0 {
                return;
            }
            inner.until.take()
        };
        let Some(seconds) = until.and_then(|until| left(until, now())) else {
            return;
        };
        let visibility = self.0.visibility.clone();
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                if let Err(e) = visibility.set_visible(seconds).await {
                    tracing::warn!("AirDrop isn't visible again: {e:?}");
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visibility_goes_on_for_what_is_left() {
        assert_eq!(left(0, 100), Some(0));
        assert_eq!(left(160, 100), Some(60));
        assert_eq!(left(100, 100), None);
        assert_eq!(left(90, 100), None);
    }
}
