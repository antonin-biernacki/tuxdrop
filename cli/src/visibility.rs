//! `tuxdrop status`, `tuxdrop visible` and `tuxdrop stop`.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tuxdrop_common::client::DaemonProxy;
use tuxdrop_common::i18n::{gettext, ngettext};

use crate::Outcome;
use crate::daemon::{self, fail};

/// How long `tuxdrop visible` lasts without `--for`, as in the Quick
/// Settings menu.
pub const DEFAULT_SECONDS: u32 = 600;

/// The longest visibility period during which files can be accepted
/// without asking, as the daemon has it.
const UNASKED_MAX_SECONDS: u32 = 600;

/// The visibility period: a number followed by `s`, `m` or `h`, such as
/// `90s`, `10m` or `1h`.
pub fn parse_duration(text: &str) -> Result<u32, String> {
    let invalid = || {
        gettext("{text} is not a duration. Use for example 90s, 10m or 1h.")
            .replace("{text}", &format!("{text:?}"))
    };
    let unit = text.chars().last().ok_or_else(invalid)?;
    let factor: u64 = match unit {
        's' => 1,
        'm' => 60,
        'h' => 3600,
        _ => return Err(invalid()),
    };
    let number: u64 = text[..text.len() - 1].parse().map_err(|_| invalid())?;
    let seconds = number.checked_mul(factor).ok_or_else(invalid)?;
    if seconds == 0 {
        return Err(gettext(
            "The duration can't be 0. Use --until-off to stay visible.",
        ));
    }
    u32::try_from(seconds).map_err(|_| invalid())
}

pub async fn status() -> Outcome {
    let daemon = match daemon::connect().await {
        Ok(daemon) => daemon,
        Err(outcome) => return outcome,
    };
    let blocker = match daemon::blocker(&daemon).await {
        Ok(blocker) => blocker,
        Err(outcome) => return outcome,
    };
    if let Some(blocker) = blocker {
        println!("{}", daemon::describe(&blocker));
        return Outcome::Success;
    }
    match visibility(&daemon).await {
        Ok(Visibility::Off) => {
            println!("{}", gettext("TuxDrop is ready, and not visible."));
            if tuxdrop_common::wifi::turns_off(&daemon)
                .await
                .unwrap_or(false)
            {
                println!("{}", gettext(WIFI_OFF));
            }
        }
        Ok(Visibility::Starting) => println!("{}", gettext("TuxDrop is becoming visible.")),
        Ok(Visibility::Stopping) => println!("{}", gettext("TuxDrop is stopping.")),
        Ok(Visibility::Until(None)) => {
            println!("{}", gettext("TuxDrop is visible until turned off."));
        }
        Ok(Visibility::Until(Some(left))) => println!("{}", visible_for(left)),
        Err(e) => return daemon::failed(&e),
    }
    if let Some(line) = asking(&daemon).await {
        println!("{line}");
    }
    Outcome::Success
}

/// Whether TuxDrop asks before receiving, when it doesn't always.
async fn asking(daemon: &DaemonProxy<'_>) -> Option<String> {
    if daemon.accepts_without_asking().await.unwrap_or(false) {
        Some(gettext("Accepting files without asking."))
    } else if !daemon.ask_before_receiving().await.unwrap_or(true) {
        Some(gettext(
            "Files are accepted without asking while visible for 10 minutes or less.",
        ))
    } else {
        None
    }
}

pub async fn visible(seconds: u32, yes: bool) -> Outcome {
    let daemon = match daemon::ready().await {
        Ok(daemon) => daemon,
        Err(outcome) => return outcome,
    };
    if let Err(outcome) = daemon::confirm_wifi(&daemon, WIFI_OFF, yes).await {
        return outcome;
    }
    if let Err(e) = daemon.set_visible(seconds).await {
        return daemon::failed(&e);
    }
    if seconds == 0 {
        println!(
            "{}",
            gettext("TuxDrop is visible until turned off. Run tuxdrop stop to stop.")
        );
    } else {
        println!("{}", visible_for(Duration::from_secs(seconds.into())));
    }
    // From the setting, which doesn't change here: the cached state may
    // not have followed yet.
    if seconds > 0
        && seconds <= UNASKED_MAX_SECONDS
        && !daemon.ask_before_receiving().await.unwrap_or(true)
    {
        println!("{}", gettext("Accepting files without asking."));
    }
    Outcome::Success
}

pub async fn stop() -> Outcome {
    let daemon = match daemon::connect().await {
        Ok(daemon) => daemon,
        Err(outcome) => return outcome,
    };
    let was = visibility(&daemon).await;
    if let Err(e) = daemon.stop().await {
        return daemon::failed(&e);
    }
    match was {
        Ok(Visibility::Off | Visibility::Stopping) => {
            println!("{}", gettext("TuxDrop wasn't visible."));
        }
        Ok(_) => println!("{}", gettext("TuxDrop is no longer visible.")),
        Err(e) => return fail(Outcome::Failed, &tuxdrop_common::client::error_message(&e)),
    }
    Outcome::Success
}

/// The same sentence as in the Quick Settings menu, in English.
const WIFI_OFF: &str = tuxdrop_common::wifi::WHILE_VISIBLE;

enum Visibility {
    Off,
    Starting,
    /// Giving the radio back.
    Stopping,
    /// Visible, with the time left, `None` until turned off.
    Until(Option<Duration>),
}

async fn visibility(daemon: &DaemonProxy<'_>) -> zbus::Result<Visibility> {
    Ok(match daemon.state().await?.as_str() {
        "visible" => match daemon.visible_until().await? {
            0 => Visibility::Until(None),
            until => {
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs());
                Visibility::Until(Some(Duration::from_secs(until.saturating_sub(now))))
            }
        },
        "starting" => Visibility::Starting,
        "stopping" => Visibility::Stopping,
        _ => Visibility::Off,
    })
}

/// "TuxDrop is visible, 7 minutes left."
fn visible_for(left: Duration) -> String {
    gettext("TuxDrop is visible, {time_left}.").replace("{time_left}", &time_left(left))
}

/// As the Quick Settings toggle says it: "7 minutes left".
fn time_left(left: Duration) -> String {
    let seconds = left.as_secs();
    if seconds < 60 {
        return gettext("less than a minute left");
    }
    let minutes = u32::try_from(seconds.div_ceil(60)).unwrap_or(u32::MAX);
    ngettext("{n} minute left", "{n} minutes left", minutes).replace("{n}", &minutes.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_with_a_unit() {
        assert_eq!(parse_duration("90s"), Ok(90));
        assert_eq!(parse_duration("10m"), Ok(600));
        assert_eq!(parse_duration("2h"), Ok(7200));
    }

    #[test]
    fn durations_without_a_unit_or_zero_are_refused() {
        for text in ["", "10", "m", "1.5m", "-1m", "10 m", "0m", "99999999h"] {
            assert!(parse_duration(text).is_err(), "{text}");
        }
    }

    #[test]
    fn time_left_rounds_up_to_the_minute() {
        assert_eq!(
            time_left(Duration::from_secs(30)),
            "less than a minute left"
        );
        assert_eq!(time_left(Duration::from_secs(60)), "1 minute left");
        assert_eq!(time_left(Duration::from_secs(61)), "2 minutes left");
        assert_eq!(time_left(Duration::from_secs(600)), "10 minutes left");
    }

    #[test]
    fn the_wifi_sentence_is_the_extension_one() {
        let extension = include_str!("../../shell-extension/visibility.js");
        assert!(extension.contains(&format!("'{WIFI_OFF}'")));
    }
}
