//! Compatibility: whether visibility can work now, from owlyd's `Probe()`.
//!
//! Kept up to date when NetworkManager sees a card come or go or its state
//! change, when owlyd comes or goes, and every minute. While the daemon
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

/// How often the report is refreshed without any event.
const REFRESH: Duration = Duration::from_secs(60);

/// How long events are gathered before probing: a card being plugged in
/// sends several.
const SETTLE: Duration = Duration::from_secs(1);

/// Where visibility stands before it is tried, as the `Compatibility`
/// property says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Ready,
    /// No Wi-Fi card owly can drive.
    NoCard,
    /// The card is there, but something a person can change stands in the
    /// way: Wi-Fi on a channel AirDrop can't use, a missing tool.
    NotReady,
    /// owlyd can't be reached: owly is probably not installed.
    Unavailable,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Ready => "ready",
            State::NoCard => "no-card",
            State::NotReady => "not-ready",
            State::Unavailable => "unavailable",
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
}

impl Report {
    fn unknown() -> Self {
        Report {
            state: State::Unavailable,
            reason: String::new(),
            turns_wifi_off: false,
        }
    }
}

/// The part of `Probe()`'s JSON the daemon reads.
#[derive(Debug, Deserialize)]
struct Probe {
    station: Option<String>,
    /// `shared`, `exclusive` or `active-monitor`.
    mode: Option<String>,
    #[serde(default)]
    missing: Vec<Missing>,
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
    pub fn start(notify: Notify, radio: Arc<Radio>) -> Arc<Self> {
        let this = Arc::new(Compatibility {
            report: Mutex::new(Report::unknown()),
            notify,
            radio,
        });
        tokio::spawn(this.clone().follow());
        this
    }

    pub fn report(&self) -> Report {
        self.report.lock().unwrap().clone()
    }

    async fn follow(self: Arc<Self>) {
        self.refresh().await;
        let mut busy = self.radio.busy();
        let mut events = match events().await {
            Ok(events) => Some(events),
            Err(e) => {
                tracing::warn!("not following NetworkManager and owlyd: {e}");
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
                changed = busy.changed() => {
                    if changed.is_err() {
                        return;
                    }
                }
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
    let json = async {
        let conn = api::connect(None).await?;
        api::radio(&conn).await?.probe().await
    }
    .await;
    let json = match json {
        Ok(json) => json,
        Err(e) => {
            let reason = if api::unreachable(&e) {
                "owly is not installed, or its owlyd service is not running.".into()
            } else {
                format!("owlyd did not answer: {e}")
            };
            return Report {
                state: State::Unavailable,
                reason,
                turns_wifi_off: false,
            };
        }
    };
    let probe: Probe = match serde_json::from_str(&json) {
        Ok(probe) => probe,
        Err(e) => {
            return Report {
                state: State::Unavailable,
                reason: format!("owlyd's report can't be read: {e}"),
                turns_wifi_off: false,
            };
        }
    };
    let active = wifi::active().await;
    report(&probe, &active)
}

fn report(probe: &Probe, active: &[wifi::Connection]) -> Report {
    // owly lists the most fundamental problem first.
    let state = match probe.missing.first() {
        None => State::Ready,
        Some(m) if m.id == "hardware" => State::NoCard,
        Some(_) => State::NotReady,
    };
    let reason = probe
        .missing
        .first()
        .map(|m| m.say.clone())
        .unwrap_or_default();
    let exclusive = matches!(probe.mode.as_deref(), Some("exclusive" | "active-monitor"));
    let turns_wifi_off = exclusive
        && probe
            .station
            .as_ref()
            .is_some_and(|s| active.iter().any(|c| &c.device == s));
    Report {
        state,
        reason,
        turns_wifi_off,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(json: &str) -> Probe {
        serde_json::from_str(json).unwrap()
    }

    fn connected(device: &str) -> Vec<wifi::Connection> {
        vec![wifi::Connection {
            uuid: "u".into(),
            device: device.into(),
        }]
    }

    /// The report owlyd gave for the MT7612U on 2026-11-27, cut down.
    const READY: &str = r#"{"station":"wlp4s0f4u1","driver":"mt76x2u","status":"tested","mode":"active-monitor","channel":149,"hardware":true,"missing":[],"issues":[]}"#;

    #[test]
    fn a_ready_card_beside_the_wifi_in_use_keeps_it() {
        let r = report(&parse(READY), &connected("wlp2s0"));
        assert_eq!(r.state, State::Ready);
        assert_eq!(r.reason, "");
        assert!(!r.turns_wifi_off);
    }

    #[test]
    fn exclusive_mode_on_the_wifi_in_use_turns_it_off() {
        let r = report(&parse(READY), &connected("wlp4s0f4u1"));
        assert!(r.turns_wifi_off);
    }

    #[test]
    fn shared_mode_never_turns_wifi_off() {
        let json = READY.replace("active-monitor", "shared");
        assert!(!report(&parse(&json), &connected("wlp4s0f4u1")).turns_wifi_off);
    }

    #[test]
    fn the_first_missing_item_decides() {
        let no_card = r#"{"hardware":false,"missing":[{"id":"hardware","say":"No Wi-Fi card."}],"issues":[]}"#;
        let r = report(&parse(no_card), &[]);
        assert_eq!(
            (r.state, r.reason.as_str()),
            (State::NoCard, "No Wi-Fi card.")
        );
        let channel = r#"{"station":"wlp2s0","mode":"shared","hardware":true,"missing":[{"id":"radio","say":"Wrong channel."},{"id":"backend","say":"x"}]}"#;
        let r = report(&parse(channel), &[]);
        assert_eq!(
            (r.state, r.reason.as_str()),
            (State::NotReady, "Wrong channel.")
        );
    }
}
