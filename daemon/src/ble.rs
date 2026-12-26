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
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};

use owly_airdrop::proto::ble::{APPLE_COMPANY_ID, Advert, INTERVAL_MS};
use tuxdrop_common::OBJECT_PATH;
use tuxdrop_common::i18n::gettext;
use zbus::fdo::ManagedObjects;
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};

const BLUEZ: &str = "org.bluez";
const MANAGER: &str = "org.bluez.LEAdvertisingManager1";
pub const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";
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
        let (message, error) = match self {
            Error::NoAdapter(e) => (
                gettext("No Bluetooth adapter to advertise with ({error})."),
                e,
            ),
            Error::Off(e) => (
                gettext("Bluetooth is off and could not be turned on ({error})."),
                e,
            ),
            Error::Failed(e) => (gettext("Bluetooth advertising failed ({error})."), e),
        };
        f.write_str(&message.replace("{error}", error))
    }
}

/// Advertises an anonymous advert, with a random tag, on the first adapter
/// BlueZ offers LE advertising on, until the registration is dropped. An
/// adapter that was off is turned on, and off again once the daemon's last
/// advert is withdrawn, unless a device connected to it meanwhile.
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
        powered: false,
    };
    if let Err(e) = power_on(&link.conn, &link.adapter).await {
        link.unregister().await;
        return Err(e);
    }
    link.powered = true;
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
    let objects = managed_objects(conn)
        .await
        .map_err(|e| Error::NoAdapter(e.to_string()))?;
    first_adapter(&objects).ok_or_else(|| Error::NoAdapter("BlueZ lists none".into()))
}

/// Everything BlueZ knows: adapters, and the devices each one paired with
/// or sees.
pub async fn managed_objects(conn: &zbus::Connection) -> zbus::Result<ManagedObjects> {
    Ok(zbus::fdo::ObjectManagerProxy::builder(conn)
        .destination(BLUEZ)?
        .path("/")?
        .build()
        .await?
        .get_managed_objects()
        .await?)
}

/// The adapter the advert goes on: the first one with LE advertising.
pub fn first_adapter(objects: &ManagedObjects) -> Option<OwnedObjectPath> {
    objects
        .iter()
        .filter(|(_, interfaces)| interfaces.keys().any(|i| i.as_str() == MANAGER))
        .map(|(path, _)| path.clone())
        .min_by(|a, b| a.as_str().cmp(b.as_str()))
}

/// A property of an object BlueZ lists, if it has it.
pub fn property<'a>(
    objects: &'a ManagedObjects,
    path: &OwnedObjectPath,
    interface: &str,
    name: &str,
) -> Option<&'a OwnedValue> {
    objects
        .get(path)?
        .iter()
        .find(|(i, _)| i.as_str() == interface)?
        .1
        .get(name)
}

/// The devices BlueZ lists on `adapter`, with their properties.
pub fn devices<'a>(
    objects: &'a ManagedObjects,
    adapter: &'a OwnedObjectPath,
) -> impl Iterator<Item = &'a HashMap<String, OwnedValue>> {
    objects.values().filter_map(move |interfaces| {
        let (_, device) = interfaces.iter().find(|(i, _)| i.as_str() == DEVICE)?;
        let on = device
            .get("Adapter")
            .and_then(|v| ObjectPath::try_from(v.clone()).ok())
            .is_some_and(|p| p.as_str() == adapter.as_str());
        on.then_some(device)
    })
}

/// A boolean property, false when missing.
pub fn flag(properties: &HashMap<String, OwnedValue>, name: &str) -> bool {
    properties
        .get(name)
        .and_then(|v| bool::try_from(v).ok())
        .unwrap_or(false)
}

/// Whether a device is connected to `adapter`, such as headphones that
/// connected again once Bluetooth was on.
async fn something_connected(conn: &zbus::Connection, adapter: &OwnedObjectPath) -> bool {
    match managed_objects(conn).await {
        Ok(objects) => devices(&objects, adapter).any(|d| flag(d, "Connected")),
        Err(_) => false,
    }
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

/// Who needs Bluetooth on, across the daemon's adverts: a browse and a
/// transfer may advertise at once, and only the last one to end may turn
/// the adapter off again.
#[derive(Default)]
struct Power {
    users: usize,
    /// The adapter the daemon turned on, to turn off with the last advert.
    turned_on: Option<OwnedObjectPath>,
    /// The daemon also lifted GNOME's Bluetooth block, to put back.
    unblocked: bool,
}

fn power() -> &'static tokio::sync::Mutex<Power> {
    static POWER: OnceLock<tokio::sync::Mutex<Power>> = OnceLock::new();
    POWER.get_or_init(Default::default)
}

/// Keeps Bluetooth on without an advert, as an advert does, until dropped.
pub struct Powered(zbus::Connection);

impl Powered {
    pub async fn new() -> Result<Self, Error> {
        let conn = zbus::Connection::system()
            .await
            .map_err(|e| Error::NoAdapter(e.to_string()))?;
        let adapter = find_adapter(&conn).await?;
        power_on(&conn, &adapter).await?;
        Ok(Self(conn))
    }
}

impl Drop for Powered {
    fn drop(&mut self) {
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            let conn = self.0.clone();
            runtime.spawn(async move { power_off(&conn).await });
        }
    }
}

/// Counts one more advert, turning the adapter on if it is off: BlueZ only
/// advertises on a powered adapter.
async fn power_on(conn: &zbus::Connection, adapter: &OwnedObjectPath) -> Result<(), Error> {
    let mut power = power().lock().await;
    if power.users == 0 {
        let reply = conn
            .call_method(
                Some(BLUEZ),
                adapter.as_str(),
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
        if !bool::try_from(powered).unwrap_or(false) {
            // Turning Bluetooth off in GNOME also blocks it with rfkill,
            // and BlueZ can't power a blocked adapter.
            let unblocked = set_gnome_block(false).await;
            if let Err(e) = power_up(conn, adapter).await {
                if unblocked {
                    set_gnome_block(true).await;
                }
                return Err(Error::Off(e.to_string()));
            }
            power.turned_on = Some(adapter.clone());
            power.unblocked = unblocked;
            tracing::info!("turned Bluetooth on for the advertisement");
        }
    }
    power.users += 1;
    Ok(())
}

/// Counts one advert less, turning the adapter off again with the last one
/// if the daemon turned it on.
async fn power_off(conn: &zbus::Connection) {
    let mut power = power().lock().await;
    power.users = power.users.saturating_sub(1);
    if power.users > 0 {
        return;
    }
    let Some(adapter) = power.turned_on.take() else {
        return;
    };
    // Turning it off would cut the sound of headphones that connected
    // meanwhile: Bluetooth stays on, as if the user had turned it on.
    if something_connected(conn, &adapter).await {
        power.unblocked = false;
        tracing::info!("a device connected meanwhile: leaving Bluetooth on");
        return;
    }
    if let Err(e) = set_powered(conn, &adapter, false).await {
        tracing::warn!("cannot turn Bluetooth back off: {e}");
    } else {
        tracing::info!("turned Bluetooth back off");
    }
    if std::mem::take(&mut power.unblocked) {
        set_gnome_block(true).await;
    }
}

/// Powers the adapter, trying again for a while: once unblocked, it takes
/// a moment before BlueZ can power it.
async fn power_up(conn: &zbus::Connection, adapter: &OwnedObjectPath) -> zbus::Result<()> {
    let mut tries = 10;
    loop {
        match set_powered(conn, adapter, true).await {
            Ok(()) => return Ok(()),
            Err(_) if tries > 1 => {
                tries -= 1;
                tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            }
            Err(e) => return Err(e),
        }
    }
}

const RFKILL: &str = "org.gnome.SettingsDaemon.Rfkill";
const RFKILL_PATH: &str = "/org/gnome/SettingsDaemon/Rfkill";

/// Blocks or unblocks Bluetooth the way GNOME's Bluetooth toggle does,
/// through gsd-rfkill's `BluetoothAirplaneMode`. True if it changed it.
/// Without GNOME, nothing happens.
async fn set_gnome_block(block: bool) -> bool {
    let result = async {
        let conn = zbus::Connection::session().await?;
        let proxy = zbus::Proxy::new(&conn, RFKILL, RFKILL_PATH, RFKILL).await?;
        let blocked: bool = proxy.get_property("BluetoothAirplaneMode").await?;
        if blocked == block {
            return Ok(false);
        }
        proxy
            .set_property("BluetoothAirplaneMode", block)
            .await
            .map_err(zbus::Error::from)?;
        Ok::<_, zbus::Error>(true)
    }
    .await;
    match result {
        Ok(changed) => {
            if changed {
                let what = if block { "blocked" } else { "unblocked" };
                tracing::info!("{what} Bluetooth through GNOME");
            }
            changed
        }
        Err(e) => {
            tracing::debug!("GNOME's Bluetooth block: {e}");
            false
        }
    }
}

async fn set_powered(
    conn: &zbus::Connection,
    adapter: &OwnedObjectPath,
    on: bool,
) -> zbus::Result<()> {
    conn.call_method(
        Some(BLUEZ),
        adapter.as_str(),
        Some(PROPERTIES),
        "Set",
        &(ADAPTER, "Powered", Value::from(on)),
    )
    .await
    .map(|_| ())
}

/// A registered advert's object, and where it is registered.
struct Link {
    conn: zbus::Connection,
    adapter: OwnedObjectPath,
    path: OwnedObjectPath,
    /// Counted in `Power`.
    powered: bool,
}

impl Link {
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
        if self.powered {
            power_off(&self.conn).await;
        }
        tracing::debug!("stopped advertising over Bluetooth");
    }
}

/// Withdraws the advert when dropped.
pub struct Registration(Option<Link>);

impl Registration {
    /// Withdraws the advert and waits until it is done, for example before
    /// the daemon exits. Cancelling the wait does not cancel withdrawing.
    pub async fn withdraw(mut self) {
        if let Some(link) = self.0.take() {
            let _ = tokio::spawn(link.unregister()).await;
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
