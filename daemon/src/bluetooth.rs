//! Bluetooth: whether the advertisement that browsing and sending need can
//! be sent, known before browsing, so that the window and the command can
//! say why not without trying.
//!
//! Kept up to date from BlueZ's signals, when BlueZ comes or goes, and
//! every minute.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::StreamExt;
use zbus::MatchRule;
use zbus::fdo::ManagedObjects;

use crate::ble;
use crate::visibility::Notify;

/// How often the state is read again without any event.
const REFRESH: Duration = Duration::from_secs(60);

/// How long events are gathered before reading BlueZ again: turning an
/// adapter on sends several.
const SETTLE: Duration = Duration::from_secs(1);

/// How long BlueZ has to answer. The daemon waits for the first answer
/// before taking its name on the bus, and receiving doesn't need
/// Bluetooth.
const READ_TIMEOUT: Duration = Duration::from_secs(5);

/// Where Bluetooth stands, as the `Bluetooth` property says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// On.
    Ready,
    /// Off, or blocked from GNOME: the daemon turns it on while needed.
    Off,
    /// Blocked by a switch, a key or the firmware: it can't be turned on
    /// from here.
    Blocked,
    /// BlueZ, the Bluetooth service, isn't running, while the kernel has
    /// an adapter: some distributions, such as Arch, don't start it.
    Stopped,
    /// No adapter with LE advertising.
    Missing,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Ready => "ready",
            State::Off => "off",
            State::Blocked => "blocked",
            State::Stopped => "stopped",
            State::Missing => "missing",
        }
    }
}

pub struct Bluetooth {
    state: Mutex<State>,
    notify: Notify,
}

impl Bluetooth {
    /// Reads the state once, then follows it. Awaited before the daemon
    /// takes its name, like compatibility.
    pub async fn start(notify: Notify) -> Arc<Self> {
        let this = Arc::new(Bluetooth {
            state: Mutex::new(State::Missing),
            notify,
        });
        this.refresh().await;
        tokio::spawn(this.clone().follow());
        this
    }

    pub fn state(&self) -> State {
        *self.state.lock().unwrap()
    }

    async fn follow(self: Arc<Self>) {
        let mut events = match events().await {
            Ok(events) => Some(events),
            Err(e) => {
                tracing::warn!("not following BlueZ: {e}");
                None
            }
        };
        loop {
            let event = async {
                match &mut events {
                    Some(events) => {
                        events.next().await;
                    }
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                () = event => tokio::time::sleep(SETTLE).await,
                () = tokio::time::sleep(REFRESH) => {}
            }
            // Drop what came in meanwhile: one reading covers it all.
            if let Some(events) = &mut events {
                while futures_util::FutureExt::now_or_never(events.next()).is_some() {}
            }
            self.refresh().await;
        }
    }

    async fn refresh(&self) {
        let state = read().await;
        let changed = {
            let mut current = self.state.lock().unwrap();
            std::mem::replace(&mut *current, state) != state
        };
        if changed {
            tracing::info!(state = state.as_str(), "bluetooth");
            (self.notify)();
        }
    }
}

/// The signals after which the state may have changed: an adapter coming
/// or going, or turned on or off, and BlueZ coming or going.
async fn events() -> zbus::Result<futures_util::stream::SelectAll<zbus::MessageStream>> {
    let conn = zbus::Connection::system().await?;
    let rules = [
        MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .sender("org.bluez")?
            .interface("org.freedesktop.DBus.ObjectManager")?
            .build(),
        MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .sender("org.bluez")?
            .interface("org.freedesktop.DBus.Properties")?
            .member("PropertiesChanged")?
            .arg(0, ble::ADAPTER)?
            .build(),
        MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .sender("org.freedesktop.DBus")?
            .interface("org.freedesktop.DBus")?
            .member("NameOwnerChanged")?
            .arg(0, "org.bluez")?
            .build(),
    ];
    let mut all = futures_util::stream::SelectAll::new();
    for rule in rules {
        all.push(zbus::MessageStream::for_match_rule(rule, &conn, None).await?);
    }
    Ok(all)
}

async fn read() -> State {
    let objects = tokio::time::timeout(READ_TIMEOUT, async {
        let conn = zbus::Connection::system().await?;
        ble::managed_objects(&conn).await
    })
    .await;
    match objects {
        Ok(Ok(objects)) => state(&objects, hard_blocked()),
        Err(_) => {
            tracing::warn!("BlueZ did not answer in time");
            State::Missing
        }
        Ok(Err(e)) => {
            tracing::debug!("BlueZ: {e}");
            without_bluez(kernel_has_adapter())
        }
    }
}

/// The state when BlueZ can't be reached: stopped if the kernel has an
/// adapter, which BlueZ would list once started.
fn without_bluez(kernel_has_adapter: bool) -> State {
    if kernel_has_adapter {
        State::Stopped
    } else {
        State::Missing
    }
}

/// Whether the kernel has a Bluetooth adapter, with or without BlueZ.
fn kernel_has_adapter() -> bool {
    std::fs::read_dir("/sys/class/bluetooth").is_ok_and(|entries| {
        entries
            .flatten()
            .any(|entry| entry.file_name().to_string_lossy().starts_with("hci"))
    })
}

fn state(objects: &ManagedObjects, hard_blocked: bool) -> State {
    let Some(adapter) = ble::first_adapter(objects) else {
        return State::Missing;
    };
    let powered = ble::property(objects, &adapter, ble::ADAPTER, "Powered")
        .and_then(|v| bool::try_from(v).ok())
        .unwrap_or(false);
    match (powered, hard_blocked) {
        (true, _) => State::Ready,
        (false, true) => State::Blocked,
        (false, false) => State::Off,
    }
}

/// Whether a switch or a key blocks Bluetooth, which no program can lift.
fn hard_blocked() -> bool {
    let Ok(entries) = std::fs::read_dir("/sys/class/rfkill") else {
        return false;
    };
    entries.flatten().any(|entry| {
        let read =
            |name: &str| std::fs::read_to_string(entry.path().join(name)).unwrap_or_default();
        read("type").trim() == "bluetooth" && read("hard").trim() == "1"
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use zbus::names::OwnedInterfaceName;
    use zbus::zvariant::{OwnedObjectPath, Value};

    fn adapter(powered: bool) -> ManagedObjects {
        let interface = |name: &str| OwnedInterfaceName::try_from(name.to_owned()).unwrap();
        ManagedObjects::from([(
            OwnedObjectPath::try_from("/org/bluez/hci0").unwrap(),
            HashMap::from([
                (
                    interface(ble::ADAPTER),
                    HashMap::from([(
                        "Powered".to_owned(),
                        Value::from(powered).try_to_owned().unwrap(),
                    )]),
                ),
                (interface("org.bluez.LEAdvertisingManager1"), HashMap::new()),
            ]),
        )])
    }

    #[test]
    fn no_adapter_is_missing() {
        assert_eq!(state(&ManagedObjects::new(), false), State::Missing);
    }

    #[test]
    fn without_bluez_an_adapter_means_the_service_is_stopped() {
        assert_eq!(without_bluez(true), State::Stopped);
        assert_eq!(without_bluez(false), State::Missing);
    }

    #[test]
    fn the_state_follows_power_and_the_hard_block() {
        assert_eq!(state(&adapter(true), false), State::Ready);
        assert_eq!(state(&adapter(false), false), State::Off);
        assert_eq!(state(&adapter(false), true), State::Blocked);
    }
}
