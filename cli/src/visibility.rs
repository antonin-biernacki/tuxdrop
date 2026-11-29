//! `owlypost status`, `owlypost visible` and `owlypost stop`.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use owlypost_common::client::DaemonProxy;

use crate::Outcome;
use crate::daemon::{self, fail};

/// How long `owlypost visible` lasts without `--for`, as in the Quick
/// Settings menu.
pub const DEFAULT_SECONDS: u32 = 600;

/// The visibility period: a number followed by `s`, `m` or `h`, such as
/// `90s`, `10m` or `1h`.
pub fn parse_duration(text: &str) -> Result<u32, String> {
    let invalid = || format!("{text:?} is not a duration: use for example 90s, 10m or 1h.");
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
        return Err("The duration can't be 0: use --until-off to stay visible.".into());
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
            println!("OwlyPost is ready, and not visible.");
            if daemon.turns_wifi_off().await.unwrap_or(false) {
                println!("{WIFI_OFF}");
            }
        }
        Ok(Visibility::Starting) => println!("OwlyPost is becoming visible."),
        Ok(Visibility::Until(None)) => println!("OwlyPost is visible until turned off."),
        Ok(Visibility::Until(Some(left))) => {
            println!("OwlyPost is visible, {}.", time_left(left));
        }
        Err(e) => return daemon::failed(&e),
    }
    Outcome::Success
}

pub async fn visible(seconds: u32) -> Outcome {
    let daemon = match daemon::ready().await {
        Ok(daemon) => daemon,
        Err(outcome) => return outcome,
    };
    let was_off = matches!(visibility(&daemon).await, Ok(Visibility::Off));
    if was_off && daemon.turns_wifi_off().await.unwrap_or(false) {
        eprintln!("{WIFI_OFF}");
    }
    if let Err(e) = daemon.set_visible(seconds).await {
        return daemon::failed(&e);
    }
    if seconds == 0 {
        println!("OwlyPost is visible until turned off. Run owlypost stop to stop.");
    } else {
        println!(
            "OwlyPost is visible, {}.",
            time_left(Duration::from_secs(seconds.into()))
        );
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
        Ok(Visibility::Off) => println!("OwlyPost wasn't visible."),
        Ok(_) => println!("OwlyPost is no longer visible."),
        Err(e) => return fail(Outcome::Failed, &owlypost_common::client::error_message(&e)),
    }
    Outcome::Success
}

/// The same sentence as in the Quick Settings menu.
const WIFI_OFF: &str = "Your Wi-Fi turns off while OwlyPost is visible, and comes back afterwards.";

enum Visibility {
    Off,
    Starting,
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
        _ => Visibility::Off,
    })
}

/// As the Quick Settings toggle says it: "7 minutes left".
fn time_left(left: Duration) -> String {
    let seconds = left.as_secs();
    if seconds < 60 {
        return "less than a minute left".into();
    }
    match seconds.div_ceil(60) {
        1 => "1 minute left".into(),
        minutes => format!("{minutes} minutes left"),
    }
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
