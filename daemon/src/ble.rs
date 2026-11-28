//! The Bluetooth LE advertisement that wakes Apple receivers, sent through
//! BlueZ's LE advertising API while browsing or sending.
//!
//! An iPhone only opens its port once this advertisement has reached it.
//!
//! Adapted from owly's `crates/owly-cli/src/bluez.rs` (MIT, Copyright (c)
//! t4t5), at the commit `Cargo.toml` pins, until owly offers it in a
//! library.

use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicU32, Ordering};

use owly_airdrop::proto::ble::{APPLE_COMPANY_ID, Advert, INTERVAL_MS};
use owlypost_common::OBJECT_PATH;
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};

const BLUEZ: &str = "org.bluez";
const MANAGER: &str = "org.bluez.LEAdvertisingManager1";
const ADAPTER: &str = "org.bluez.Adapter1";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

/// Why the advertisement could not start.
#[derive(Debug)]
pub enum Error {
    /// No Bluetooth adapter with LE advertising, or BlueZ is not running.
    NoAdapter(String),
    /// The adapter is off and could not be turned on.
    Off(String),
    /// BlueZ refused the advertisement.
    Failed(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NoAdapter(e) => write!(f, "No Bluetooth adapter to advertise with ({e})."),
            Error::Off(e) => write!(f, "Bluetooth is off and could not be turned on ({e})."),
            Error::Failed(e) => write!(f, "Bluetooth advertising failed ({e})."),
        }
    }
}

/// Advertises an anonymous advert, with a random tag, on the first adapter
/// BlueZ offers LE advertising on, until the registration is dropped. An
/// adapter that was off is turned on, and off again afterwards.
pub async fn advertise() -> Result<Registration, Error> {
    let conn = zbus::Connection::system()
        .await
        .map_err(|e| Error::NoAdapter(e.to_string()))?;
    let adapter = find_adapter(&conn).await?;
    let advert = Advert::anonymous(random_tag()?);
    let path = next_path()?;
    conn.object_server()
        .at(
            &path,
            Advertisement {
                data: advert.manufacturer_data(),
            },
        )
        .await
        .map_err(|e| Error::Failed(e.to_string()))?;
    let mut link = Link {
        conn,
        adapter,
        path,
        powered_on: false,
    };
    if let Err(e) = link.power_on().await {
        link.unregister().await;
        return Err(e);
    }
    if let Err(e) = link.register().await {
        link.unregister().await;
        return Err(Error::Failed(e.to_string()));
    }
    tracing::debug!("advertising over Bluetooth on {}", link.adapter.as_str());
    Ok(Registration(Some(link)))
}

/// BLE-5 asks for a random tag in every advert.
fn random_tag() -> Result<[u8; 3], Error> {
    let mut tag = [0; 3];
    getrandom::fill(&mut tag).map_err(|e| Error::Failed(e.to_string()))?;
    Ok(tag)
}

fn next_path() -> Result<OwnedObjectPath, Error> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    ObjectPath::try_from(format!("{OBJECT_PATH}/advert{n}"))
        .map(Into::into)
        .map_err(|e| Error::Failed(e.to_string()))
}

async fn find_adapter(conn: &zbus::Connection) -> Result<OwnedObjectPath, Error> {
    let objects = zbus::fdo::ObjectManagerProxy::builder(conn)
        .destination(BLUEZ)
        .and_then(|b| b.path("/"))
        .map_err(|e| Error::NoAdapter(e.to_string()))?
        .build()
        .await
        .map_err(|e| Error::NoAdapter(e.to_string()))?
        .get_managed_objects()
        .await
        .map_err(|e| Error::NoAdapter(e.to_string()))?;
    let mut adapters: Vec<_> = objects
        .into_iter()
        .filter(|(_, interfaces)| interfaces.keys().any(|i| i.as_str() == MANAGER))
        .map(|(path, _)| path)
        .collect();
    adapters.sort_by(|a, b| a.as_str().cmp(b.as_str()));
    adapters
        .into_iter()
        .next()
        .ok_or_else(|| Error::NoAdapter("BlueZ lists none".into()))
}

/// The `org.bluez.LEAdvertisement1` object BlueZ reads the advert from.
struct Advertisement {
    data: Vec<u8>,
}

#[zbus::interface(name = "org.bluez.LEAdvertisement1")]
impl Advertisement {
    /// BlueZ dropped the advert, for example because the adapter went away.
    fn release(&self) {
        tracing::debug!("BlueZ released the Bluetooth advertisement");
    }

    /// BLE-5: connectable, as Apple's own adverts are, though nothing
    /// connects to it.
    #[zbus(property, name = "Type")]
    fn kind(&self) -> &str {
        "peripheral"
    }

    /// BLE-5: the interval current Apple devices answer to.
    #[zbus(property)]
    fn min_interval(&self) -> u32 {
        INTERVAL_MS
    }

    #[zbus(property)]
    fn max_interval(&self) -> u32 {
        INTERVAL_MS
    }

    /// BLE-1: Apple's company ID, holding the AirDrop TLV.
    #[zbus(property)]
    fn manufacturer_data(&self) -> HashMap<u16, Value<'_>> {
        HashMap::from([(APPLE_COMPANY_ID, Value::from(self.data.clone()))])
    }
}

/// A registered advert's object, and where it is registered.
struct Link {
    conn: zbus::Connection,
    adapter: OwnedObjectPath,
    path: OwnedObjectPath,
    /// The adapter was off and this turned it on, so it is turned off again
    /// with the advert.
    powered_on: bool,
}

impl Link {
    /// BlueZ only advertises on a powered adapter.
    async fn power_on(&mut self) -> Result<(), Error> {
        let reply = self
            .conn
            .call_method(
                Some(BLUEZ),
                self.adapter.as_str(),
                Some(PROPERTIES),
                "Get",
                &(ADAPTER, "Powered"),
            )
            .await
            .map_err(|e| Error::NoAdapter(e.to_string()))?;
        let powered: OwnedValue = reply
            .body()
            .deserialize()
            .map_err(|e| Error::NoAdapter(e.to_string()))?;
        if bool::try_from(powered).unwrap_or(false) {
            return Ok(());
        }
        self.set_powered(true)
            .await
            .map_err(|e| Error::Off(e.to_string()))?;
        self.powered_on = true;
        tracing::info!("turned Bluetooth on for the advertisement");
        Ok(())
    }

    async fn set_powered(&self, on: bool) -> zbus::Result<()> {
        self.conn
            .call_method(
                Some(BLUEZ),
                self.adapter.as_str(),
                Some(PROPERTIES),
                "Set",
                &(ADAPTER, "Powered", Value::from(on)),
            )
            .await
            .map(|_| ())
    }

    async fn register(&self) -> zbus::Result<()> {
        let options = HashMap::<&str, Value>::new();
        self.conn
            .call_method(
                Some(BLUEZ),
                self.adapter.as_str(),
                Some(MANAGER),
                "RegisterAdvertisement",
                &(&self.path, options),
            )
            .await
            .map(|_| ())
    }

    async fn unregister(self) {
        let _ = self
            .conn
            .call_method(
                Some(BLUEZ),
                self.adapter.as_str(),
                Some(MANAGER),
                "UnregisterAdvertisement",
                &(&self.path,),
            )
            .await;
        let _ = self
            .conn
            .object_server()
            .remove::<Advertisement, _>(&self.path)
            .await;
        if self.powered_on {
            if let Err(e) = self.set_powered(false).await {
                tracing::warn!("cannot turn Bluetooth back off: {e}");
            } else {
                tracing::info!("turned Bluetooth back off");
            }
        }
        tracing::debug!("stopped advertising over Bluetooth");
    }
}

/// Withdraws the advert when dropped.
pub struct Registration(Option<Link>);

impl Registration {
    /// Withdraws the advert and waits until it is done, for example before
    /// the daemon exits.
    pub async fn withdraw(mut self) {
        if let Some(link) = self.0.take() {
            link.unregister().await;
        }
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        if let (Some(link), Ok(runtime)) = (self.0.take(), tokio::runtime::Handle::try_current()) {
            runtime.spawn(link.unregister());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_unique_and_under_the_daemon() {
        let a = next_path().unwrap();
        let b = next_path().unwrap();
        assert_ne!(a, b);
        assert!(a.as_str().starts_with(&format!("{OBJECT_PATH}/advert")));
    }

    /// Needs a Bluetooth adapter: `cargo test -- --ignored ble`. While it
    /// runs, `sudo btmon` shows the advert with Apple's company ID.
    #[tokio::test]
    #[ignore = "needs a Bluetooth adapter"]
    async fn advertises_on_the_adapter() {
        let registration = advertise().await.unwrap();
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        registration.withdraw().await;
    }
}
