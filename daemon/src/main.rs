//! TuxDrop session daemon.
//!
//! Owns the daemon's name on the session bus and serves its API until it is
//! stopped. On the way out, it gives the radio back.

mod ble;
mod browse;
mod compat;
mod dbus;
mod radio;
mod receive;
mod send;
mod visibility;
mod wifi;

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, OnceLock};

use tokio::signal::unix::{SignalKind, signal};
use tracing_subscriber::EnvFilter;
use tuxdrop_common::{DBUS_NAME, OBJECT_PATH};
use zbus::fdo::{RequestNameFlags, RequestNameReply};

/// Environment variable for the log filter, in `tracing` syntax.
const LOG_ENV: &str = "TUXDROP_LOG";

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
    // owly-airdrop leaves the choice of crypto provider to the application.
    let _ = rustls::crypto::ring::default_provider().install_default();
    let (notices, notices_rx) = tokio::sync::mpsc::unbounded_channel();
    let receiving = Arc::new(receive::Receiving::new(
        notices,
        download_dir()?,
        state_dir()?,
    ));
    let (found, found_rx) = tokio::sync::mpsc::unbounded_channel();
    let session = Arc::new(OnceLock::new());
    let radio = radio::Radio::new();
    let visibility =
        visibility::Visibility::new(notifier(session.clone()), radio.clone(), receiving.clone());
    let browsing = browse::Browsing::new(
        radio.clone(),
        found,
        notifier(session.clone()),
        state_dir()?,
    );
    let (sent, sent_rx) = tokio::sync::mpsc::unbounded_channel();
    let sending = send::Sending::new(radio.clone(), browsing.clone(), sent, state_dir()?);
    let compatibility =
        compat::Compatibility::start(notifier(session.clone()), radio.clone()).await;
    connection
        .object_server()
        .at(
            OBJECT_PATH,
            dbus::Daemon {
                visibility: visibility.clone(),
                inbox: receiving.inbox.clone(),
                browsing: browsing.clone(),
                sending: sending.clone(),
                compatibility,
            },
        )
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
    let _ = session.set(connection.clone());
    forward(connection.clone(), notices_rx);
    forward(connection.clone(), found_rx);
    forward(connection.clone(), sent_rx);
    tracing::info!(
        "tuxdrop-daemon {} serving {DBUS_NAME}",
        env!("CARGO_PKG_VERSION")
    );

    let mut term = signal(SignalKind::terminate()).map_err(|e| e.to_string())?;
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = term.recv() => {}
    }
    tracing::info!("stopping");
    tokio::join!(sending.shutdown(), browsing.shutdown());
    visibility.stop("the daemon is stopping").await;
    radio.shutdown().await;
    // Leave the last signals, such as `SendFailed`, time to go out.
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    Ok(())
}

/// Where received files go: `~/TuxDrop` (`DOWNLOAD_DIR` in `identifiers.env`).
fn download_dir() -> Result<PathBuf, String> {
    let home = std::env::var_os("HOME").ok_or("HOME is not set")?;
    Ok(PathBuf::from(home).join(tuxdrop_common::DOWNLOAD_DIR))
}

/// Where the daemon keeps its TLS identity: `$XDG_STATE_HOME/tuxdrop`.
fn state_dir() -> Result<PathBuf, String> {
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
        .map(|dir| dir.join("tuxdrop"))
        .ok_or_else(|| "neither XDG_STATE_HOME nor HOME is set".into())
}

/// Emits a signal for each notice.
fn forward<T: Into<dbus::Signal> + Send + 'static>(
    connection: zbus::Connection,
    mut notices: tokio::sync::mpsc::UnboundedReceiver<T>,
) {
    tokio::spawn(async move {
        let server = connection.object_server();
        let Ok(iface) = server.interface::<_, dbus::Daemon>(OBJECT_PATH).await else {
            return;
        };
        while let Some(notice) = notices.recv().await {
            if let Err(e) = dbus::emit(iface.signal_emitter(), notice.into()).await {
                tracing::warn!("cannot emit a signal: {e}");
            }
        }
    });
}

/// Emits the changed properties on the session bus, once it is set up.
fn notifier(session: Arc<OnceLock<zbus::Connection>>) -> visibility::Notify {
    Arc::new(move || {
        let Some(connection) = session.get().cloned() else {
            return;
        };
        tokio::spawn(async move {
            let server = connection.object_server();
            if let Ok(iface) = server.interface::<_, dbus::Daemon>(OBJECT_PATH).await {
                dbus::emit_changes(iface.signal_emitter(), &*iface.get().await).await;
            }
        });
    })
}
