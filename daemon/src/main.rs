//! OwlyPost session daemon.
//!
//! Placeholder for version 0.0: it only reports its identity.
//! Receiving and sending arrive in versions 0.1 and 0.2.

fn main() {
    println!(
        "owlypost-daemon {} ({})",
        env!("CARGO_PKG_VERSION"),
        owlypost_common::DBUS_NAME
    );
}
