use std::path::PathBuf;

const LEGAL: &str = "../../../../packages/shared/src/legal/index.ts";

// `app.json` exports every origin but the public site's: until it does, that one is read where it is declared.
fn main() {
    let manifest =
        PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"));
    let path = manifest.join(LEGAL);
    println!("cargo::rerun-if-changed={}", path.display());

    let text = std::fs::read_to_string(&path).expect("legal/index.ts is readable");
    let start = text
        .find("export const PUPITRE_ORIGINS = {")
        .expect("legal/index.ts declares PUPITRE_ORIGINS");
    let site = text[start..]
        .lines()
        .find_map(|line| line.trim().strip_prefix("site: "))
        .map(|value| value.trim_end_matches(','))
        .and_then(|value| serde_json::from_str::<String>(value).ok())
        .expect("PUPITRE_ORIGINS names site");
    let target =
        PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets OUT_DIR")).join("shared.rs");

    std::fs::write(target, format!("pub const ORIGIN_SITE: &str = {site:?};\n"))
        .expect("OUT_DIR is writable");
}
