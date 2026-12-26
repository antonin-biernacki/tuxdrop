//! TuxDrop session daemon.
//!
//! Owns the daemon's name on the session bus and serves its API until it is
//! stopped. On the way out, it gives the radio back.

mod ble;
mod bluetooth;
mod bookmark;
mod browse;
mod compat;
mod dbus;
mod extension;
mod folder;
mod pause;
mod quickshare;
mod radio;
mod receive;
mod sandbox;
mod send;
mod settings;
mod transfers;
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

/// The exit status that asks systemd to start the daemon again
/// (`RestartForceExitStatus=` in its unit), after the receive folder
/// changed.
const RESTART: u8 = 75;

/// How long the receive folder must stay the same before the restart.
const SETTLE: std::time::Duration = std::time::Duration::from_secs(2);

fn main() -> ExitCode {
    tuxdrop_common::i18n::init();
    init_logging();
    let result = match std::env::args().nth(1).as_deref() {
        // Run by tuxdrop-prepare.service, outside the sandbox.
        Some("--prepare") => prepare_state_dir()
            .and_then(|dir| folder::prepare(&dir, &state_dir()?))
            .map(|()| ExitCode::SUCCESS),
        // Run by the settings window when `sidebar-bookmark` changes.
        Some("--bookmark") => prepare_state_dir().and_then(|dir| {
            bookmark::update(&folder::load()?.path, &dir, &state_dir()?);
            Ok(ExitCode::SUCCESS)
        }),
        // Run at login by the autostart file <APP_ID>.Enable.desktop.
        Some("--enable-extension") => prepare_state_dir()
            .and_then(|dir| extension::enable_once(&dir))
            .map(|()| ExitCode::SUCCESS),
        Some(other) => Err(format!("unknown argument {other:?}")),
        None => tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())
            .and_then(|runtime| runtime.block_on(run())),
    };
    result.unwrap_or_else(|e| {
        tracing::error!("{e}");
        ExitCode::FAILURE
    })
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

async fn run() -> Result<ExitCode, String> {
    let connection = zbus::Connection::session()
        .await
        .map_err(|e| format!("cannot connect to the session bus: {e}"))?;
    // owly-airdrop leaves the choice of crypto provider to the application.
    let _ = rustls::crypto::ring::default_provider().install_default();
    let settings = settings::Settings::start();
    if sandbox::Sandbox::current() == sandbox::Sandbox::Reduced {
        tracing::warn!(
            "reduced sandbox: this system refuses user namespaces, so the home folder is not hidden"
        );
    }
    let folder = folder::load()?;
    folder.check_mount()?;
    if let Some(problem) = &folder.problem {
        tracing::warn!("{problem} Receiving into {}.", folder.path.display());
    }
    let (notices, notices_rx) = tokio::sync::mpsc::unbounded_channel();
    let received = notices.clone();
    let transfers = Arc::<transfers::Transfers>::default();
    let receiving = Arc::new(receive::Receiving::new(
        notices,
        receive::Destination {
            written: folder.written(),
            folder: folder.path.clone(),
        },
        state_dir()?,
        transfers.clone(),
    ));
    receiving.watch_folder();
    let (found, found_rx) = tokio::sync::mpsc::unbounded_channel();
    let (sent, sent_rx) = tokio::sync::mpsc::unbounded_channel();
    let session = Arc::new(OnceLock::new());
    let quick_share = quickshare::QuickShare::start(
        &connection,
        quickshare::Notices {
            received,
            found: found.clone(),
            sent: sent.clone(),
        },
        notifier(session.clone()),
        transfers.clone(),
    )
    .await
    .map_err(|e| format!("cannot follow Quick Share: {e}"))?;
    let radio = radio::Radio::new();
    let visibility =
        visibility::Visibility::new(notifier(session.clone()), radio.clone(), receiving.clone());
    let browsing = browse::Browsing::new(
        radio.clone(),
        found,
        notifier(session.clone()),
        state_dir()?,
    );
    let sending = send::Sending::new(
        radio.clone(),
        browsing.clone(),
        sent,
        state_dir()?,
        transfers.clone(),
    );
    let compatibility =
        compat::Compatibility::start(notifier(session.clone()), radio.clone()).await;
    let bluetooth = bluetooth::Bluetooth::start(notifier(session.clone())).await;
    let pause = pause::Pause::new(visibility.clone(), browsing.clone());
    let _ = quick_share.pause.set(pause.clone());
    connection
        .object_server()
        .at(
            OBJECT_PATH,
            dbus::Daemon {
                visibility: visibility.clone(),
                inbox: receiving.inbox.clone(),
                browsing: browsing.clone(),
                sending: sending.clone(),
                quick_share: quick_share.clone(),
                pause,
                leaving_wifi: Default::default(),
                compatibility,
                bluetooth,
                radio: radio.clone(),
                transfers: transfers.clone(),
                folder: folder.clone(),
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
    // `AskBeforeReceiving` and `AcceptsWithoutAsking` follow the setting.
    {
        let notify = notifier(session.clone());
        let mut ask = settings.ask();
        tokio::spawn(async move {
            while ask.changed().await.is_ok() {
                notify();
            }
        });
    }
    // Turned off in the settings, each stops being used at once.
    {
        let notify = notifier(session.clone());
        let (mut airdrop, mut quick) = (settings.airdrop(), settings.quick_share());
        let (visibility, browsing) = (visibility.clone(), browsing.clone());
        let quick_share = quick_share.clone();
        tokio::spawn(async move {
            loop {
                let changed = tokio::select! {
                    changed = airdrop.changed() => changed,
                    changed = quick.changed() => changed,
                };
                if changed.is_err() {
                    return;
                }
                notify();
                if !*airdrop.borrow_and_update() {
                    browsing.stop("AirDrop was turned off");
                    visibility.stop("AirDrop was turned off").await;
                }
                if !*quick.borrow_and_update() {
                    quick_share.stop().await;
                    quick_share.stop_browsing().await;
                }
            }
        });
    }
    // `Busy` follows the radio.
    {
        let notify = notifier(session.clone());
        let mut busy = radio.busy();
        tokio::spawn(async move {
            while busy.changed().await.is_ok() {
                notify();
            }
        });
    }
    // `Transferring` follows the transfers.
    {
        let notify = notifier(session.clone());
        let mut running = transfers.watch();
        tokio::spawn(async move {
            while running.changed().await.is_ok() {
                notify();
            }
        });
    }
    forward(connection.clone(), notices_rx);
    forward(connection.clone(), found_rx);
    forward(connection.clone(), sent_rx);
    follow_clients(connection.clone(), browsing.clone(), quick_share.clone()).await;
    tracing::info!(
        "tuxdrop-daemon {} serving {DBUS_NAME}",
        env!("CARGO_PKG_VERSION")
    );

    let mut term = signal(SignalKind::terminate()).map_err(|e| e.to_string())?;
    let status = tokio::select! {
        _ = tokio::signal::ctrl_c() => ExitCode::SUCCESS,
        _ = term.recv() => ExitCode::SUCCESS,
        () = folder_changed(&settings, &radio, &quick_share, &receiving.folder_gone) => {
            tracing::info!("the receive folder changed or was deleted: restarting");
            ExitCode::from(RESTART)
        }
    };
    tracing::info!("stopping");
    tokio::join!(sending.shutdown(), browsing.shutdown(), quick_share.stop());
    visibility.stop("the daemon is stopping").await;
    radio.shutdown().await;
    // Leave the last signals, such as `SendFailed`, time to go out.
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    Ok(status)
}

/// Returns once the receive folder set changed while the daemon runs, and
/// the daemon is idle: not visible, not browsing, not sending. The radio is
/// then closed, so that it stays idle until the daemon exits.
///
/// The setting is compared with its value when the daemon started, not
/// with the one `--prepare` read: run by hand, without `--prepare`, or with
/// settings read differently in the sandbox, the daemon would otherwise
/// restart over and over.
///
/// Also returns, once idle, when the folder was deleted: `gone` is woken.
async fn folder_changed(
    settings: &settings::Settings,
    radio: &radio::Radio,
    quick_share: &quickshare::QuickShare,
    gone: &tokio::sync::Notify,
) {
    let mut set = settings.folder();
    let start = set.borrow_and_update().clone();
    loop {
        let changed = async {
            if set.wait_for(|s| *s != start).await.is_err() {
                std::future::pending::<()>().await;
            }
        };
        tokio::select! {
            () = changed => {}
            () = gone.notified() => break,
        }
        // Waits for the folder to settle, so that a few changes in a row
        // restart once: systemd stops restarting a unit that does it too
        // often.
        set.mark_unchanged();
        tokio::time::sleep(SETTLE).await;
        if !set.has_changed().unwrap_or(false) && *set.borrow() != start {
            break;
        }
    }
    let mut busy = radio.busy();
    loop {
        if busy.wait_for(|b| !*b).await.is_err() {
            std::future::pending::<()>().await;
        }
        quick_share.idle().await;
        if *busy.borrow() {
            continue;
        }
        if radio.close_if_idle().await {
            return;
        }
        // Taken again meanwhile: wait for it to be given back.
        busy.mark_unchanged();
        let _ = busy.changed().await;
    }
}

/// Ends the browse of a client that leaves the bus, such as a program
/// that crashed, instead of letting it run until its end.
async fn follow_clients(
    connection: zbus::Connection,
    browsing: Arc<browse::Browsing>,
    quick_share: Arc<quickshare::QuickShare>,
) {
    use futures_util::StreamExt;
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .sender("org.freedesktop.DBus")
        .and_then(|b| b.interface("org.freedesktop.DBus"))
        .and_then(|b| b.member("NameOwnerChanged"))
        .map(|b| b.build());
    let stream = match rule {
        Ok(rule) => zbus::MessageStream::for_match_rule(rule, &connection, None).await,
        Err(e) => Err(e),
    };
    let mut stream = match stream {
        Ok(stream) => stream,
        Err(e) => {
            tracing::warn!("cannot follow the clients leaving the bus: {e}");
            return;
        }
    };
    tokio::spawn(async move {
        while let Some(Ok(message)) = stream.next().await {
            let body = message.body();
            let Ok((name, _, new)) = body.deserialize::<(&str, &str, &str)>() else {
                continue;
            };
            if name.starts_with(':') && new.is_empty() {
                browsing.leave(name);
                quick_share.leave(name).await;
            }
        }
    });
}

/// Where the daemon keeps its TLS identity: `$XDG_STATE_HOME/tuxdrop`.
fn state_dir() -> Result<PathBuf, String> {
    xdg_state_home().map(|dir| dir.join("tuxdrop"))
}

/// Where `--prepare`, `--bookmark` and `--enable-extension` keep theirs, which the daemon's
/// sandbox hides: `$XDG_STATE_HOME/tuxdrop-prepare`.
fn prepare_state_dir() -> Result<PathBuf, String> {
    xdg_state_home().map(|dir| dir.join("tuxdrop-prepare"))
}

fn xdg_state_home() -> Result<PathBuf, String> {
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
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
