//! OwlyPost session daemon.
//!
//! Owns the daemon's name on the session bus and serves its API until it is
//! stopped. Receiving and sending arrive in versions 0.1 and 0.2.

mod dbus;

use std::process::ExitCode;

use owlypost_common::{DBUS_NAME, OBJECT_PATH};
use tokio::signal::unix::{SignalKind, signal};
use tracing_subscriber::EnvFilter;
use zbus::fdo::{RequestNameFlags, RequestNameReply};

/// Environment variable for the log filter, in `tracing` syntax.
const LOG_ENV: &str = "OWLYPOST_LOG";

#[tokio::main]
async fn main() -> ExitCode {
    init_logging();
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn init_logging() {
    let filter = EnvFilter::try_from_env(LOG_ENV).unwrap_or_else(|_| EnvFilter::new("info"));
    let logs = tracing_subscriber::fmt().with_env_filter(filter);
    // Under systemd, the journal adds the time itself.
    if std::env::var_os("JOURNAL_STREAM").is_some() {
        logs.without_time().with_ansi(false).init();
    } else {
        logs.init();
    }
}

async fn run() -> Result<(), String> {
    let connection = zbus::Connection::session()
        .await
        .map_err(|e| format!("cannot connect to the session bus: {e}"))?;
    connection
        .object_server()
        .at(OBJECT_PATH, dbus::Daemon)
        .await
        .map_err(|e| format!("cannot serve {OBJECT_PATH}: {e}"))?;
    // Fail at once if another daemon runs, instead of queueing for the name.
    let reply = connection
        .request_name_with_flags(DBUS_NAME, RequestNameFlags::DoNotQueue.into())
        .await
        .map_err(|e| format!("cannot own {DBUS_NAME} on the session bus: {e}"))?;
    if reply != RequestNameReply::PrimaryOwner {
        return Err(format!("{DBUS_NAME} is already owned: another daemon runs"));
    }
    tracing::info!(
        "owlypost-daemon {} serving {DBUS_NAME}",
        env!("CARGO_PKG_VERSION")
    );

    let mut term = signal(SignalKind::terminate()).map_err(|e| e.to_string())?;
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = term.recv() => {}
    }
    tracing::info!("stopping");
    Ok(())
}
