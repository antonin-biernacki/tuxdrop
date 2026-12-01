//! The TuxDrop window to pick the device to send files to. It is opened
//! with the files, by the Nautilus extension or from the command line, and
//! goes through the session daemon.

mod backend;
mod picker;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::{gio, glib};
use tokio::task::JoinHandle;
use tuxdrop_common::WINDOW_ID;
use tuxdrop_common::i18n::{gettext, ngettext};

use crate::picker::Picker;

/// The windows open, the latest last.
type Pickers = Rc<RefCell<Vec<Rc<Picker>>>>;

/// How long the daemon has to stop browsing once the window is closed.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(2);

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
    app.connect_startup(|_| gtk::Window::set_default_icon_name(tuxdrop_common::APP_ID));

    let pickers: Pickers = Rc::default();
    {
        let (handle, backends, pickers) = (handle.clone(), backends.clone(), pickers.clone());
        app.connect_open(move |app, files, _hint| {
            open(app, files, &handle, &backends, &pickers);
        });
    }
    {
        let (handle, backends, pickers) = (handle, backends.clone(), pickers.clone());
        app.connect_activate(move |app| {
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
    let paths = match local_paths(files) {
        Ok(paths) => paths,
        Err(message) => {
            refuse(app, &message);
            return;
        }
    };
    let subtitle = match files {
        [file] => file
            .basename()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
        files => {
            let n = u32::try_from(files.len()).unwrap_or(u32::MAX);
            ngettext("{n} item", "{n} items", n).replace("{n}", &n.to_string())
        }
    };
    // The open window takes the new files, unless it is sending: then a
    // second window sends them.
    let idle = current
        .borrow()
        .iter()
        .rev()
        .find(|picker| picker.replace_files(paths.clone(), &subtitle))
        .cloned();
    if let Some(picker) = idle {
        picker.window.present();
        return;
    }

    let (events_tx, events) = async_channel::unbounded();
    let (commands, commands_rx) = async_channel::unbounded();
    backends
        .borrow_mut()
        .push(handle.spawn(backend::run(events_tx, commands_rx)));
    let picker = Picker::new(app, paths, &subtitle, commands);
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
    current.borrow_mut().push(picker);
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

/// The paths of the files to send: local, in UTF-8, and not folders, which
/// can't be sent yet. The files are opened when sending.
fn local_paths(files: &[gio::File]) -> Result<Vec<String>, String> {
    if files.len() > tuxdrop_common::client::MAX_FILES {
        return Err(tuxdrop_common::client::too_many(files.len()));
    }
    files
        .iter()
        .map(|file| {
            let path = file.path().ok_or_else(|| {
                gettext("{file} is not on this computer. Only local files can be sent.")
                    .replace("{file}", &file.uri())
            })?;
            if path.is_dir() {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                return Err(gettext(
                    "{name} is a folder. Folders can't be sent yet: send the files in it.",
                )
                .replace("{name}", &name));
            }
            if !path.is_file() {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                return Err(gettext("{name} is not a file.").replace("{name}", &name));
            }
            path.into_os_string().into_string().map_err(|path| {
                gettext("{file} has a name that can't be sent.")
                    .replace("{file}", &path.to_string_lossy())
            })
        })
        .collect()
}

/// Says why nothing can be sent, in a small window of its own.
fn refuse(app: &adw::Application, message: &str) {
    let page = adw::StatusPage::builder()
        .icon_name("dialog-warning-symbolic")
        .title(gettext("Can't Send"))
        .description(glib::markup_escape_text(message))
        .build();
    let content = adw::ToolbarView::new();
    content.add_top_bar(&adw::HeaderBar::new());
    content.set_content(Some(&page));
    adw::ApplicationWindow::builder()
        .application(app)
        .title(gettext("Send with TuxDrop"))
        .default_width(420)
        .default_height(360)
        .content(&content)
        .build()
        .present();
}
