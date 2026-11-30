//! Generates the identifier constants from `identifiers.env`.

use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::Path;

const KEYS: [&str; 3] = ["APP_ID", "EXTENSION_UUID", "DOWNLOAD_DIR"];

fn main() {
    let manifest_dir = env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is set by cargo");
    let source = Path::new(&manifest_dir).join("../identifiers.env");
    println!("cargo::rerun-if-changed={}", source.display());

    let text = fs::read_to_string(&source)
        .unwrap_or_else(|err| panic!("cannot read {}: {err}", source.display()));
    let values: HashMap<&str, &str> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.trim(), value.trim()))
        .collect();

    let mut out = String::new();
    for key in KEYS {
        let value = values
            .get(key)
            .unwrap_or_else(|| panic!("{key} is missing from identifiers.env"));
        out.push_str(&format!("pub const {key}: &str = {value:?};\n"));
    }

    // Derived identifiers.
    let app_id = values["APP_ID"];
    out.push_str(&format!(
        "pub const DBUS_INTERFACE: &str = {:?};\n",
        format!("{app_id}.Daemon1")
    ));
    out.push_str(&format!(
        "pub const WINDOW_ID: &str = {:?};\n",
        format!("{app_id}.Send")
    ));
    out.push_str(&format!(
        "pub const OBJECT_PATH: &str = {:?};\n",
        format!("/{}", app_id.replace('.', "/"))
    ));

    // Where the translations are installed, given by Meson through
    // build-aux/cargo-build.sh. A plain `cargo build` uses the system's.
    println!("cargo::rerun-if-env-changed=TUXDROP_LOCALEDIR");
    let localedir = env::var("TUXDROP_LOCALEDIR").unwrap_or_else(|_| "/usr/share/locale".into());
    println!("cargo::rustc-env=TUXDROP_LOCALEDIR={localedir}");

    let dest = Path::new(&env::var("OUT_DIR").expect("OUT_DIR is set by cargo")).join("ids.rs");
    fs::write(dest, out).expect("cannot write ids.rs");
}
