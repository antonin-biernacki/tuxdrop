//! Translations, with gettext. The sources are in English; `po/` holds the
//! other languages, built and installed by Meson.

pub use gettextrs::{gettext, ngettext};

/// The gettext domain, the same for every component.
pub const DOMAIN: &str = "tuxdrop";

/// Where Meson installs the translations, given by `build-aux/cargo-build.sh`.
const LOCALEDIR: &str = env!("TUXDROP_LOCALEDIR");

/// Sets the locale from the environment and loads the translations. To call
/// first in `main`, before any other thread starts.
pub fn init() {
    // SAFETY: setlocale is not thread-safe. This runs at the start of main,
    // before the program starts any thread.
    #[allow(unsafe_code)]
    unsafe {
        gettextrs::setlocale(gettextrs::LocaleCategory::LcAll, "");
    }
    // Without translations, the English texts show: nothing to report.
    let _ = gettextrs::bindtextdomain(DOMAIN, LOCALEDIR);
    let _ = gettextrs::bind_textdomain_codeset(DOMAIN, "UTF-8");
    let _ = gettextrs::textdomain(DOMAIN);
}

/// Marks a constant for translation, without translating it: `gettext` is
/// called where it shows.
pub const fn n_(msgid: &str) -> &str {
    msgid
}
