//! The window: the devices nearby, to pick the one to send to.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use async_channel::Sender;
use gtk::{gio, glib};
use owlypost_common::client::{CHECK_DEVICE, Kind};
use owlypost_common::compat::Blocker;

use crate::backend::{Command, Event, Peer};

/// When to remind what the device needs, if none answered.
const HINT_AFTER: Duration = Duration::from_secs(10);

const LOOKING: &str = "Looking for nearby devices. Keep the device unlocked and close by.";

pub struct Picker {
    pub window: adw::ApplicationWindow,
    stack: gtk::Stack,
    searching: adw::StatusPage,
    list: gtk::ListBox,
    rows: RefCell<HashMap<String, adw::ActionRow>>,
    problem: adw::StatusPage,
    help: gtk::Button,
    help_url: RefCell<Option<String>>,
    sending: adw::StatusPage,
    /// The files to send, absolute paths.
    files: Vec<String>,
    commands: Sender<Command>,
    sent: Cell<bool>,
}

impl Picker {
    pub fn new(
        app: &adw::Application,
        files: Vec<String>,
        subtitle: &str,
        commands: Sender<Command>,
    ) -> Rc<Picker> {
        let searching = adw::StatusPage::builder()
            .icon_name("send-to-symbolic")
            .title("Looking for Devices")
            .description(LOOKING)
            .child(&spinner())
            .build();

        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["boxed-list"])
            .build();
        let more = gtk::Box::builder()
            .spacing(8)
            .halign(gtk::Align::Center)
            .build();
        more.append(&spinner());
        more.append(
            &gtk::Label::builder()
                .label("Looking for more devices")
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
                .label("Choose a Device")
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

        let help = gtk::Button::builder()
            .label("Help")
            .halign(gtk::Align::Center)
            .css_classes(["pill"])
            .build();
        let problem = adw::StatusPage::builder()
            .icon_name("dialog-warning-symbolic")
            .title("Can't Send")
            .child(&help)
            .build();

        let sending = adw::StatusPage::builder()
            .icon_name("send-to-symbolic")
            .child(&spinner())
            .build();

        let stack = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .build();
        stack.add_named(&searching, Some("searching"));
        stack.add_named(&scrolled, Some("list"));
        stack.add_named(&problem, Some("problem"));
        stack.add_named(&sending, Some("sending"));

        let header = adw::HeaderBar::builder()
            .title_widget(&adw::WindowTitle::new("Send with OwlyPost", subtitle))
            .build();
        let content = adw::ToolbarView::new();
        content.add_top_bar(&header);
        content.set_content(Some(&stack));

        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title("Send with OwlyPost")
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
            help_url: RefCell::default(),
            sending,
            files,
            commands,
            sent: Cell::new(false),
        });

        let weak = Rc::downgrade(&picker);
        picker.help.connect_clicked(move |_| {
            if let Some(picker) = weak.upgrade() {
                picker.open_help();
            }
        });
        let weak = Rc::downgrade(&picker);
        glib::timeout_add_local_once(HINT_AFTER, move || {
            if let Some(picker) = weak.upgrade() {
                picker
                    .searching
                    .set_description(Some(&format!("No device yet. {CHECK_DEVICE}")));
            }
        });
        let commands = picker.commands.clone();
        picker.window.connect_close_request(move |_| {
            let _ = commands.try_send(Command::Close);
            glib::Propagation::Proceed
        });
        picker
    }

    pub fn handle(self: &Rc<Self>, event: Event) {
        match event {
            Event::Found(peer) => self.found(peer),
            Event::Lost(id) => self.lost(&id),
            Event::Blocked(blocker) => self.blocked(&blocker),
            Event::Failed(message) => self.show_problem(&message, None),
            Event::Sending => {}
        }
    }

    fn found(self: &Rc<Self>, peer: Peer) {
        if let Some(row) = self.rows.borrow().get(&peer.id) {
            row.set_title(&peer.name);
            return;
        }
        let row = adw::ActionRow::builder()
            .title(&peer.name)
            .use_markup(false)
            .activatable(true)
            .build();
        row.add_prefix(&gtk::Image::from_icon_name(icon(peer.kind)));
        row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
        let weak = Rc::downgrade(self);
        let id = peer.id.clone();
        row.connect_activated(move |row| {
            if let Some(picker) = weak.upgrade() {
                picker.send(&id, &row.title());
            }
        });
        self.list.append(&row);
        self.rows.borrow_mut().insert(peer.id, row);
        if self.stack.visible_child_name().as_deref() == Some("searching") {
            self.stack.set_visible_child_name("list");
        }
    }

    fn lost(&self, id: &str) {
        let Some(row) = self.rows.borrow_mut().remove(id) else {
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
        if self.sent.replace(true) {
            return;
        }
        let _ = self.commands.try_send(Command::Send {
            files: self.files.clone(),
            receiver: id.to_owned(),
        });
        self.sending.set_title(&format!("Sending to {name}"));
        self.stack.set_visible_child_name("sending");
    }

    fn blocked(&self, blocker: &Blocker) {
        self.show_problem(blocker.reason, blocker.help.clone());
    }

    fn show_problem(&self, message: &str, help: Option<String>) {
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
        Kind::Other => "send-to-symbolic",
    }
}

fn spinner() -> gtk::Spinner {
    gtk::Spinner::builder()
        .spinning(true)
        .halign(gtk::Align::Center)
        .build()
}
