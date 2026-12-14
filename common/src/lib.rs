//! Identifiers shared by the TuxDrop components.
//!
//! `APP_ID`, `EXTENSION_UUID` and `DOWNLOAD_DIR` come from `identifiers.env` at the root of
//! the repository. `DBUS_INTERFACE` and `OBJECT_PATH` are derived from `APP_ID`.

include!(concat!(env!("OUT_DIR"), "/ids.rs"));

pub mod bluetooth;
pub mod client;
pub mod compat;
pub mod i18n;
pub mod share;
pub mod text;
pub mod wifi;

/// Well-known name of the session daemon on the session bus.
pub const DBUS_NAME: &str = APP_ID;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn object_path_matches_app_id() {
        assert_eq!(OBJECT_PATH, format!("/{}", APP_ID.replace('.', "/")));
    }

    #[test]
    fn window_id_is_under_app_id_but_not_the_daemon_name() {
        assert_eq!(WINDOW_ID, format!("{APP_ID}.Send"));
        assert_ne!(WINDOW_ID, DBUS_NAME);
    }

    #[test]
    fn interface_is_versioned_under_app_id() {
        assert_eq!(DBUS_INTERFACE, format!("{APP_ID}.Daemon1"));
    }

    #[test]
    fn app_id_is_a_valid_dbus_name() {
        let elements: Vec<&str> = APP_ID.split('.').collect();
        assert!(elements.len() >= 2);
        for element in elements {
            assert!(!element.is_empty());
            assert!(!element.starts_with(|c: char| c.is_ascii_digit()));
            assert!(
                element
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_')
            );
        }
    }
}
