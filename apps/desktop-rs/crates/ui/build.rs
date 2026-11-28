//! Reads `packages/design` (and the desktop app's own notch up) so no token value is copied by hand into Rust.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

const TOKENS: &str = "../../../../packages/design/src/tokens.css";
const DESKTOP: &str = "../../../desktop/src/renderer/src/styles.css";
const FONTS: [(&str, &str, &str); 2] = [
    (
        "../../../../packages/design/src/fonts/jetbrains-mono-latin.woff2",
        "jetbrains-mono.ttf",
        "DATA",
    ),
    (
        "../../../../packages/design/src/fonts/bricolage-grotesque-700-latin.woff2",
        "bricolage-grotesque-700.ttf",
        "DISPLAY",
    ),
];

const LOGOS: &str = "../../../../packages/design/src/logos/index.ts";

type Block = BTreeMap<String, String>;

/// The design package's logo table, `"module": { svg: `…`, monochrome: bool }`, as files the asset source serves.
fn logo_table(index: &str, out: &Path) -> String {
    let folder = out.join("logos");
    let mut table = String::from("pub const LOGOS: &[(&str, &[u8], bool)] = &[\n");
    let mut rest = index;

    std::fs::create_dir_all(&folder).expect("OUT_DIR is writable");

    while let Some(start) = rest.find("\n  \"") {
        let entry = &rest[start + 4..];
        let module = &entry[..entry.find('"').expect("a module id is quoted")];
        let header = entry.lines().next().unwrap_or_default();

        if !header.ends_with("\": {") {
            rest = entry;
            continue;
        }

        let svg_start = entry.find("svg: `").expect("each logo has its markup") + 6;
        let svg_end = svg_start + entry[svg_start..].find('`').expect("the markup ends");
        let svg = &entry[svg_start..svg_end];
        let monochrome = entry[svg_end..]
            .split_once("monochrome: ")
            .is_some_and(|(_, value)| value.starts_with("true"));
        let file = folder.join(format!("{module}.svg"));

        std::fs::write(&file, svg).expect("OUT_DIR is writable");
        let _ = writeln!(
            table,
            "    ({module:?}, include_bytes!({:?}), {monochrome}),",
            file.display().to_string()
        );
        rest = &entry[svg_end..];
    }

    table.push_str("];\n");
    table
}

fn main() {
    let here =
        PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets the manifest dir"));
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets the out dir"));

    let tokens = read(&here.join(TOKENS));
    let desktop = read(&here.join(DESKTOP));

    let mut light = block(&tokens, ":root {");
    let dark = block(&tokens, ":root[data-theme=\"dark\"] {");

    light.extend(block(&desktop, ":root {"));

    let mut generated = String::new();

    palette(&mut generated, &light, &dark);
    shadows(&mut generated, &light, &dark);
    lengths(&mut generated, &light);
    motions(&mut generated, &light);
    families(&mut generated, &light);

    for (source, target, role) in FONTS {
        let path = here.join(source);
        let woff2 =
            std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        let ttf = wuff::decompress_woff2(&woff2)
            .unwrap_or_else(|error| panic!("{}: {error:?}", path.display()));
        let family =
            family_of(&ttf).unwrap_or_else(|| panic!("{} names no family", path.display()));

        let _ = writeln!(
            generated,
            "pub const EMBEDDED_{role}_FAMILY: &str = {family:?};"
        );
        std::fs::write(out.join(target), ttf).expect("OUT_DIR is writable");
        println!("cargo:rerun-if-changed={}", path.display());
    }

    std::fs::write(out.join("tokens.rs"), generated).expect("OUT_DIR is writable");

    let logos = here.join(LOGOS);

    std::fs::write(out.join("logos.rs"), logo_table(&read(&logos), &out))
        .expect("OUT_DIR is writable");

    println!("cargo:rerun-if-changed={}", logos.display());
    println!("cargo:rerun-if-changed={}", here.join(TOKENS).display());
    println!("cargo:rerun-if-changed={}", here.join(DESKTOP).display());
    println!("cargo:rerun-if-changed=build.rs");
}

/// The family the font file itself declares (typographic name first): CSS's `@font-face` alias means nothing to CoreText.
fn family_of(ttf: &[u8]) -> Option<String> {
    let word = |at: usize| Some(u16::from_be_bytes([*ttf.get(at)?, *ttf.get(at + 1)?]) as usize);
    let long = |at: usize| Some(u32::from_be_bytes(ttf.get(at..at + 4)?.try_into().ok()?) as usize);
    let tables = word(4)?;
    let table = (0..tables)
        .map(|index| 12 + 16 * index)
        .find(|record| ttf.get(*record..*record + 4) == Some(b"name"))?;
    let offset = long(table + 8)?;
    let count = word(offset + 2)?;
    let strings = offset + word(offset + 4)?;

    let named = |wanted: usize| {
        (0..count).find_map(|index| {
            let record = offset + 6 + 12 * index;

            if word(record)? != 3 || word(record + 6)? != wanted {
                return None;
            }

            let start = strings + word(record + 10)?;
            let units: Vec<u16> = ttf
                .get(start..start + word(record + 8)?)?
                .chunks(2)
                .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
                .collect();

            String::from_utf16(&units).ok()
        })
    };

    named(16).or_else(|| named(1))
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn block(css: &str, opening: &str) -> Block {
    let start = css
        .find(opening)
        .unwrap_or_else(|| panic!("no `{opening}` block"))
        + opening.len();
    let end = start + css[start..].find('}').expect("an unclosed block");
    let body = strip_comments(&css[start..end]);

    body.split(';')
        .filter_map(|declaration| {
            let (name, value) = declaration.split_once(':')?;
            let name = name.trim().strip_prefix("--")?;
            let value = value.split_whitespace().collect::<Vec<_>>().join(" ");

            Some((name.to_owned(), value))
        })
        .collect()
}

fn strip_comments(css: &str) -> String {
    let mut kept = String::new();
    let mut rest = css;

    while let Some(open) = rest.find("/*") {
        kept.push_str(&rest[..open]);
        rest = rest[open..]
            .find("*/")
            .map_or("", |close| &rest[open + close + 2..]);
    }

    kept.push_str(rest);
    kept
}

fn ident(name: &str) -> String {
    name.replace('-', "_")
}

fn constant(name: &str) -> String {
    ident(name).to_uppercase()
}

fn palette(out: &mut String, light: &Block, dark: &Block) {
    let names: Vec<&String> = light
        .iter()
        .filter(|(_, value)| value.starts_with('#'))
        .map(|(name, _)| name)
        .collect();

    out.push_str("#[derive(Clone, Copy, Debug, PartialEq, Eq)]\npub struct PaletteHex {\n");

    for name in &names {
        let _ = writeln!(out, "    pub {}: u32,", ident(name));
    }

    out.push_str("}\n\n");

    for (constant_name, block) in [("LIGHT_HEX", light), ("DARK_HEX", dark)] {
        let _ = writeln!(out, "pub const {constant_name}: PaletteHex = PaletteHex {{");

        for name in &names {
            let value = block
                .get(*name)
                .unwrap_or_else(|| panic!("{constant_name} lacks --{name}"));
            let hex = value.trim_start_matches('#');

            let _ = writeln!(out, "    {}: 0x{hex},", ident(name));
        }

        out.push_str("};\n\n");
    }

    out.push_str("#[derive(Clone, Copy, Debug, PartialEq)]\npub struct Palette {\n");

    for name in &names {
        let _ = writeln!(out, "    pub {}: gpui::Hsla,", ident(name));
    }

    out.push_str("}\n\nimpl From<PaletteHex> for Palette {\n    fn from(hex: PaletteHex) -> Self {\n        Self {\n");

    for name in &names {
        let field = ident(name);
        let _ = writeln!(out, "            {field}: gpui::rgb(hex.{field}).into(),");
    }

    out.push_str("        }\n    }\n}\n\n");
}

fn shadows(out: &mut String, light: &Block, dark: &Block) {
    out.push_str("#[derive(Clone, Copy, Debug, PartialEq)]\npub struct ShadowLayer {\n    pub y: f32,\n    pub blur: f32,\n    pub alpha: f32,\n}\n\n");

    for (prefix, block) in [("LIGHT", light), ("DARK", dark)] {
        for level in ["raised", "overlay"] {
            let value = &block[&format!("shadow-{level}")];
            let layers: Vec<String> = value
                .split("),")
                .map(|layer| {
                    let numbers: Vec<f32> = layer
                        .replace(['(', ')', '/'], " ")
                        .split_whitespace()
                        .filter_map(|word| word.trim_end_matches("px").parse().ok())
                        .collect();

                    assert_eq!(
                        numbers.len(),
                        7,
                        "a shadow layer reads x y blur r g b alpha: {layer}"
                    );

                    format!(
                        "ShadowLayer {{ y: {:?}, blur: {:?}, alpha: {:?} }}",
                        numbers[1], numbers[2], numbers[6]
                    )
                })
                .collect();

            let _ = writeln!(
                out,
                "pub const {prefix}_SHADOW_{}: [ShadowLayer; {}] = [{}];",
                level.to_uppercase(),
                layers.len(),
                layers.join(", ")
            );
        }
    }

    out.push('\n');
}

fn lengths(out: &mut String, light: &Block) {
    for (name, value) in light {
        let wanted = name.starts_with("radius-")
            || name.starts_with("space-")
            || (name.starts_with("font-") && name.ends_with("-size"));

        if let Some(pixels) = value.strip_suffix("px").filter(|_| wanted) {
            let pixels: f32 = pixels
                .parse()
                .unwrap_or_else(|_| panic!("--{name} is not in px"));
            let _ = writeln!(out, "pub const {}: f32 = {pixels:?};", constant(name));
        }
    }

    for name in ["font-ui-line-height", "font-display-weight"] {
        let _ = writeln!(
            out,
            "pub const {}: f32 = {:?};",
            constant(name),
            light[name].parse::<f32>().expect("a number")
        );
    }

    out.push('\n');
}

fn motions(out: &mut String, light: &Block) {
    out.push_str("#[derive(Clone, Copy, Debug, PartialEq)]\npub struct Motion {\n    pub millis: u64,\n    pub curve: [f32; 4],\n}\n\n");

    for (name, value) in light.iter().filter(|(name, _)| name.starts_with("motion-")) {
        let mut words = value.splitn(2, ' ');
        let duration = words.next().unwrap_or_default();
        let curve = words.next().unwrap_or("linear");

        let millis = match duration.strip_suffix("ms") {
            Some(ms) => ms.parse::<f64>().expect("milliseconds"),
            None => {
                duration
                    .strip_suffix('s')
                    .expect("a duration in s or ms")
                    .parse::<f64>()
                    .expect("seconds")
                    * 1000.0
            }
        };

        let _ = writeln!(
            out,
            "pub const {}: Motion = Motion {{ millis: {}, curve: {:?} }};",
            constant(name),
            millis.round() as u64,
            bezier(curve)
        );
    }

    out.push('\n');
}

fn bezier(curve: &str) -> [f32; 4] {
    let curve = curve.trim_end_matches(" infinite").trim();

    match curve {
        "ease" => [0.25, 0.1, 0.25, 1.0],
        "ease-in-out" => [0.42, 0.0, 0.58, 1.0],
        "linear" => [0.0, 0.0, 1.0, 1.0],
        other => {
            let inner = other
                .strip_prefix("cubic-bezier(")
                .and_then(|rest| rest.strip_suffix(')'))
                .unwrap_or_else(|| panic!("unknown easing {other}"));
            let points: Vec<f32> = inner
                .split(',')
                .map(|point| point.trim().parse().expect("a bezier point"))
                .collect();

            [points[0], points[1], points[2], points[3]]
        }
    }
}

/// The interface's own family; the data and display ones are read from the embedded files instead.
fn families(out: &mut String, light: &Block) {
    let first = light["font-ui"]
        .split(',')
        .next()
        .unwrap_or_default()
        .trim()
        .trim_matches('"');
    let family = match first {
        "-apple-system" | "system-ui" => ".SystemUIFont",
        named => named,
    };

    let _ = writeln!(out, "pub const FONT_UI_FAMILY: &str = {family:?};");
}
