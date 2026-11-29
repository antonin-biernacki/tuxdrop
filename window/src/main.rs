//! The OwlyPost window to pick the device to send files to. It is opened
//! with the files, by the Nautilus extension or from the command line, and
//! goes through the session daemon.

mod backend;
mod picker;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::{gio, glib};
use owlypost_common::WINDOW_ID;
use tokio::task::JoinHandle;

use crate::picker::Picker;

/// How long the daemon has to stop browsing once the window is closed.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(2);

fn main() -> glib::ExitCode {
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

    let picker: Rc<RefCell<Option<Rc<Picker>>>> = Rc::default();
    {
        let (handle, backends, picker) = (handle.clone(), backends.clone(), picker.clone());
        app.connect_open(move |app, files, _hint| {
            open(app, files, &handle, &backends, &picker);
        });
    }
    {
        let (handle, backends, picker) = (handle, backends.clone(), picker.clone());
        app.connect_activate(move |app| {
            if let Some(picker) = picker.borrow().as_ref() {
                picker.window.present();
                return;
            }
            choose_files(app, handle.clone(), backends.clone(), picker.clone());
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

/// Opens the window for `files`, or brings it to the front if it is open.
fn open(
    app: &adw::Application,
    files: &[gio::File],
    handle: &tokio::runtime::Handle,
    backends: &Rc<RefCell<Vec<JoinHandle<()>>>>,
    current: &Rc<RefCell<Option<Rc<Picker>>>>,
) {
    if let Some(picker) = current.borrow().as_ref() {
        picker.window.present();
        return;
    }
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
        files => format!("{} items", files.len()),
    };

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
    let slot = current.clone();
    picker.window.connect_destroy(move |_| {
        slot.borrow_mut().take();
    });
    picker.window.present();
    *current.borrow_mut() = Some(picker);
}

/// Opened without files: asks for them first.
fn choose_files(
    app: &adw::Application,
    handle: tokio::runtime::Handle,
    backends: Rc<RefCell<Vec<JoinHandle<()>>>>,
    current: Rc<RefCell<Option<Rc<Picker>>>>,
) {
    let hold = app.hold();
    let dialog = gtk::FileDialog::builder()
        .title("Choose Files to Send")
        .accept_label("Choose")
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

/// The paths the daemon wants: local, absolute and in UTF-8.
fn local_paths(files: &[gio::File]) -> Result<Vec<String>, String> {
    files
        .iter()
        .map(|file| {
            let path = file.path().ok_or_else(|| {
                format!(
                    "{} is not on this computer. Only local files can be sent.",
                    file.uri()
                )
            })?;
            path.into_os_string().into_string().map_err(|path| {
                format!("{} has a name that can't be sent.", path.to_string_lossy())
            })
        })
        .collect()
}

/// Says why nothing can be sent, in a small window of its own.
fn refuse(app: &adw::Application, message: &str) {
    let page = adw::StatusPage::builder()
        .icon_name("dialog-warning-symbolic")
        .title("Can't Send")
        .description(glib::markup_escape_text(message))
        .build();
    let content = adw::ToolbarView::new();
    content.add_top_bar(&adw::HeaderBar::new());
    content.set_content(Some(&page));
    adw::ApplicationWindow::builder()
        .application(app)
        .title("Send with OwlyPost")
        .default_width(420)
        .default_height(360)
        .content(&content)
        .build()
        .present();
}
