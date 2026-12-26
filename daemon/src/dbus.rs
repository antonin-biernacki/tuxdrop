//! The session D-Bus API of the daemon.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use zbus::interface;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{OwnedValue, Value};

use crate::bluetooth::Bluetooth;
use crate::browse::{self, BrowseError, Browsing};
use crate::compat::{self, Compatibility};
use crate::folder::Folder;
use crate::pause::Pause;
use crate::quickshare::{self, QuickShare, Route};
use crate::radio::StartError;
use crate::receive::{Inbox, Notice};
use crate::send::{self, SendError, Sending};
use crate::visibility::{self, Visibility};
use tuxdrop_common::i18n::gettext;

/// The object served at `tuxdrop_common::OBJECT_PATH`.
pub struct Daemon {
    pub visibility: Arc<Visibility>,
    pub inbox: Arc<Inbox>,
    pub browsing: Arc<Browsing>,
    pub sending: Arc<Sending>,
    pub quick_share: Arc<QuickShare>,
    pub pause: Arc<Pause>,
    /// The programs whose next transfer may leave the Wi-Fi network in use.
    pub leaving_wifi: Mutex<HashSet<String>>,
    pub compatibility: Arc<Compatibility>,
    pub bluetooth: Arc<Bluetooth>,
    pub radio: Arc<crate::radio::Radio>,
    pub transfers: Arc<crate::transfers::Transfers>,
    /// Fixed for the daemon's lifetime: it restarts when the folder
    /// changes.
    pub folder: Folder,
}

/// The API's errors. The prefix has to be a literal: a test checks it
/// against `tuxdrop_common::APP_ID`.
#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "io.github.antonin_biernacki.TuxDrop.Error")]
pub enum Error {
    #[zbus(error)]
    ZBus(zbus::Error),
    /// Visibility is already starting, or another program holds the radio.
    Busy(String),
    /// Not now: trying again later may work, for example once Wi-Fi is on
    /// another channel.
    NotNow(String),
    /// No usable radio, or it failed to come up.
    NoRadio(String),
    /// Not allowed to take the radio from this session.
    NotAuthorized(String),
    /// owlyd can't be reached: owly is probably not installed.
    Unavailable(String),
    /// No Bluetooth adapter, or Bluetooth is off and could not be turned
    /// on. Nearby iPhones only answer once a Bluetooth advertisement has
    /// woken them.
    NoBluetooth(String),
    /// No receiver with this id was found by browsing.
    UnknownPeer(String),
    /// No file, a relative path, or a file that can't be read.
    InvalidFiles(String),
    /// No link, too many, or one that isn't an `http` or `https` link.
    InvalidUrls(String),
    /// No transfer with this id is running.
    UnknownTransfer(String),
    /// Something else failed.
    Failed(String),
    /// No request with this id is waiting: answered, withdrawn or timed out.
    UnknownRequest(String),
}

impl From<StartError> for Error {
    fn from(e: StartError) -> Self {
        match e {
            StartError::Busy(m) => Error::Busy(m),
            StartError::NotNow(m) => Error::NotNow(m),
            StartError::NoRadio(m) => Error::NoRadio(m),
            StartError::NotAuthorized(m) => Error::NotAuthorized(m),
            StartError::Unavailable(m) => Error::Unavailable(m),
            StartError::Cancelled => Error::Failed(gettext("Stopped while starting.")),
        }
    }
}

impl From<BrowseError> for Error {
    fn from(e: BrowseError) -> Self {
        match e {
            BrowseError::Radio(e) => e.into(),
            BrowseError::Bluetooth(e) => Error::NoBluetooth(e.to_string()),
            BrowseError::Failed(m) => Error::Failed(m),
        }
    }
}

impl From<SendError> for Error {
    fn from(e: SendError) -> Self {
        match e {
            SendError::TooMany(m) => Error::Busy(m),
            SendError::UnknownPeer(m) => Error::UnknownPeer(m),
            SendError::InvalidFiles(m) => Error::InvalidFiles(m),
            SendError::InvalidUrls(m) => Error::InvalidUrls(m),
            SendError::Bluetooth(e) => Error::NoBluetooth(e.to_string()),
            SendError::Radio(e) => e.into(),
            SendError::Failed(m) => Error::Failed(m),
        }
    }
}

/// An error of rquickshare's service.
fn quick_share_error(e: zbus::Error) -> Error {
    if let zbus::Error::MethodError(name, message, _) = &e {
        let message = message.clone().unwrap_or_default();
        match name.as_str().rsplit('.').next() {
            Some("Busy") => return Error::Busy(message),
            Some("InvalidFiles") => return Error::InvalidFiles(message),
            Some("InvalidUrl") => return Error::InvalidUrls(message),
            Some("UnknownPeer") => return Error::UnknownPeer(message),
            _ => {}
        }
    }
    Error::Failed(gettext("Quick Share: {error}").replace("{error}", &e.to_string()))
}

impl Daemon {
    /// Whether AirDrop is on, and nothing known stands in its way.
    fn airdrop_ready(&self) -> bool {
        crate::settings::airdrop() && self.compatibility.report().state == compat::State::Ready
    }

    /// Whether to try AirDrop: also when it can't work, for its error, if
    /// there is no Quick Share to use instead.
    fn tries_airdrop(&self) -> bool {
        !self.pause.active()
            && (self.airdrop_ready() || (crate::settings::airdrop() && !self.quick_share.ready()))
    }

    /// Before a transfer to `receiver` of Quick Share: AirDrop pauses if the
    /// transfer moves to the receiver's own Wi-Fi network.
    async fn make_way(&self, client: &str, receiver: &str) -> Option<crate::pause::Paused> {
        let leaving = self.leaving_wifi.lock().unwrap().remove(client);
        match self.quick_share.route(receiver).await {
            Route::Hotspot => {}
            Route::LeavingWifi if leaving => self.quick_share.may_leave_wifi().await,
            _ => return None,
        }
        Some(self.pause.start().await)
    }

    fn nothing_on(&self) -> bool {
        !crate::settings::airdrop() && !self.quick_share.ready()
    }

    /// One of the two is enough: what stops only one is logged.
    fn either(
        airdrop: Option<Result<(), Error>>,
        quick_share: Option<Result<(), Error>>,
    ) -> Result<(), Error> {
        match (airdrop, quick_share) {
            (Some(Ok(())), Some(Err(e))) => {
                tracing::warn!("only AirDrop works: {e}");
                Ok(())
            }
            (Some(Err(e)), Some(Ok(()))) => {
                tracing::warn!("only Quick Share works: {e}");
                Ok(())
            }
            (Some(result), _) | (None, Some(result)) => result,
            (None, None) => Err(Error::NotNow(gettext(TURNED_OFF))),
        }
    }
}

/// As `tuxdrop_common::compat` says it.
const TURNED_OFF: &str = "AirDrop is turned off, and Quick Share is turned off or not installed. Turn one on in TuxDrop's settings.";

// The interface name has to be a literal here. A test checks that it still
// matches `tuxdrop_common::DBUS_INTERFACE` after a rename.
#[interface(name = "io.github.antonin_biernacki.TuxDrop.Daemon1")]
impl Daemon {
    /// Becomes visible to nearby devices for `seconds`, 0 meaning until
    /// `Stop`, with AirDrop, Quick Share or both. When already visible, only
    /// the end changes.
    async fn set_visible(&self, seconds: u32) -> Result<(), Error> {
        // AirDrop follows once it goes on.
        if crate::settings::airdrop() {
            self.pause.set_visible(Some(seconds));
        }
        let airdrop = async {
            if !self.tries_airdrop() {
                return None;
            }
            Some(
                self.visibility
                    .set_visible(seconds)
                    .await
                    .map_err(Error::from),
            )
        };
        let folder = self.receive_folder();
        let quick_share = async {
            if !self.quick_share.ready() {
                return None;
            }
            let result = self.quick_share.set_visible(seconds, &folder).await;
            Some(result.map_err(quick_share_error))
        };
        let (airdrop, quick_share) = tokio::join!(airdrop, quick_share);
        Self::either(airdrop, quick_share)
    }

    /// Stops being visible and gives the radio back.
    async fn stop(&self) {
        self.pause.set_visible(None);
        tokio::join!(
            self.visibility.stop("asked to stop"),
            self.quick_share.stop()
        );
    }

    /// Looks for nearby receivers for `seconds`, 0 meaning that the caller
    /// is done. Each caller has its own end, and browsing lasts until the
    /// latest one. Receivers found earlier are forgotten, with `PeerLost`,
    /// when a new browse starts.
    async fn browse(
        &self,
        #[zbus(header)] header: zbus::message::Header<'_>,
        seconds: u32,
    ) -> Result<(), Error> {
        let client = header.sender().map(|s| s.to_string()).unwrap_or_default();
        if seconds == 0 {
            self.browsing.leave(&client);
            self.quick_share.leave(&client).await;
            return Ok(());
        }
        let airdrop = async {
            if !self.tries_airdrop() {
                return None;
            }
            let result = self.browsing.browse(&client, seconds).await;
            Some(result.map_err(Error::from))
        };
        let quick_share = async {
            if !self.quick_share.ready() {
                return None;
            }
            let result = self.quick_share.browse(&client, seconds).await;
            Some(result.map_err(quick_share_error))
        };
        let (airdrop, quick_share) = tokio::join!(airdrop, quick_share);
        Self::either(airdrop, quick_share)
    }

    /// The receivers found by the running or the last browse, as `PeerFound`
    /// gives them: id, name, model. A browse that is already running sends
    /// no `PeerFound` again for them, so a client that joins it reads them
    /// here, after `Browse`.
    fn peers(&self) -> Vec<(String, String, String)> {
        let mut peers = self.browsing.peers();
        peers.extend(self.quick_share.peers());
        peers
    }

    /// Whether a transfer to `receiver` is slow, over Bluetooth, unless
    /// `MayLeaveWifi` lets it leave the Wi-Fi network in use: the card can't
    /// be on the receiver's network as well.
    async fn needs_wifi_left(&self, receiver: &str) -> bool {
        match quickshare::receiver(receiver) {
            Some(receiver) => self.quick_share.route(receiver).await == Route::LeavingWifi,
            None => false,
        }
    }

    /// Lets the caller's next `Send` leave the Wi-Fi network in use until the
    /// transfer ends. It is joined again afterwards.
    async fn may_leave_wifi(&self, #[zbus(header)] header: zbus::message::Header<'_>) {
        let client = header.sender().map(|s| s.to_string()).unwrap_or_default();
        self.leaving_wifi.lock().unwrap().insert(client);
    }

    /// Sends `files`, each the name the receiver sees and a file the
    /// client opened for reading, to `receiver`, an id from `PeerFound`.
    /// Returns the transfer's id at once; the outcome comes with
    /// `SendDone`, `SendDeclined` or `SendFailed`. The daemon can't open
    /// files itself: its sandbox hides the home folder.
    async fn send(
        &self,
        #[zbus(header)] header: zbus::message::Header<'_>,
        files: Vec<(String, zbus::zvariant::OwnedFd)>,
        receiver: &str,
    ) -> Result<u64, Error> {
        let client = header.sender().map(|s| s.to_string()).unwrap_or_default();
        let files = files
            .into_iter()
            .map(|(name, fd)| (name, std::os::fd::OwnedFd::from(fd)))
            .collect();
        if let Some(receiver) = quickshare::receiver(receiver) {
            let paused = self.make_way(&client, receiver).await;
            let id = self.quick_share.send(&client, files, receiver).await;
            self.quick_share.hold_until_sent(&id, paused);
            return id.map_err(quick_share_error);
        }
        Ok(self.sending.send(&client, files, receiver).await?)
    }

    /// Sends web links (`http`, `https`, at most 16) to `receiver`, as
    /// `Send` does files. They open in the receiver's browser.
    async fn send_urls(
        &self,
        #[zbus(header)] header: zbus::message::Header<'_>,
        urls: Vec<String>,
        receiver: &str,
    ) -> Result<u64, Error> {
        let client = header.sender().map(|s| s.to_string()).unwrap_or_default();
        if let Some(receiver) = quickshare::receiver(receiver) {
            let [url] = urls.as_slice() else {
                return Err(Error::InvalidUrls(gettext(
                    "Quick Share sends one link at a time.",
                )));
            };
            let url = tuxdrop_common::share::check_url(url).map_err(Error::InvalidUrls)?;
            // Too small for a network of its own.
            let id = self.quick_share.send_url(&client, &url, receiver).await;
            return id.map_err(quick_share_error);
        }
        Ok(self.sending.send_urls(&client, urls, receiver).await?)
    }

    /// Cancels transfer `id`, which ends with `SendFailed`. Only the
    /// client that sent it may.
    async fn cancel(
        &self,
        #[zbus(header)] header: zbus::message::Header<'_>,
        id: u64,
    ) -> Result<(), Error> {
        let client = header.sender().map(|s| s.to_string()).unwrap_or_default();
        let cancelled = if quickshare::is_ours(id) {
            self.quick_share.cancel(id, &client).await
        } else {
            self.sending.cancel(id, &client)
        };
        if cancelled {
            Ok(())
        } else {
            Err(Error::UnknownTransfer(
                gettext("No transfer {id} is running.").replace("{id}", &id.to_string()),
            ))
        }
    }

    /// Accepts or declines the incoming request `id`.
    async fn answer(&self, id: u64, accept: bool) -> Result<(), Error> {
        let answered = if quickshare::is_ours(id) {
            self.quick_share.answer(id, accept).await
        } else {
            self.inbox.answer(id, accept)
        };
        if answered {
            tracing::info!(id, accept, "answered");
            Ok(())
        } else {
            Err(Error::UnknownRequest(
                gettext("No request {id} is waiting for an answer.")
                    .replace("{id}", &id.to_string()),
            ))
        }
    }

    /// A nearby device wants to send `files` (name, type, size in bytes, 0
    /// if unknown) or `urls`. Every string is the sender's: escape it
    /// before display. `thumbnail` is the preview it attached, possibly
    /// empty. Answer with `Answer`.
    #[zbus(signal)]
    async fn incoming_request(
        emitter: &SignalEmitter<'_>,
        id: u64,
        sender: &str,
        model: &str,
        files: Vec<(String, String, u64)>,
        urls: Vec<String>,
        thumbnail: Vec<u8>,
    ) -> zbus::Result<()>;

    /// The request `id` was accepted without asking: the user chose not to
    /// be asked, and the computer is visible for 10 minutes or less. Its
    /// files or links follow, as for an accepted `IncomingRequest`.
    #[zbus(signal)]
    async fn request_accepted(
        emitter: &SignalEmitter<'_>,
        id: u64,
        sender: &str,
        model: &str,
        files: Vec<(String, String, u64)>,
        urls: Vec<String>,
    ) -> zbus::Result<()>;

    /// The request `id` ended before an answer: the sender left, or it
    /// timed out and was declined.
    #[zbus(signal)]
    async fn request_withdrawn(emitter: &SignalEmitter<'_>, id: u64) -> zbus::Result<()>;

    /// The files of request `id` are in the download folder, at `paths`.
    #[zbus(signal)]
    async fn transfer_done(
        emitter: &SignalEmitter<'_>,
        id: u64,
        paths: Vec<String>,
    ) -> zbus::Result<()>;

    /// Request `id` shared links. They are never opened without the user.
    #[zbus(signal)]
    async fn urls_received(
        emitter: &SignalEmitter<'_>,
        id: u64,
        urls: Vec<String>,
    ) -> zbus::Result<()>;

    /// The transfer of request `id` failed.
    #[zbus(signal)]
    async fn transfer_failed(
        emitter: &SignalEmitter<'_>,
        id: u64,
        reason: &str,
    ) -> zbus::Result<()>;

    /// A receiver answered while browsing: `name` and `model` are its own,
    /// to escape before display. Sent again if they change.
    #[zbus(signal)]
    async fn peer_found(
        emitter: &SignalEmitter<'_>,
        id: &str,
        name: &str,
        model: &str,
    ) -> zbus::Result<()>;

    /// The receiver `id` went away, or a new browse started.
    #[zbus(signal)]
    async fn peer_lost(emitter: &SignalEmitter<'_>, id: &str) -> zbus::Result<()>;

    /// The receiver accepted transfer `id`: the upload starts.
    #[zbus(signal)]
    async fn send_accepted(emitter: &SignalEmitter<'_>, id: u64) -> zbus::Result<()>;

    /// Transfer `id` uploaded `sent` bytes out of `total`, a few times a
    /// second at most, and once all are sent.
    #[zbus(signal)]
    async fn send_progress(
        emitter: &SignalEmitter<'_>,
        id: u64,
        sent: u64,
        total: u64,
    ) -> zbus::Result<()>;

    /// The receiver declined transfer `id`, or did not answer in time.
    #[zbus(signal)]
    async fn send_declined(emitter: &SignalEmitter<'_>, id: u64) -> zbus::Result<()>;

    /// Transfer `id` reached the receiver.
    #[zbus(signal)]
    async fn send_done(emitter: &SignalEmitter<'_>, id: u64) -> zbus::Result<()>;

    /// Transfer `id` failed or was cancelled.
    #[zbus(signal)]
    async fn send_failed(emitter: &SignalEmitter<'_>, id: u64, reason: &str) -> zbus::Result<()>;

    /// The daemon's version.
    #[zbus(property)]
    fn version(&self) -> &str {
        env!("CARGO_PKG_VERSION")
    }

    /// `off`, `starting`, `visible` or `stopping` (giving the radio back).
    #[zbus(property)]
    fn state(&self) -> &str {
        let airdrop = self.visibility.state();
        if airdrop == visibility::State::Off && self.quick_share.visible_until().is_some() {
            return visibility::State::Visible.as_str();
        }
        airdrop.as_str()
    }

    /// When visibility ends, in seconds since the Unix epoch. 0 when off,
    /// or when visible until `Stop`.
    #[zbus(property)]
    fn visible_until(&self) -> u64 {
        if self.visibility.state() == visibility::State::Visible {
            return self.visibility.visible_until();
        }
        self.quick_share.visible_until().unwrap_or(0)
    }

    /// The `ask-before-receiving` setting: false when requests are accepted
    /// without asking while visible for 10 minutes or less.
    #[zbus(property)]
    fn ask_before_receiving(&self) -> bool {
        crate::settings::asks_before_receiving()
    }

    /// Whether requests are accepted without asking now.
    #[zbus(property)]
    fn accepts_without_asking(&self) -> bool {
        self.visibility.accepts_without_asking() || self.quick_share.accepts_without_asking()
    }

    /// Whether browsing is starting or running.
    #[zbus(property)]
    fn browsing(&self) -> bool {
        self.browsing.active() || self.quick_share.browsing()
    }

    /// Whether the daemon holds the radio, or is taking it: visible,
    /// browsing or sending. False once Wi-Fi is back.
    #[zbus(property)]
    fn busy(&self) -> bool {
        *self.radio.busy().borrow()
    }

    /// Whether a transfer is under way: sending, from the call to its
    /// outcome, or receiving a request that was accepted.
    #[zbus(property)]
    fn transferring(&self) -> bool {
        self.transfers.any()
    }

    /// Whether visibility can work now, with AirDrop or Quick Share:
    /// `ready`, or what stops AirDrop, such as `no-card` or `unavailable`
    /// (owlyd can't be reached), or `turned-off`.
    #[zbus(property, name = "Compatibility")]
    fn compatibility_state(&self) -> &str {
        if self.quick_share.ready() {
            compat::State::Ready.as_str()
        } else if self.nothing_on() {
            compat::State::TurnedOff.as_str()
        } else {
            self.compatibility.report().state.as_str()
        }
    }

    /// Why visibility can't work now, in one sentence. Empty when ready.
    #[zbus(property)]
    fn compatibility_reason(&self) -> String {
        if self.quick_share.ready() {
            String::new()
        } else if self.nothing_on() {
            gettext(TURNED_OFF)
        } else {
            self.compatibility.report().reason
        }
    }

    /// Where AirDrop stands: `off` in the settings, `ready`, or what stops
    /// it, in the words of `Compatibility`.
    #[zbus(property, name = "AirDrop")]
    fn air_drop(&self) -> &str {
        if crate::settings::airdrop() {
            self.compatibility.report().state.as_str()
        } else {
            "off"
        }
    }

    /// Where Quick Share stands: `ready`, `off` in the settings, or
    /// `missing`, when rquickshare's service isn't installed.
    #[zbus(property, name = "QuickShare")]
    fn quick_share_state(&self) -> &str {
        self.quick_share.state().as_str()
    }

    /// Whether becoming visible turns off the Wi-Fi connection that is up.
    /// Only AirDrop does.
    #[zbus(property)]
    fn turns_wifi_off(&self) -> bool {
        self.tries_airdrop() && self.compatibility.report().turns_wifi_off
    }

    /// Where Bluetooth stands for browsing and sending: `ready`, `off`
    /// (turned on while needed, and off again afterwards), `blocked` (by a
    /// switch or a key) or `missing` (no adapter, or BlueZ isn't running).
    /// `ready` too when Quick Share can be used, which works without.
    #[zbus(property, name = "Bluetooth")]
    fn bluetooth_state(&self) -> &str {
        use crate::bluetooth::State;
        match self.bluetooth.state() {
            State::Blocked | State::Stopped | State::Missing if self.quick_share.ready() => {
                State::Ready.as_str()
            }
            state => state.as_str(),
        }
    }

    /// The Wi-Fi card owly uses, from owlyd's report: `interface`,
    /// `driver`, `device` (USB or PCI id), `status` (`tested`...) and
    /// `mode` (`shared`, `exclusive`, `active-monitor`, `concurrent`) as strings,
    /// `channel` (`u`) and `channels` (`au`, the AirDrop channels it can
    /// transmit on). Keys owlyd doesn't report are left out.
    #[zbus(property)]
    fn card(&self) -> HashMap<String, OwnedValue> {
        let card = self.compatibility.report().card;
        let mut map = HashMap::new();
        let mut put = |key: &str, value: Value<'_>| {
            if let Ok(value) = OwnedValue::try_from(value) {
                map.insert(key.to_owned(), value);
            }
        };
        for (key, text) in [
            ("interface", card.interface),
            ("driver", card.driver),
            ("device", card.device),
            ("status", card.status),
            ("mode", card.mode),
        ] {
            if !text.is_empty() {
                put(key, Value::from(text));
            }
        }
        if card.channel != 0 {
            put("channel", Value::from(card.channel));
        }
        if !card.channels.is_empty() {
            put("channels", Value::from(card.channels));
        }
        map
    }

    /// The daemon's sandbox: `full`; `reduced`, where the system refuses
    /// user namespaces and the files are not hidden from the daemon; or
    /// `none`, when it was not started by its unit.
    #[zbus(property)]
    fn sandbox(&self) -> &str {
        crate::sandbox::Sandbox::current().as_str()
    }

    /// The folder received files go to.
    #[zbus(property)]
    fn receive_folder(&self) -> String {
        self.folder.path.to_string_lossy().into_owned()
    }

    /// The `receive-folder` setting the folder in use comes from. When the
    /// setting differs, the new folder waits for the daemon to be idle.
    #[zbus(property)]
    fn receive_folder_setting(&self) -> String {
        self.folder.setting.clone()
    }

    /// Why the folder set in the settings is not used, and received files
    /// go to the default folder instead, in one sentence, for example
    /// "/home/me/.ssh is in a hidden folder." Empty when it is used.
    #[zbus(property)]
    fn receive_folder_problem(&self) -> String {
        self.folder.problem.clone().unwrap_or_default()
    }
}

/// Emits `PropertiesChanged` for the properties that follow visibility,
/// the settings, browsing, compatibility and Bluetooth.
pub async fn emit_changes(emitter: &SignalEmitter<'_>, daemon: &Daemon) {
    let _ = daemon.state_changed(emitter).await;
    let _ = daemon.visible_until_changed(emitter).await;
    let _ = daemon.ask_before_receiving_changed(emitter).await;
    let _ = daemon.accepts_without_asking_changed(emitter).await;
    let _ = daemon.browsing_changed(emitter).await;
    let _ = daemon.busy_changed(emitter).await;
    let _ = daemon.transferring_changed(emitter).await;
    let _ = daemon.compatibility_changed(emitter).await;
    let _ = daemon.compatibility_reason_changed(emitter).await;
    let _ = daemon.air_drop_changed(emitter).await;
    let _ = daemon.quick_share_changed(emitter).await;
    let _ = daemon.turns_wifi_off_changed(emitter).await;
    let _ = daemon.card_changed(emitter).await;
    let _ = daemon.bluetooth_changed(emitter).await;
}

/// What the daemon announces with a signal.
pub enum Signal {
    Receive(Notice),
    Browse(browse::Notice),
    Send(send::Notice),
}

impl From<send::Notice> for Signal {
    fn from(n: send::Notice) -> Self {
        Signal::Send(n)
    }
}

impl From<Notice> for Signal {
    fn from(n: Notice) -> Self {
        Signal::Receive(n)
    }
}

impl From<browse::Notice> for Signal {
    fn from(n: browse::Notice) -> Self {
        Signal::Browse(n)
    }
}

/// Emits the signal for a notice.
pub async fn emit(emitter: &SignalEmitter<'_>, signal: Signal) -> zbus::Result<()> {
    match signal {
        Signal::Receive(Notice::Incoming(i)) => {
            Daemon::incoming_request(
                emitter,
                i.id,
                &i.sender,
                &i.model,
                i.files,
                i.urls,
                i.thumbnail,
            )
            .await
        }
        Signal::Receive(Notice::Accepted(i)) => {
            Daemon::request_accepted(emitter, i.id, &i.sender, &i.model, i.files, i.urls).await
        }
        Signal::Receive(Notice::Withdrawn { id }) => Daemon::request_withdrawn(emitter, id).await,
        Signal::Receive(Notice::Done { id, paths }) => {
            Daemon::transfer_done(emitter, id, paths).await
        }
        Signal::Receive(Notice::Urls { id, urls }) => {
            Daemon::urls_received(emitter, id, urls).await
        }
        Signal::Receive(Notice::Failed { id, reason }) => {
            Daemon::transfer_failed(emitter, id, &reason).await
        }
        Signal::Browse(browse::Notice::Found { id, name, model }) => {
            Daemon::peer_found(emitter, &id, &name, &model).await
        }
        Signal::Browse(browse::Notice::Lost { id }) => Daemon::peer_lost(emitter, &id).await,
        Signal::Send(send::Notice::Accepted { id }) => Daemon::send_accepted(emitter, id).await,
        Signal::Send(send::Notice::Progress { id, sent, total }) => {
            Daemon::send_progress(emitter, id, sent, total).await
        }
        Signal::Send(send::Notice::Declined { id }) => Daemon::send_declined(emitter, id).await,
        Signal::Send(send::Notice::Done { id }) => Daemon::send_done(emitter, id).await,
        Signal::Send(send::Notice::Failed { id, reason }) => {
            Daemon::send_failed(emitter, id, &reason).await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::object_server::Interface;

    #[test]
    fn interface_name_matches_identifiers() {
        assert_eq!(Daemon::name().as_str(), tuxdrop_common::DBUS_INTERFACE);
    }

    #[test]
    fn error_names_match_identifiers() {
        use zbus::DBusError;
        assert_eq!(
            Error::Busy(String::new()).name().as_str(),
            format!("{}.Error.Busy", tuxdrop_common::APP_ID)
        );
    }
}
