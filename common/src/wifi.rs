//! Warning before the radio turns off the Wi-Fi connection that is up, as
//! the Quick Settings toggle, the send window and the command do.

use gio::prelude::*;

use crate::APP_ID;
use crate::client::DaemonProxy;
use crate::i18n::n_;

/// The setting that asks before.
const KEY: &str = "warn-wifi-off";

/// While visible, as the Quick Settings menu says it. In English: translate
/// it where it shows.
pub const WHILE_VISIBLE: &str =
    n_("Your Wi-Fi turns off while TuxDrop is visible, and comes back afterwards.");

/// While looking for devices and sending.
pub const WHILE_SENDING: &str = n_(
    "Your Wi-Fi turns off while TuxDrop looks for devices and sends, and comes back afterwards.",
);

/// Whether taking the radio now turns off the Wi-Fi connection that is up:
/// the card leaves it, and nothing holds the radio yet: it is off already
/// while visible, browsing or sending.
pub async fn turns_off(daemon: &DaemonProxy<'_>) -> zbus::Result<bool> {
    Ok(daemon.turns_wifi_off().await? && !daemon.busy().await?)
}

/// Whether to ask before: the setting, on when it can't be read.
pub fn asks() -> bool {
    settings().is_none_or(|s| s.boolean(KEY))
}

/// "Don't ask again".
pub fn stop_asking() {
    if let Some(settings) = settings()
        && settings.set_boolean(KEY, false).is_ok()
    {
        gio::Settings::sync();
    }
}

fn settings() -> Option<gio::Settings> {
    let source = gio::SettingsSchemaSource::default()?;
    source.lookup(APP_ID, true)?;
    Some(gio::Settings::new(APP_ID))
}
