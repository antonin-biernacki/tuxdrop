//! The session D-Bus API of the daemon.

use std::sync::Arc;

use zbus::interface;
use zbus::object_server::SignalEmitter;

use crate::radio::{StartError, Visibility};

/// The object served at `owlypost_common::OBJECT_PATH`.
pub struct Daemon {
    pub visibility: Arc<Visibility>,
}

/// The API's errors. The prefix has to be a literal: a test checks it
/// against `owlypost_common::APP_ID`.
#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "io.github.antonin_biernacki.OwlyPost.Error")]
pub enum Error {
    #[zbus(error)]
    ZBus(zbus::Error),
    /// Visibility is already starting, or another program holds the radio.
    Busy(String),
    /// Not now: trying again later may work, for example once Wi-Fi is on
    /// another channel.
    NotNow(String),
    /// No usable radio, or it failed to come up.
    NoRadio(String),
    /// Not allowed to take the radio from this session.
    NotAuthorized(String),
    /// owlyd can't be reached: owly is probably not installed.
    Unavailable(String),
}

impl From<StartError> for Error {
    fn from(e: StartError) -> Self {
        match e {
            StartError::Busy(m) => Error::Busy(m),
            StartError::NotNow(m) => Error::NotNow(m),
            StartError::NoRadio(m) => Error::NoRadio(m),
            StartError::NotAuthorized(m) => Error::NotAuthorized(m),
            StartError::Unavailable(m) => Error::Unavailable(m),
        }
    }
}

// The interface name has to be a literal here. A test checks that it still
// matches `owlypost_common::DBUS_INTERFACE` after a rename.
#[interface(name = "io.github.antonin_biernacki.OwlyPost.Daemon1")]
impl Daemon {
    /// Becomes visible to nearby Apple devices for `seconds`, 0 meaning
    /// until `Stop`. When already visible, only the end changes.
    async fn set_visible(&self, seconds: u32) -> Result<(), Error> {
        self.visibility.set_visible(seconds).await?;
        Ok(())
    }

    /// Stops being visible and gives the radio back.
    async fn stop(&self) {
        self.visibility.stop("asked to stop").await;
    }

    /// The daemon's version.
    #[zbus(property)]
    fn version(&self) -> &str {
        env!("CARGO_PKG_VERSION")
    }

    /// `off`, `starting` or `visible`.
    #[zbus(property)]
    fn state(&self) -> &str {
        self.visibility.state().as_str()
    }

    /// When visibility ends, in seconds since the Unix epoch. 0 when off,
    /// or when visible until `Stop`.
    #[zbus(property)]
    fn visible_until(&self) -> u64 {
        self.visibility.visible_until()
    }
}

/// Emits `PropertiesChanged` for the properties that follow visibility.
pub async fn emit_changes(emitter: &SignalEmitter<'_>, daemon: &Daemon) {
    let _ = daemon.state_changed(emitter).await;
    let _ = daemon.visible_until_changed(emitter).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::object_server::Interface;

    #[test]
    fn interface_name_matches_identifiers() {
        assert_eq!(Daemon::name().as_str(), owlypost_common::DBUS_INTERFACE);
    }

    #[test]
    fn error_names_match_identifiers() {
        use zbus::DBusError;
        assert_eq!(
            Error::Busy(String::new()).name().as_str(),
            format!("{}.Error.Busy", owlypost_common::APP_ID)
        );
    }
}
