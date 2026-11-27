//! The session D-Bus API of the daemon.
//!
//! Version 0.1 adds visibility and receiving to it. For now it only
//! reports the daemon's version.

use zbus::interface;

/// The object served at `owlypost_common::OBJECT_PATH`.
pub struct Daemon;

// The interface name has to be a literal here. The test below checks that it
// still matches `owlypost_common::DBUS_INTERFACE` after a rename.
#[interface(name = "io.github.antonin_biernacki.OwlyPost.Daemon1")]
impl Daemon {
    /// The version of the running daemon.
    #[zbus(property)]
    fn version(&self) -> &str {
        env!("CARGO_PKG_VERSION")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::object_server::Interface;

    #[test]
    fn interface_name_matches_identifiers() {
        assert_eq!(Daemon::name().as_str(), owlypost_common::DBUS_INTERFACE);
    }
}
