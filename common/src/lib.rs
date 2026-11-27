//! Identifiers shared by the OwlyPost components.
//!
//! The values come from `identifiers.env` at the root of the repository.

include!(concat!(env!("OUT_DIR"), "/ids.rs"));

/// Well-known name of the session daemon on the session bus.
pub const DBUS_NAME: &str = APP_ID;

/// Object path matching a D-Bus name: `a.b.C` becomes `/a/b/C`.
pub fn object_path(name: &str) -> String {
    format!("/{}", name.replace('.', "/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn object_path_replaces_dots() {
        assert_eq!(object_path("org.example.App"), "/org/example/App");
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
