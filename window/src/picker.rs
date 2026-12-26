//! The window: the devices nearby, to pick the one to send to, then the
//! transfer until its outcome.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use async_channel::Sender;
use gtk::{gio, glib};
use tuxdrop_common::client::{CHECK_DEVICE, Kind};
use tuxdrop_common::compat::Blocker;
use tuxdrop_common::i18n::{gettext, n_};

use crate::backend::{Command, Event, Peer};
use crate::ending::{Ending, Sign};
use crate::logo::Logo;
use crate::outgoing::Outgoing;
use crate::steady::steady;

/// When to remind what the device needs, if none answered.
const HINT_AFTER: Duration = Duration::from_secs(10);

/// In English: translated where it shows.
const LOOKING: &str = n_("Looking for nearby devices. Keep the device unlocked and close by.");

/// Where the window is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Picking,
    /// Sent, waiting for the receiver to accept.
    Waiting,
    /// Accepted, uploading.
    Sending,
    /// The transfer ended, or the radio can't be used.
    Ended,
}

pub struct Picker {
    pub window: adw::ApplicationWindow,
    stack: gtk::Stack,
    searching: adw::StatusPage,
    list: gtk::ListBox,
    /// Each device's row, and the icon in it.
    rows: RefCell<HashMap<String, (adw::ActionRow, gtk::Image)>>,
    problem: adw::StatusPage,
    help: gtk::Button,
    retry: gtk::Button,
    help_url: RefCell<Option<String>>,
    transfer: adw::StatusPage,
    /// Once it accepted: the bar, and under it how far it is.
    bar: gtk::ProgressBar,
    sent: gtk::Label,
    progress: gtk::Box,
    cancel: gtk::Button,
    outcome: adw::StatusPage,
    outcome_box: gtk::Box,
    again: gtk::Button,
    close: gtk::Button,
    /// Holds the card that shows what is sent.
    card: gtk::ListBox,
    /// Shows the card, or not.
    top: gtk::Revealer,
    /// What to send.
    outgoing: RefCell<Outgoing>,
    commands: Sender<Command>,
    stage: Cell<Stage>,
    /// The receiver's name, ready to show.
    receiver: RefCell<String>,
    cancelling: Cell<bool>,
    /// Set once the user agreed to cancel the transfer by closing.
    closing: Cell<bool>,
    /// Counts the searches, so that the hint of an earlier one is ignored.
    search: Cell<u32>,
}

/// A computer and a phone, for a device of an unknown kind.
static DEVICE: std::sync::LazyLock<String> =
    std::sync::LazyLock::new(|| format!("{}-device-symbolic", tuxdrop_common::APP_ID));

impl Picker {
    pub fn new(
        app: &adw::Application,
        outgoing: Outgoing,
        commands: Sender<Command>,
    ) -> Rc<Picker> {
        let searching = adw::StatusPage::builder()
            .css_classes(["compact", "logo"])
            .title(gettext("Looking for Devices"))
            .description(gettext(LOOKING))
            .build();
        searching.set_paintable(Some(&Logo::animated_in(&searching)));

        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["boxed-list"])
            .build();
        let more = gtk::Box::builder()
            .spacing(8)
            .halign(gtk::Align::Center)
            .build();
        let looking = gtk::Image::builder()
            .pixel_size(16)
            .css_classes(["accent"])
            .build();
        looking.set_paintable(Some(&Logo::animated_in(&looking)));
        more.append(&looking);
        more.append(
            &gtk::Label::builder()
                .label(gettext("Looking for more devices"))
                .css_classes(["dim-label"])
                .build(),
        );
        let column = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(18)
            .margin_top(24)
            .margin_bottom(24)
            .margin_start(12)
            .margin_end(12)
            .build();
        column.append(
            &gtk::Label::builder()
                .label(gettext("Choose a Device"))
                .halign(gtk::Align::Start)
                .css_classes(["heading"])
                .build(),
        );
        column.append(&list);
        column.append(&more);
        let clamp = adw::Clamp::builder()
            .maximum_size(480)
            .child(&column)
            .build();
        let scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&clamp)
            .build();

        let retry = pill(&gettext("Try Again"));
        retry.add_css_class("suggested-action");
        let help = pill(&gettext("Help"));
        let problem_box = column_of(&[retry.clone().upcast(), help.clone().upcast()]);
        let problem = adw::StatusPage::builder()
            .css_classes(["compact", "logo"])
            .title(gettext("Can't Send"))
            .child(&problem_box)
            .build();

        let cancel = pill(&gettext("Cancel"));
        let bar = gtk::ProgressBar::builder()
            .width_request(240)
            .halign(gtk::Align::Center)
            .build();
        let sent = gtk::Label::builder().css_classes(["body"]).build();
        // Closer to each other than to the button.
        let progress = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .visible(false)
            .build();
        progress.append(&bar);
        progress.append(&sent);
        let transfer_box = column_of(&[progress.clone().upcast(), cancel.clone().upcast()]);
        let transfer = adw::StatusPage::builder()
            .css_classes(["compact", "logo"])
            .child(&transfer_box)
            .build();
        transfer.set_paintable(Some(&Logo::animated_in(&transfer)));

        let again = pill(&gettext("Choose a Device"));
        let close = pill(&gettext("Close"));
        let outcome_box = column_of(&[again.clone().upcast(), close.clone().upcast()]);
        let outcome = adw::StatusPage::builder()
            .css_classes(["compact", "logo"])
            .child(&outcome_box)
            .build();

        let stack = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .build();
        stack.add_named(&steady(&searching), Some("searching"));
        stack.add_named(&scrolled, Some("list"));
        stack.add_named(&steady(&problem), Some("problem"));
        stack.add_named(&steady(&transfer), Some("transfer"));
        stack.add_named(&steady(&outcome), Some("outcome"));

        // What is sent, above the devices, so that it is seen before one is
        // chosen. It goes away once one is.
        let card = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["boxed-list"])
            .build();
        card.append(&outgoing.row());
        let top = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .margin_top(24)
            .margin_start(12)
            .margin_end(12)
            .build();
        top.append(
            &gtk::Label::builder()
                .label(gettext("To Send"))
                .halign(gtk::Align::Start)
                .css_classes(["heading"])
                .build(),
        );
        top.append(&card);
        let top = gtk::Revealer::builder()
            .transition_type(gtk::RevealerTransitionType::SlideDown)
            .transition_duration(stack.transition_duration())
            .reveal_child(true)
            .child(&adw::Clamp::builder().maximum_size(480).child(&top).build())
            .build();
        let revealer = top.clone();
        stack.connect_visible_child_name_notify(move |stack| {
            match stack.visible_child_name().as_deref() {
                Some("transfer" | "outcome") => revealer.set_reveal_child(false),
                // As on the page before, so that the logo doesn't move.
                Some("problem") => {}
                _ => revealer.set_reveal_child(true),
            }
        });
        stack.set_vexpand(true);
        let body = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();
        body.append(&top);
        body.append(&stack);

        let header = adw::HeaderBar::new();
        let content = adw::ToolbarView::new();
        content.add_top_bar(&header);
        content.set_content(Some(&body));

        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title(gettext("Send with TuxDrop"))
            .default_width(420)
            .default_height(520)
            .content(&content)
            .build();

        let picker = Rc::new(Picker {
            window,
            stack,
            searching,
            list,
            rows: RefCell::default(),
            problem,
            help,
            retry,
            help_url: RefCell::default(),
            transfer,
            bar,
            sent,
            progress,
            cancel,
            outcome,
            outcome_box,
            again,
            close,
            card,
            top,
            outgoing: RefCell::new(outgoing),
            commands,
            stage: Cell::new(Stage::Picking),
            receiver: RefCell::default(),
            cancelling: Cell::new(false),
            closing: Cell::new(false),
            search: Cell::new(0),
        });

        let weak = Rc::downgrade(&picker);
        picker.help.connect_clicked(move |_| {
            if let Some(picker) = weak.upgrade() {
                picker.open_help();
            }
        });
        let weak = Rc::downgrade(&picker);
        picker.retry.connect_clicked(move |_| {
            if let Some(picker) = weak.upgrade() {
                picker.retry();
            }
        });
        let weak = Rc::downgrade(&picker);
        picker.cancel.connect_clicked(move |_| {
            if let Some(picker) = weak.upgrade() {
                picker.cancel_transfer();
            }
        });
        let weak = Rc::downgrade(&picker);
        picker.again.connect_clicked(move |_| {
            if let Some(picker) = weak.upgrade() {
                picker.pick_again();
            }
        });
        let weak = picker.window.downgrade();
        picker.close.connect_clicked(move |_| {
            if let Some(window) = weak.upgrade() {
                window.close();
            }
        });
        let weak = Rc::downgrade(&picker);
        picker
            .window
            .connect_close_request(move |_| match weak.upgrade() {
                Some(picker) => picker.close_request(),
                None => glib::Propagation::Proceed,
            });
        picker.remind_later();
        picker
    }

    pub fn handle(self: &Rc<Self>, event: Event) {
        match event {
            Event::Found(peer) => self.found(peer),
            Event::Lost(id) => self.lost(&id),
            Event::Blocked(blocker) => self.blocked(&blocker),
            Event::TurnsWifiOff => self.confirm_wifi(),
            Event::LeaveWifi { receiver } => self.ask_leave_wifi(receiver),
            Event::Failed(message) => self.show_problem(&message, None),
            // Already shown when the receiver was clicked.
            Event::Waiting => {}
            Event::Accepted => {
                if self.stage.get() != Stage::Waiting {
                    return;
                }
                self.stage.set(Stage::Sending);
                self.transfer.set_title(
                    &gettext("Sending to {name}").replace("{name}", &self.receiver.borrow()),
                );
                self.bar.set_fraction(0.0);
                self.sent.set_label("");
                self.progress.set_visible(true);
                // A cancel asked meanwhile is still under way.
                if !self.cancelling.get() {
                    self.transfer.set_description(None);
                }
            }
            Event::Progress { sent, total } => {
                if self.stage.get() != Stage::Sending || total == 0 {
                    return;
                }
                #[allow(clippy::cast_precision_loss)]
                self.bar
                    .set_fraction((sent.min(total) as f64) / (total as f64));
                // The percent in bold, the sizes after it.
                let [before, percent, after] = tuxdrop_common::text::progress_parts(sent, total);
                self.sent.set_markup(&format!(
                    "{}<b>{}</b>{}",
                    glib::markup_escape_text(&before),
                    glib::markup_escape_text(&percent),
                    glib::markup_escape_text(&after),
                ));
            }
            Event::Declined => {
                let name = self.receiver.borrow().clone();
                self.show_outcome(
                    Sign::Declined,
                    &gettext("Declined"),
                    &gettext("{name} declined, or didn't answer in time.").replace("{name}", &name),
                );
            }
            Event::Done => {
                self.show_sent();
            }
            Event::NotSent(reason) => {
                if self.cancelling.get() {
                    self.show_outcome(Sign::Cancelled, &gettext("Cancelled"), "");
                } else {
                    self.show_outcome(Sign::Problem, &gettext("Not Sent"), &reason);
                }
            }
        }
    }

    fn found(self: &Rc<Self>, peer: Peer) {
        if let Some((row, image)) = self.rows.borrow().get(&peer.id) {
            row.set_title(&peer.name);
            image.set_icon_name(Some(icon(peer.kind)));
            return;
        }
        let row = adw::ActionRow::builder()
            .title(&peer.name)
            .use_markup(false)
            .activatable(true)
            .build();
        let image = gtk::Image::from_icon_name(icon(peer.kind));
        row.add_prefix(&image);
        row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
        let weak = Rc::downgrade(self);
        let id = peer.id.clone();
        row.connect_activated(move |row| {
            if let Some(picker) = weak.upgrade() {
                picker.send(&id, &row.title());
            }
        });
        self.list.append(&row);
        self.rows.borrow_mut().insert(peer.id, (row, image));
        if self.stack.visible_child_name().as_deref() == Some("searching") {
            self.stack.set_visible_child_name("list");
        }
    }

    fn lost(&self, id: &str) {
        let Some((row, _)) = self.rows.borrow_mut().remove(id) else {
            return;
        };
        self.list.remove(&row);
        if self.rows.borrow().is_empty()
            && self.stack.visible_child_name().as_deref() == Some("list")
        {
            self.stack.set_visible_child_name("searching");
        }
    }

    fn send(&self, id: &str, name: &str) {
        if self.stage.get() != Stage::Picking || !self.outgoing.borrow().ready() {
            return;
        }
        self.stage.set(Stage::Waiting);
        self.cancelling.set(false);
        *self.receiver.borrow_mut() = name.to_owned();
        let _ = self.commands.try_send(Command::Send {
            what: self.outgoing.borrow().clone(),
            receiver: id.to_owned(),
            leave_wifi: None,
        });
        self.transfer
            .set_title(&gettext("Waiting for {name}").replace("{name}", name));
        self.transfer
            .set_description(Some(&gettext("The device has to accept the files.")));
        self.progress.set_visible(false);
        self.cancel.set_sensitive(true);
        self.stack.set_visible_child_name("transfer");
    }

    /// Reads the clipboard once the window has the focus, and shows what it
    /// holds. `refused` is called with why, when there is nothing to send.
    pub fn read_clipboard(self: &Rc<Self>, refused: impl Fn(&str) + 'static) {
        let refused = Rc::new(refused);
        let read = {
            let weak = Rc::downgrade(self);
            move || {
                let (weak, refused) = (weak.clone(), refused.clone());
                glib::spawn_future_local(async move {
                    let Some(picker) = weak.upgrade() else { return };
                    let clipboard = picker.window.clipboard();
                    match Outgoing::from_clipboard(&clipboard).await {
                        Ok(outgoing) => {
                            picker.replace(outgoing);
                        }
                        Err(message) => {
                            picker.window.close();
                            refused(&message);
                        }
                    }
                });
            }
        };
        if self.window.is_active() {
            read();
            return;
        }
        // Once only: the focus comes and goes.
        let handler: Rc<RefCell<Option<glib::SignalHandlerId>>> = Rc::default();
        let id = {
            let handler = handler.clone();
            self.window.connect_is_active_notify(move |window| {
                if window.is_active()
                    && let Some(id) = handler.borrow_mut().take()
                {
                    window.disconnect(id);
                    read();
                }
            })
        };
        *handler.borrow_mut() = Some(id);
    }

    /// Takes something else to send, given while the window is open.
    /// False during a transfer, which keeps what it sends.
    pub fn replace(&self, outgoing: Outgoing) -> bool {
        if matches!(self.stage.get(), Stage::Waiting | Stage::Sending) {
            return false;
        }
        self.card.remove_all();
        self.card.append(&outgoing.row());
        self.top.set_reveal_child(true);
        *self.outgoing.borrow_mut() = outgoing;
        if self.stack.visible_child_name().as_deref() == Some("outcome") {
            self.pick_again();
        }
        true
    }

    fn cancel_transfer(&self) {
        if !matches!(self.stage.get(), Stage::Waiting | Stage::Sending) {
            return;
        }
        self.cancelling.set(true);
        self.cancel.set_sensitive(false);
        self.transfer
            .set_description(Some(&gettext("Cancelling...")));
        let _ = self.commands.try_send(Command::Cancel);
    }

    /// Back to the list, after a transfer ended. Browsing went on
    /// meanwhile, so the list is up to date.
    fn pick_again(&self) {
        self.stage.set(Stage::Picking);
        let page = if self.rows.borrow().is_empty() {
            "searching"
        } else {
            "list"
        };
        self.stack.set_visible_child_name(page);
    }

    /// Starts again from an empty list, after a failure.
    fn retry(self: &Rc<Self>) {
        for (_, (row, _)) in self.rows.borrow_mut().drain() {
            self.list.remove(&row);
        }
        self.stage.set(Stage::Picking);
        self.searching.set_description(Some(&gettext(LOOKING)));
        self.stack.set_visible_child_name("searching");
        self.remind_later();
        let _ = self.commands.try_send(Command::Retry);
    }

    /// Reminds what the device needs if none answered in a while.
    fn remind_later(self: &Rc<Self>) {
        let search = self.search.get() + 1;
        self.search.set(search);
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(HINT_AFTER, move || {
            if let Some(picker) = weak.upgrade()
                && picker.search.get() == search
            {
                let hint =
                    gettext("No device yet. {check}").replace("{check}", &gettext(CHECK_DEVICE));
                picker.searching.set_description(Some(&hint));
            }
        });
    }

    /// Asks how to send to a device that shares no network, when the card
    /// can't be on two.
    fn ask_leave_wifi(self: &Rc<Self>, receiver: String) {
        if self.stage.get() != Stage::Waiting {
            return;
        }
        let dialog = adw::AlertDialog::new(
            Some(&gettext("Disconnect Wi-Fi to Send Faster?")),
            Some(&gettext(
                "This computer can't be on your Wi-Fi network and on the device's at once. Wi-Fi comes back when the transfer ends. Over Bluetooth, Wi-Fi stays connected, but large files take long.",
            )),
        );
        dialog.add_responses(&[
            ("cancel", &gettext("Cancel")),
            ("bluetooth", &gettext("Use Bluetooth")),
            ("leave", &gettext("Disconnect Wi-Fi")),
        ]);
        dialog.set_default_response(Some("bluetooth"));
        dialog.set_close_response("cancel");
        let weak = Rc::downgrade(self);
        dialog.connect_response(None, move |_, response| {
            let Some(picker) = weak.upgrade() else { return };
            // Cancelled meanwhile.
            if picker.stage.get() != Stage::Waiting {
                return;
            }
            if response == "cancel" {
                picker.show_outcome(Sign::Cancelled, &gettext("Cancelled"), "");
                return;
            }
            let _ = picker.commands.try_send(Command::Send {
                what: picker.outgoing.borrow().clone(),
                receiver: receiver.clone(),
                leave_wifi: Some(response == "leave"),
            });
        });
        dialog.present(Some(&self.window));
    }

    /// Asks before looking for devices turns off Wi-Fi, unless the user
    /// said not to. Cancel closes the window.
    fn confirm_wifi(self: &Rc<Self>) {
        if !tuxdrop_common::wifi::asks() {
            let _ = self.commands.try_send(Command::TurnOffWifi);
            return;
        }
        let dialog = adw::AlertDialog::new(
            Some(&gettext("Turn Off Wi-Fi?")),
            Some(&gettext(tuxdrop_common::wifi::WHILE_SENDING)),
        );
        let dont_ask = gtk::CheckButton::with_label(&gettext("Don't ask again"));
        // Below the text, on the left, as in the Quick Settings dialog.
        dont_ask.set_halign(gtk::Align::Start);
        dialog.set_extra_child(Some(&dont_ask));
        dialog.add_responses(&[
            ("cancel", &gettext("Cancel")),
            ("turn-off", &gettext("Turn Off Wi-Fi")),
        ]);
        dialog.set_response_appearance("turn-off", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("turn-off"));
        dialog.set_close_response("cancel");
        let weak = Rc::downgrade(self);
        dialog.connect_response(None, move |_, response| {
            let Some(picker) = weak.upgrade() else { return };
            if response == "turn-off" {
                if dont_ask.is_active() {
                    tuxdrop_common::wifi::stop_asking();
                }
                let _ = picker.commands.try_send(Command::TurnOffWifi);
            } else {
                picker.window.close();
            }
        });
        dialog.present(Some(&self.window));
    }

    /// Closing during a transfer asks first, since it cancels it.
    fn close_request(self: &Rc<Self>) -> glib::Propagation {
        let running = matches!(self.stage.get(), Stage::Waiting | Stage::Sending);
        if running && !self.closing.get() {
            let dialog = adw::AlertDialog::new(
                Some(&gettext("Cancel Sending?")),
                Some(&gettext("Closing the window stops the transfer.")),
            );
            dialog.add_responses(&[
                ("keep", &gettext("Keep Sending")),
                ("cancel", &gettext("Cancel Sending")),
            ]);
            dialog.set_response_appearance("cancel", adw::ResponseAppearance::Destructive);
            dialog.set_default_response(Some("keep"));
            dialog.set_close_response("keep");
            let weak = Rc::downgrade(self);
            dialog.connect_response(None, move |_, response| {
                if response == "cancel"
                    && let Some(picker) = weak.upgrade()
                {
                    picker.closing.set(true);
                    picker.window.close();
                }
            });
            dialog.present(Some(&self.window));
            return glib::Propagation::Stop;
        }
        // The backend cancels the transfer that runs, and stops browsing.
        let _ = self.commands.try_send(Command::Close);
        glib::Propagation::Proceed
    }

    /// Why nothing was sent.
    fn show_outcome(&self, sign: Sign, title: &str, description: &str) {
        self.outcome
            .set_paintable(Some(&Ending::played_in(&self.outcome, sign)));
        self.outcome.set_title(title);
        self.outcome.set_description(
            (!description.is_empty())
                .then(|| glib::markup_escape_text(description))
                .as_deref(),
        );
        self.again.set_label(&gettext("Choose a Device"));
        self.end(&self.again, &self.close);
    }

    fn show_sent(&self) {
        self.outcome
            .set_paintable(Some(&Ending::played_in(&self.outcome, Sign::Sent)));
        self.outcome
            .set_title(&gettext("Sent to {name}").replace("{name}", &self.receiver.borrow()));
        self.outcome.set_description(None);
        self.again.set_label(&gettext("Send to Another Device"));
        self.end(&self.close, &self.again);
    }

    /// Shows the outcome, with the likeliest button first.
    fn end(&self, first: &gtk::Button, second: &gtk::Button) {
        self.stage.set(Stage::Ended);
        first.add_css_class("suggested-action");
        second.remove_css_class("suggested-action");
        self.outcome_box.reorder_child_after(second, Some(first));
        self.stack.set_visible_child_name("outcome");
    }

    fn blocked(&self, blocker: &Blocker) {
        self.show_problem(&blocker.message(), blocker.help.clone());
    }

    fn show_problem(&self, message: &str, help: Option<String>) {
        self.stage.set(Stage::Ended);
        self.problem
            .set_paintable(Some(&Ending::played_in(&self.problem, Sign::Problem)));
        self.problem
            .set_description(Some(&glib::markup_escape_text(message)));
        self.help.set_visible(help.is_some());
        *self.help_url.borrow_mut() = help;
        self.stack.set_visible_child_name("problem");
    }

    fn open_help(&self) {
        if let Some(url) = self.help_url.borrow().as_deref() {
            gtk::UriLauncher::new(url).launch(
                Some(&self.window),
                None::<&gio::Cancellable>,
                |_| {},
            );
        }
    }
}

fn icon(kind: Kind) -> &'static str {
    match kind {
        Kind::Phone => "phone-symbolic",
        Kind::Tablet => "tablet-symbolic",
        Kind::Computer => "computer-symbolic",
        Kind::Other => DEVICE.as_str(),
    }
}

pub fn pill(label: &str) -> gtk::Button {
    gtk::Button::builder()
        .label(label)
        .halign(gtk::Align::Center)
        .css_classes(["pill"])
        .build()
}

fn column_of(children: &[gtk::Widget]) -> gtk::Box {
    let column = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(18)
        .halign(gtk::Align::Center)
        .build();
    for child in children {
        column.append(child);
    }
    column
}
