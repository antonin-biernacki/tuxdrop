//! The TuxDrop window to pick the device to send files to. It is opened
//! with the files, by the Nautilus extension or from the command line, or
//! with `--clipboard` to send what the clipboard holds, and goes through
//! the session daemon.

mod backend;
mod ending;
mod logo;
mod outgoing;
mod picker;
mod steady;

use std::cell::{Cell, RefCell};
use std::ops::ControlFlow;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::{gio, glib};
use tokio::task::JoinHandle;
use tuxdrop_common::WINDOW_ID;
use tuxdrop_common::i18n::gettext;

use crate::ending::{Ending, Sign};
use crate::outgoing::Outgoing;
use crate::picker::{Picker, pill};

/// The windows open, the latest last.
type Pickers = Rc<RefCell<Vec<Rc<Picker>>>>;

/// How long the daemon has to stop browsing once the window is closed.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(2);

/// The application's action that opens a window for the clipboard.
const SEND_CLIPBOARD: &str = "send-clipboard";

fn main() -> glib::ExitCode {
    tuxdrop_common::i18n::init();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .expect("cannot start the tokio runtime");
    let handle = runtime.handle().clone();
    let backends: Rc<RefCell<Vec<JoinHandle<()>>>> = Rc::default();

    let app = adw::Application::builder()
        .application_id(WINDOW_ID)
        .flags(gio::ApplicationFlags::HANDLES_OPEN)
        .build();

    // The logo, for windows whose .desktop file GNOME doesn't match.
    app.connect_startup(|_| {
        gtk::Window::set_default_icon_name(tuxdrop_common::APP_ID);
        // The animated logo of the status pages, which dim their icon.
        let css = gtk::CssProvider::new();
        css.load_from_string(
            "statuspage.logo .icon { color: var(--accent-bg-color); opacity: 1; }",
        );
        if let Some(display) = gtk::gdk::Display::default() {
            gtk::style_context_add_provider_for_display(
                &display,
                &css,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }
    });

    let pickers: Pickers = Rc::default();
    // `--clipboard`, in the first instance: the window opens once it runs.
    let clipboard_asked = Rc::new(Cell::new(false));
    app.add_main_option(
        "clipboard",
        glib::Char::from(0),
        glib::OptionFlags::NONE,
        glib::OptionArg::None,
        &gettext("Send what the clipboard holds"),
        None,
    );
    {
        let asked = clipboard_asked.clone();
        app.connect_handle_local_options(move |app, options| {
            if !options.contains("clipboard") {
                return ControlFlow::Continue(());
            }
            // Another instance runs: it opens the window.
            if app.register(None::<&gio::Cancellable>).is_ok() && app.is_remote() {
                app.activate_action(SEND_CLIPBOARD, None);
                if let Some(bus) = app.dbus_connection() {
                    let _ = bus.flush_sync(None::<&gio::Cancellable>);
                }
                return ControlFlow::Break(glib::ExitCode::SUCCESS);
            }
            asked.set(true);
            ControlFlow::Continue(())
        });
    }
    {
        let (handle, backends, pickers) = (handle.clone(), backends.clone(), pickers.clone());
        let action = gio::SimpleAction::new(SEND_CLIPBOARD, None);
        let weak = app.downgrade();
        action.connect_activate(move |_, _| {
            if let Some(app) = weak.upgrade() {
                send_clipboard(&app, &handle, &backends, &pickers);
            }
        });
        app.add_action(&action);
    }
    {
        let (handle, backends, pickers) = (handle.clone(), backends.clone(), pickers.clone());
        app.connect_open(move |app, files, _hint| {
            open(app, files, &handle, &backends, &pickers);
        });
    }
    {
        let (handle, backends, pickers) = (handle, backends.clone(), pickers.clone());
        app.connect_activate(move |app| {
            if clipboard_asked.take() {
                send_clipboard(app, &handle, &backends, &pickers);
                return;
            }
            if let Some(picker) = pickers.borrow().last() {
                picker.window.present();
                return;
            }
            choose_files(app, handle.clone(), backends.clone(), pickers.clone());
        });
    }

    let code = app.run();
    // Let each backend stop browsing before leaving.
    let pending: Vec<_> = backends.borrow_mut().drain(..).collect();
    runtime.block_on(async {
        for backend in pending {
            let _ = tokio::time::timeout(CLOSE_TIMEOUT, backend).await;
        }
    });
    code
}

/// Opens a window for `files`. A window that is open and not sending takes
/// them instead.
fn open(
    app: &adw::Application,
    files: &[gio::File],
    handle: &tokio::runtime::Handle,
    backends: &Rc<RefCell<Vec<JoinHandle<()>>>>,
    current: &Pickers,
) {
    let paths = match outgoing::local_paths(files) {
        Ok(paths) => paths,
        Err(message) => {
            refuse(app, &message);
            return;
        }
    };
    show(app, Outgoing::Files(paths), handle, backends, current);
}

/// Opens a window for what the clipboard holds, and reads it once the
/// window has the focus.
fn send_clipboard(
    app: &adw::Application,
    handle: &tokio::runtime::Handle,
    backends: &Rc<RefCell<Vec<JoinHandle<()>>>>,
    current: &Pickers,
) {
    let picker = show(app, Outgoing::Reading, handle, backends, current);
    let app = app.clone();
    picker.read_clipboard(move |message| refuse(&app, message));
}

/// Shows a window for `outgoing`. A window that is open and not sending
/// takes it instead; else a new one opens.
fn show(
    app: &adw::Application,
    outgoing: Outgoing,
    handle: &tokio::runtime::Handle,
    backends: &Rc<RefCell<Vec<JoinHandle<()>>>>,
    current: &Pickers,
) -> Rc<Picker> {
    let idle = current
        .borrow()
        .iter()
        .rev()
        .find(|picker| picker.replace(outgoing.clone()))
        .cloned();
    if let Some(picker) = idle {
        picker.window.present();
        return picker;
    }

    let (events_tx, events) = async_channel::unbounded();
    let (commands, commands_rx) = async_channel::unbounded();
    backends
        .borrow_mut()
        .push(handle.spawn(backend::run(events_tx, commands_rx)));
    let picker = Picker::new(app, outgoing, commands);
    let weak = Rc::downgrade(&picker);
    glib::spawn_future_local(async move {
        while let Ok(event) = events.recv().await {
            match weak.upgrade() {
                Some(picker) => picker.handle(event),
                None => break,
            }
        }
    });
    let open = current.clone();
    let this = Rc::downgrade(&picker);
    picker.window.connect_destroy(move |_| {
        if let Some(this) = this.upgrade() {
            open.borrow_mut().retain(|p| !Rc::ptr_eq(p, &this));
        }
    });
    picker.window.present();
    current.borrow_mut().push(picker.clone());
    picker
}

/// Opened without files: asks for them first.
fn choose_files(
    app: &adw::Application,
    handle: tokio::runtime::Handle,
    backends: Rc<RefCell<Vec<JoinHandle<()>>>>,
    current: Pickers,
) {
    let hold = app.hold();
    let dialog = gtk::FileDialog::builder()
        .title(gettext("Choose Files to Send"))
        .accept_label(gettext("Choose"))
        .build();
    let app = app.clone();
    dialog.open_multiple(
        None::<&gtk::Window>,
        None::<&gio::Cancellable>,
        move |result| {
            let _hold = hold;
            let Ok(model) = result else { return };
            let files: Vec<gio::File> = (0..model.n_items())
                .filter_map(|i| model.item(i).and_downcast::<gio::File>())
                .collect();
            if !files.is_empty() {
                open(&app, &files, &handle, &backends, &current);
            }
        },
    );
}

/// Says why nothing can be sent, in a small window of its own.
fn refuse(app: &adw::Application, message: &str) {
    let close = pill(&gettext("Close"));
    close.add_css_class("suggested-action");
    let page = adw::StatusPage::builder()
        .css_classes(["compact", "logo"])
        .title(gettext("Can't Send"))
        .description(glib::markup_escape_text(message))
        .child(&close)
        .build();
    page.set_paintable(Some(&Ending::played_in(&page, Sign::Problem)));
    let content = adw::ToolbarView::new();
    content.add_top_bar(&adw::HeaderBar::new());
    content.set_content(Some(&page));
    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title(gettext("Send with TuxDrop"))
        .default_width(420)
        .default_height(360)
        .content(&content)
        .build();
    let weak = window.downgrade();
    close.connect_clicked(move |_| {
        if let Some(window) = weak.upgrade() {
            window.close();
        }
    });
    window.present();
}
