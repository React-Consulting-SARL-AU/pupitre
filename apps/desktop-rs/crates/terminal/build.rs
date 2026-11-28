//! Reads the ANSI palette from `packages/design` so no colour is copied by hand into Rust.

use std::fmt::Write as _;
use std::path::PathBuf;

const ANSI: &str = "../../../../packages/design/src/ansi.ts";
const NAMES: [&str; 16] = [
    "black",
    "red",
    "green",
    "yellow",
    "blue",
    "magenta",
    "cyan",
    "white",
    "brightBlack",
    "brightRed",
    "brightGreen",
    "brightYellow",
    "brightBlue",
    "brightMagenta",
    "brightCyan",
    "brightWhite",
];

fn palette(source: &str, name: &str) -> Vec<u32> {
    let start = source
        .find(&format!("export const {name}"))
        .unwrap_or_else(|| panic!("ansi.ts declares no {name}"));
    let body = &source[start..];
    let body = &body[..body.find('}').unwrap_or(body.len())];

    NAMES
        .iter()
        .map(|colour| {
            let key = format!("{colour}: \"#");
            let at = body
                .find(&key)
                .unwrap_or_else(|| panic!("{name} has no {colour}"))
                + key.len();

            u32::from_str_radix(&body[at..at + 6], 16)
                .unwrap_or_else(|error| panic!("{name}.{colour}: {error}"))
        })
        .collect()
}

fn main() {
    let here =
        PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets the manifest dir"));
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets the out dir"));
    let path = here.join(ANSI);
    let source = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let mut generated = String::new();

    for name in ["ANSI_LIGHT", "ANSI_DARK"] {
        let colours: Vec<String> = palette(&source, name)
            .iter()
            .map(|colour| format!("0x{colour:06x}"))
            .collect();

        let _ = writeln!(
            generated,
            "pub const {name}: [u32; 16] = [{}];",
            colours.join(", ")
        );
    }

    std::fs::write(out.join("ansi.rs"), generated).expect("OUT_DIR is writable");
    println!("cargo:rerun-if-changed={}", path.display());
}
