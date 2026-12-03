//! Which sandbox the daemon runs in, as its unit says through
//! `TUXDROP_SANDBOX`. The full sandbox needs a user namespace; where the
//! system refuses them, `tuxdrop-generator` leaves out the part that needs
//! one: see docs/security-model.md.

/// The variable the unit's `isolation.conf` drop-in sets.
const ENV: &str = "TUXDROP_SANDBOX";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sandbox {
    /// Files hidden, but for the state directory and the receive folder.
    Full,
    /// No user namespace: the files are not hidden, and the receive folder
    /// is written in place.
    Reduced,
    /// Not started by its unit, as when run by hand.
    None,
}

impl Sandbox {
    pub fn current() -> Self {
        Self::parse(std::env::var(ENV).ok().as_deref())
    }

    fn parse(value: Option<&str>) -> Self {
        match value {
            Some("full") => Self::Full,
            Some("reduced") => Self::Reduced,
            _ => Self::None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Reduced => "reduced",
            Self::None => "none",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_unit_value() {
        assert_eq!(Sandbox::parse(Some("full")), Sandbox::Full);
        assert_eq!(Sandbox::parse(Some("reduced")), Sandbox::Reduced);
        assert_eq!(Sandbox::parse(Some("")), Sandbox::None);
        assert_eq!(Sandbox::parse(None), Sandbox::None);
    }
}
