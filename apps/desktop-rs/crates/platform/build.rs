use std::fmt::Write as _;
use std::path::PathBuf;

const LEGAL: &str = "../../../../packages/shared/src/legal/index.ts";

/// The `key: "value"` lines of one exported object, comments skipped.
fn object<'a>(text: &'a str, name: &str) -> Vec<(&'a str, String)> {
    let start = text
        .find(&format!("export const {name} = {{"))
        .unwrap_or_else(|| panic!("legal/index.ts declares {name}"));
    let body = &text[start..];
    let body = &body[..body.find('}').expect("the object closes")];

    body.lines()
        .skip(1)
        .filter_map(|line| {
            let (key, value) = line.trim().trim_end_matches(',').split_once(": ")?;
            let value: String = serde_json::from_str(value).ok()?;

            Some((key, value))
        })
        .collect()
}

fn value(entries: &[(&str, String)], key: &str) -> String {
    entries
        .iter()
        .find(|(held, _)| *held == key)
        .map(|(_, value)| value.clone())
        .unwrap_or_else(|| panic!("legal/index.ts names {key}"))
}

// The platform's addresses and the support contact only exist in TypeScript, in `packages/shared`.
fn main() {
    let manifest =
        PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"));
    let path = manifest.join(LEGAL);
    println!("cargo::rerun-if-changed={}", path.display());

    let text = std::fs::read_to_string(&path).expect("legal/index.ts is readable");
    let origins = object(&text, "PUPITRE_ORIGINS");
    let contacts = object(&text, "LEGAL_CONTACTS");
    let mut out = String::new();

    for (name, key) in [
        ("ORIGIN_SITE", "site"),
        ("ORIGIN_APP", "app"),
        ("ORIGIN_DEV_TUNNEL", "devTunnel"),
        ("ORIGIN_DEV_CONSOLE", "devConsole"),
    ] {
        let _ = writeln!(out, "pub const {name}: &str = {:?};", value(&origins, key));
    }

    let _ = writeln!(
        out,
        "pub const SUPPORT_CONTACT: &str = {:?};",
        value(&contacts, "support")
    );

    let target =
        PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets OUT_DIR")).join("shared.rs");

    std::fs::write(target, out).expect("OUT_DIR is writable");
}
