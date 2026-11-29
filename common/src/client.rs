//! A client of the session daemon, for the programs that send files.

use zbus::proxy;

// The names have to be literals here. A test checks them against the
// identifiers after a rename.
/// The session daemon's API, as documented in `docs/architecture.md`. Only
/// what the command line and the receiver picker need is here.
#[proxy(
    interface = "io.github.antonin_biernacki.OwlyPost.Daemon1",
    default_service = "io.github.antonin_biernacki.OwlyPost",
    default_path = "/io/github/antonin_biernacki/OwlyPost"
)]
pub trait Daemon {
    /// Becomes visible for `seconds`, 0 meaning until `Stop`. When already
    /// visible, only the end changes.
    fn set_visible(&self, seconds: u32) -> zbus::Result<()>;

    /// Stops being visible.
    fn stop(&self) -> zbus::Result<()>;

    /// Looks for nearby receivers for `seconds`, 0 meaning to stop.
    fn browse(&self, seconds: u32) -> zbus::Result<()>;

    /// The receivers found by the running or the last browse: id, name,
    /// model. To call after `Browse`, since a browse that already runs
    /// sends no `PeerFound` again for them.
    fn peers(&self) -> zbus::Result<Vec<(String, String, String)>>;

    /// Sends `files`, absolute paths, to `receiver`, an id from
    /// `PeerFound`. Returns the transfer's id.
    fn send(&self, files: &[&str], receiver: &str) -> zbus::Result<u64>;

    /// Cancels transfer `id`, which ends with `SendFailed`.
    fn cancel(&self, id: u64) -> zbus::Result<()>;

    /// A receiver answered while browsing. `name` and `model` are its own.
    #[zbus(signal)]
    fn peer_found(&self, id: &str, name: &str, model: &str) -> zbus::Result<()>;

    /// The receiver `id` went away, or a new browse started.
    #[zbus(signal)]
    fn peer_lost(&self, id: &str) -> zbus::Result<()>;

    /// The receiver accepted transfer `id`: the upload starts.
    #[zbus(signal)]
    fn send_accepted(&self, id: u64) -> zbus::Result<()>;

    /// The receiver declined transfer `id`, or did not answer in time.
    #[zbus(signal)]
    fn send_declined(&self, id: u64) -> zbus::Result<()>;

    /// Transfer `id` reached the receiver.
    #[zbus(signal)]
    fn send_done(&self, id: u64) -> zbus::Result<()>;

    /// Transfer `id` failed or was cancelled.
    #[zbus(signal)]
    fn send_failed(&self, id: u64, reason: &str) -> zbus::Result<()>;

    /// Whether the radio can be used, as a word: `ready`, `no-card`...
    #[zbus(property)]
    fn compatibility(&self) -> zbus::Result<String>;

    /// Whether becoming visible turns off the Wi-Fi connection that is up.
    #[zbus(property)]
    fn turns_wifi_off(&self) -> zbus::Result<bool>;

    /// `off`, `starting` or `visible`.
    #[zbus(property)]
    fn state(&self) -> zbus::Result<String>;

    /// When visibility ends, in seconds since the Unix epoch. 0 when off,
    /// or when visible until `Stop`.
    #[zbus(property)]
    fn visible_until(&self) -> zbus::Result<u64>;
}

/// The kind of Apple device, from the model a receiver announces, such as
/// `iPhone13,2`. Unknown or empty models give `Other`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Phone,
    Tablet,
    Computer,
    Other,
}

impl Kind {
    pub fn from_model(model: &str) -> Kind {
        if model.starts_with("iPhone") {
            Kind::Phone
        } else if model.starts_with("iPad") {
            Kind::Tablet
        } else if model.starts_with("Mac") || model.starts_with("iMac") {
            Kind::Computer
        } else {
            Kind::Other
        }
    }

    /// How the device is called, `None` when unknown.
    pub fn name(self) -> Option<&'static str> {
        match self {
            Kind::Phone => Some("iPhone"),
            Kind::Tablet => Some("iPad"),
            Kind::Computer => Some("Mac"),
            Kind::Other => None,
        }
    }
}

/// What a device needs to answer, to say after none did.
pub const CHECK_DEVICE: &str = "Check that the device is unlocked, with its screen on, and that AirDrop is set to Everyone for 10 Minutes.";

/// `text` from another device, safe to show: control characters, which
/// could drive a terminal, are dropped, and so are spaces around it.
pub fn clean(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .to_owned()
}

/// The message of a D-Bus error, without its name when the daemon gave a
/// message. It may quote another device, so it is cleaned like its text.
pub fn error_message(e: &zbus::Error) -> String {
    let message = match e {
        zbus::Error::MethodError(_, Some(message), _) => message.clone(),
        zbus::Error::MethodError(name, None, _) => name.to_string(),
        e => e.to_string(),
    };
    clean(&message)
}

/// Whether `e` says the daemon isn't running and can't be started.
pub fn not_running(e: &zbus::Error) -> bool {
    matches!(
        e,
        zbus::Error::MethodError(name, _, _)
            if name.as_str() == "org.freedesktop.DBus.Error.ServiceUnknown"
                || name.as_str() == "org.freedesktop.DBus.Error.NameHasNoOwner"
                || name.as_str() == "org.freedesktop.DBus.Error.Spawn.ChildExited"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DBUS_INTERFACE, DBUS_NAME, OBJECT_PATH};

    #[test]
    fn proxy_names_match_identifiers() {
        let source = include_str!("client.rs");
        assert!(source.contains(&format!("interface = \"{DBUS_INTERFACE}\"")));
        assert!(source.contains(&format!("default_service = \"{DBUS_NAME}\"")));
        assert!(source.contains(&format!("default_path = \"{OBJECT_PATH}\"")));
    }

    #[test]
    fn control_characters_are_dropped() {
        assert_eq!(clean("iPhone\x1b[2J A12\n"), "iPhone[2J A12");
    }

    #[test]
    fn kinds_from_models() {
        assert_eq!(Kind::from_model("iPhone13,2"), Kind::Phone);
        assert_eq!(Kind::from_model("iPad8,1"), Kind::Tablet);
        assert_eq!(Kind::from_model("MacBookPro18,3"), Kind::Computer);
        assert_eq!(Kind::from_model("Mac14,2"), Kind::Computer);
        assert_eq!(Kind::from_model("iMac21,1"), Kind::Computer);
        assert_eq!(Kind::from_model(""), Kind::Other);
        assert_eq!(Kind::from_model("Watch6,1"), Kind::Other);
    }
}
