//! Compatibility: whether visibility can work now, from owlyd's `Probe()`.
//!
//! Kept up to date when NetworkManager sees a card come or go, its global
//! state change or a card connect or disconnect, when owlyd comes or goes,
//! and every minute. While the daemon
//! holds the radio, the last report stands: the probe would then see the
//! radio's own changes to Wi-Fi.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::StreamExt;
use owlyd::api;
use serde::Deserialize;
use zbus::MatchRule;

use crate::radio::Radio;
use crate::visibility::Notify;
use crate::wifi;
use tuxdrop_common::i18n::gettext;

/// How often the report is refreshed without any event.
const REFRESH: Duration = Duration::from_secs(60);

/// How long events are gathered before probing: a card being plugged in
/// sends several.
const SETTLE: Duration = Duration::from_secs(1);

/// When to probe again after the radio is given back: the card may still
/// be coming back, and one that NetworkManager doesn't manage sends no
/// signal when it is.
const AFTER_RELEASE: Duration = Duration::from_secs(5);

/// How long owlyd has to answer `Probe`. The daemon waits for the first
/// answer before taking its name on the bus.
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);

/// Where visibility stands before it is tried, as the `Compatibility`
/// property says it. The extension words each one for the person at the
/// computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Ready,
    /// owlyd can't be reached: owly is probably not installed.
    Unavailable,
    /// No Wi-Fi card at all.
    NoCard,
    /// The card owly is set to use, a USB adapter, is unplugged.
    CardUnplugged,
    /// owly doesn't support this card, or not by default.
    CardUnsupported,
    /// The card shares the Wi-Fi network's channel, and Wi-Fi isn't
    /// connected.
    WifiDisconnected,
    /// The card shares the Wi-Fi network's channel, which isn't one of
    /// AirDrop's.
    WrongNetwork,
    /// Nothing to receive with: AirDrop is turned off in the settings, and
    /// Quick Share is too, or isn't installed.
    TurnedOff,
    /// Something to set up as root: the country, a missing tool, owly's
    /// settings.
    NeedsSetup,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Ready => "ready",
            State::Unavailable => "unavailable",
            State::NoCard => "no-card",
            State::CardUnplugged => "card-unplugged",
            State::CardUnsupported => "card-unsupported",
            State::WifiDisconnected => "wifi-disconnected",
            State::WrongNetwork => "wrong-network",
            State::NeedsSetup => "needs-setup",
            State::TurnedOff => "turned-off",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub state: State,
    /// One sentence for the person at the computer. Empty when ready.
    pub reason: String,
    /// Becoming visible turns off the Wi-Fi connection that is up now.
    pub turns_wifi_off: bool,
    /// The card owly uses, as far as owlyd says.
    pub card: Card,
}

/// The Wi-Fi card owly uses, for the settings window. Each field is empty
/// when owlyd doesn't say.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Card {
    /// The network interface, for example `wlp4s0f4u1`.
    pub interface: String,
    /// The kernel driver, for example `mt76x2u`.
    pub driver: String,
    /// The USB or PCI id, for example `0e8d:7612`.
    pub device: String,
    /// owly's word for it: `tested`, `untested`...
    pub status: String,
    /// `shared`, `exclusive`, `active-monitor` or `concurrent`.
    pub mode: String,
    /// The channel owly uses, 0 when unknown.
    pub channel: u32,
    /// The AirDrop channels the card can transmit on.
    pub channels: Vec<u32>,
}

impl Report {
    fn unknown() -> Self {
        Report {
            state: State::Unavailable,
            reason: String::new(),
            turns_wifi_off: false,
            card: Card::default(),
        }
    }
}

/// The part of `Probe()`'s JSON the daemon reads.
#[derive(Debug, Deserialize)]
struct Probe {
    station: Option<String>,
    driver: Option<String>,
    device: Option<String>,
    status: Option<String>,
    channel: Option<u32>,
    card: Option<ProbeCard>,
    /// False when no card owly could drive was found.
    #[serde(default)]
    hardware: bool,
    /// `shared`, `exclusive`, `active-monitor` or `concurrent`.
    mode: Option<String>,
    #[serde(default)]
    missing: Vec<Missing>,
}

#[derive(Debug, Deserialize)]
struct ProbeCard {
    #[serde(default)]
    channels: Vec<ProbeChannel>,
}

#[derive(Debug, Deserialize)]
struct ProbeChannel {
    channel: u32,
    #[serde(default)]
    transmit: bool,
}

#[derive(Debug, Deserialize)]
struct Missing {
    /// `hardware`, `backend` or `radio`.
    id: String,
    say: String,
}

pub struct Compatibility {
    report: Mutex<Report>,
    notify: Notify,
    radio: Arc<Radio>,
}

impl Compatibility {
    /// Starts following compatibility. The first report comes at once.
    /// Checks once, then follows changes. Awaited before the daemon takes
    /// its name, so that a client that starts it never reads a state that
    /// wasn't checked yet.
    pub async fn start(notify: Notify, radio: Arc<Radio>) -> Arc<Self> {
        let this = Arc::new(Compatibility {
            report: Mutex::new(Report::unknown()),
            notify,
            radio,
        });
        this.refresh().await;
        tokio::spawn(this.clone().follow());
        this
    }

    pub fn report(&self) -> Report {
        self.report.lock().unwrap().clone()
    }

    async fn follow(self: Arc<Self>) {
        let mut busy = self.radio.busy();
        let mut events = match events().await {
            Ok(events) => Some(events),
            Err(e) => {
                tracing::warn!("not following NetworkManager and owlyd: {e}");
                None
            }
        };
        let mut recheck = None;
        loop {
            let event = async {
                match &mut events {
                    Some(events) => {
                        events.next().await;
                    }
                    None => std::future::pending().await,
                }
            };
            let again = async {
                match recheck {
                    Some(at) => tokio::time::sleep_until(at).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                () = event => tokio::time::sleep(SETTLE).await,
                changed = busy.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    recheck = (!*busy.borrow_and_update())
                        .then(|| tokio::time::Instant::now() + AFTER_RELEASE);
                }
                () = again => recheck = None,
                () = tokio::time::sleep(REFRESH) => {}
            }
            // Drop what came in meanwhile: one probe covers it all.
            if let Some(events) = &mut events {
                while futures_util::FutureExt::now_or_never(events.next()).is_some() {}
            }
            self.refresh().await;
        }
    }

    async fn refresh(&self) {
        if *self.radio.busy().borrow() {
            return;
        }
        let report = probe().await;
        // Taken meanwhile: the probe may have caught the card while owlyd
        // was setting it up.
        if *self.radio.busy().borrow() {
            return;
        }
        let changed = {
            let mut current = self.report.lock().unwrap();
            let changed = *current != report;
            *current = report.clone();
            changed
        };
        if changed {
            tracing::info!(
                state = report.state.as_str(),
                turns_wifi_off = report.turns_wifi_off,
                "compatibility: {}",
                if report.reason.is_empty() {
                    "ready"
                } else {
                    &report.reason
                }
            );
            (self.notify)();
        }
    }
}

/// The signals after which the report may have changed.
async fn events() -> zbus::Result<futures_util::stream::SelectAll<zbus::MessageStream>> {
    let conn = zbus::Connection::system().await?;
    let rules = [
        MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface("org.freedesktop.NetworkManager")?
            .member("DeviceAdded")?
            .build(),
        MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface("org.freedesktop.NetworkManager")?
            .member("DeviceRemoved")?
            .build(),
        MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface("org.freedesktop.NetworkManager")?
            .member("StateChanged")?
            .build(),
        // A card connecting or disconnecting while another one stays
        // connected leaves the global state as it was. Every card is
        // followed, not only owly's: its object path changes each time it
        // is plugged in, and one probe after the events settle covers them.
        MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface("org.freedesktop.NetworkManager.Device")?
            .member("StateChanged")?
            .build(),
        // Wi-Fi turned off or on in GNOME (WirelessEnabled): the global
        // state stays the same while another connection is up, and a card
        // NetworkManager doesn't manage, as owly's often is, sends nothing.
        MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .path("/org/freedesktop/NetworkManager")?
            .interface("org.freedesktop.DBus.Properties")?
            .member("PropertiesChanged")?
            .arg(0, "org.freedesktop.NetworkManager")?
            .build(),
        MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .sender("org.freedesktop.DBus")?
            .interface("org.freedesktop.DBus")?
            .member("NameOwnerChanged")?
            .arg(0, "io.github.t4t5.Owly")?
            .build(),
    ];
    let mut all = futures_util::stream::SelectAll::new();
    for rule in rules {
        all.push(zbus::MessageStream::for_match_rule(rule, &conn, None).await?);
    }
    Ok(all)
}

async fn probe() -> Report {
    let json = tokio::time::timeout(PROBE_TIMEOUT, async {
        let conn = api::connect(None).await?;
        api::radio(&conn).await?.probe().await
    })
    .await;
    let json = match json {
        Ok(json) => json,
        Err(_) => {
            return Report {
                state: State::Unavailable,
                reason: gettext("owlyd did not answer in time."),
                turns_wifi_off: false,
                card: Card::default(),
            };
        }
    };
    let json = match json {
        Ok(json) => json,
        Err(e) => {
            let reason = if api::unreachable(&e) {
                gettext("owly is not installed, or its owlyd service is not running.")
            } else {
                gettext("owlyd did not answer: {error}").replace("{error}", &e.to_string())
            };
            return Report {
                state: State::Unavailable,
                reason,
                turns_wifi_off: false,
                card: Card::default(),
            };
        }
    };
    let probe: Probe = match serde_json::from_str(&json) {
        Ok(probe) => probe,
        Err(e) => {
            return Report {
                state: State::Unavailable,
                reason: gettext("owlyd's report can't be read: {error}")
                    .replace("{error}", &e.to_string()),
                turns_wifi_off: false,
                card: Card::default(),
            };
        }
    };
    let host = Host {
        active: wifi::active().await,
        unplugged: configured_station()
            .filter(|s| !std::path::Path::new("/sys/class/net").join(s).exists()),
    };
    report(&probe, &host)
}

/// owly's settings: where to look for the card it is set to use.
const RADIO_SETTINGS: &str = "/etc/owly/radio.toml";

/// The card `/etc/owly/radio.toml` sets owly to use, if any: its
/// `station = "name"` line.
fn configured_station() -> Option<String> {
    let text = std::fs::read_to_string(RADIO_SETTINGS).ok()?;
    station_setting(&text)
}

fn station_setting(text: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let line = line.split('#').next()?.trim();
        let (key, value) = line.split_once('=')?;
        (key.trim() == "station").then(|| value.trim().trim_matches('"').to_owned())
    })
}

/// What the probe doesn't say about this computer.
struct Host {
    /// The Wi-Fi connections that are up.
    active: Vec<wifi::Connection>,
    /// The card owly is set to use, when it is missing.
    unplugged: Option<String>,
}

fn report(probe: &Probe, host: &Host) -> Report {
    let shared = probe.mode.as_deref() == Some("shared");
    let connected = |station: &Option<String>| {
        station
            .as_ref()
            .is_some_and(|s| host.active.iter().any(|c| &c.device == s))
    };
    // owly lists the most fundamental problem first.
    let state = match probe.missing.first().map(|m| m.id.as_str()) {
        None => State::Ready,
        Some("hardware") if !probe.hardware && host.unplugged.is_some() => State::CardUnplugged,
        Some("hardware") if !probe.hardware => State::NoCard,
        Some("hardware") => State::CardUnsupported,
        Some("radio") if shared && !connected(&probe.station) => State::WifiDisconnected,
        Some("radio") if shared => State::WrongNetwork,
        Some(_) => State::NeedsSetup,
    };
    let reason = probe
        .missing
        .first()
        .map(|m| m.say.clone())
        .unwrap_or_default();
    // Shared and concurrent modes keep Wi-Fi connected.
    let exclusive = matches!(probe.mode.as_deref(), Some("exclusive" | "active-monitor"));
    let turns_wifi_off = exclusive && connected(&probe.station);
    let text = |s: &Option<String>| s.clone().unwrap_or_default();
    let card = Card {
        interface: text(&probe.station),
        driver: text(&probe.driver),
        device: text(&probe.device),
        status: text(&probe.status),
        mode: text(&probe.mode),
        channel: probe.channel.unwrap_or(0),
        channels: probe
            .card
            .iter()
            .flat_map(|c| &c.channels)
            .filter(|c| c.transmit)
            .map(|c| c.channel)
            .collect(),
    };
    Report {
        state,
        reason,
        turns_wifi_off,
        card,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(json: &str) -> Probe {
        serde_json::from_str(json).unwrap()
    }

    fn host(connected: &str) -> Host {
        Host {
            active: vec![wifi::Connection {
                uuid: "u".into(),
                device: connected.into(),
            }],
            unplugged: None,
        }
    }

    fn state(json: &str, host: &Host) -> State {
        report(&parse(json), host).state
    }

    /// The report owlyd gave for the MT7612U on 2026-11-27, cut down.
    const READY: &str = r#"{"station":"wlp4s0f4u1","driver":"mt76x2u","device":"0e8d:7612","status":"tested","mode":"active-monitor","channel":149,"card":{"phy":"phy18","channels":[{"channel":6,"freq":2437,"transmit":true},{"channel":44,"freq":5220,"transmit":false},{"channel":149,"freq":5745,"transmit":true}]},"hardware":true,"missing":[],"issues":[]}"#;

    #[test]
    fn the_card_is_described_from_the_probe() {
        let card = report(&parse(READY), &host("wlp2s0")).card;
        assert_eq!(card.interface, "wlp4s0f4u1");
        assert_eq!(card.driver, "mt76x2u");
        assert_eq!(card.device, "0e8d:7612");
        assert_eq!(card.status, "tested");
        assert_eq!(card.mode, "active-monitor");
        assert_eq!(card.channel, 149);
        assert_eq!(card.channels, [6, 149]);
        let none = report(&parse(r#"{"hardware":false}"#), &host("wlp2s0")).card;
        assert_eq!(none, Card::default());
    }

    #[test]
    fn a_ready_card_beside_the_wifi_in_use_keeps_it() {
        let r = report(&parse(READY), &host("wlp2s0"));
        assert_eq!(r.state, State::Ready);
        assert_eq!(r.reason, "");
        assert!(!r.turns_wifi_off);
    }

    #[test]
    fn exclusive_mode_on_the_wifi_in_use_turns_it_off() {
        assert!(report(&parse(READY), &host("wlp4s0f4u1")).turns_wifi_off);
    }

    #[test]
    fn shared_mode_never_turns_wifi_off() {
        let json = READY.replace("active-monitor", "shared");
        assert!(!report(&parse(&json), &host("wlp4s0f4u1")).turns_wifi_off);
    }

    #[test]
    fn concurrent_mode_never_turns_wifi_off() {
        let json = READY.replace("active-monitor", "concurrent");
        assert!(!report(&parse(&json), &host("wlp4s0f4u1")).turns_wifi_off);
    }

    #[test]
    fn a_missing_card_is_unplugged_when_owly_is_set_to_use_it() {
        let json = r#"{"hardware":false,"missing":[{"id":"hardware","say":"The Wi-Fi interface Owly is set to use, wlp4s0f4u1, doesn't exist."}]}"#;
        let mut h = host("wlp2s0");
        assert_eq!(state(json, &h), State::NoCard);
        h.unplugged = Some("wlp4s0f4u1".into());
        let r = report(&parse(json), &h);
        assert_eq!(r.state, State::CardUnplugged);
        assert!(r.reason.contains("wlp4s0f4u1"));
    }

    #[test]
    fn an_untested_card_is_unsupported() {
        let json = r#"{"station":"wlp2s0","driver":"x","hardware":true,"status":"untested","missing":[{"id":"hardware","say":"Owly hasn't been tested on this computer's Wi-Fi."}]}"#;
        assert_eq!(state(json, &host("wlp2s0")), State::CardUnsupported);
    }

    #[test]
    fn shared_mode_needs_wifi_on_an_airdrop_channel() {
        let json = r#"{"station":"wlp2s0","mode":"shared","hardware":true,"missing":[{"id":"radio","say":"x"}]}"#;
        assert_eq!(state(json, &host("wlp2s0")), State::WrongNetwork);
        assert_eq!(state(json, &host("other")), State::WifiDisconnected);
    }

    #[test]
    fn the_rest_needs_setting_up() {
        let channel = r#"{"station":"wlp4s0f4u1","mode":"exclusive","hardware":true,"missing":[{"id":"radio","say":"No channel."}]}"#;
        assert_eq!(state(channel, &host("wlp2s0")), State::NeedsSetup);
        let backend = r#"{"station":"wlp2s0","mode":"exclusive","hardware":true,"missing":[{"id":"backend","say":"Install hostapd."}]}"#;
        assert_eq!(state(backend, &host("wlp2s0")), State::NeedsSetup);
    }

    #[test]
    fn the_station_setting_is_read_from_owlys_settings() {
        assert_eq!(
            station_setting("# comment\nstation = \"wlp4s0f4u1\" # the key\n").as_deref(),
            Some("wlp4s0f4u1")
        );
        assert_eq!(station_setting("country = \"CA\"\n"), None);
    }
}
