//! The app's sizes follow the interface zoom: a raw `px(` outside the allowed places is a size the zoom misses.

use std::fs;
use std::path::Path;

/// Files that write pixels on purpose: the OS window's own geometry, which the system lays out.
const PIXEL_FILES: [&str; 1] = ["boot.rs"];

/// Test-only files and folders: harness geometry is in window pixels.
const TEST_FILES: [&str; 8] = [
    "tests.rs",
    "screenshots.rs",
    "shots.rs",
    "sidebar_shots.rs",
    "sidebar_tests.rs",
    "zoom_shots.rs",
    "harsh.rs",
    "testing.rs",
];
const TEST_FOLDERS: [&str; 1] = ["e2e"];

/// Literals that must not follow the zoom: nothing, hairlines, and the tolerances of layout arithmetic.
const PIXEL_LITERALS: [&str; 5] = ["0.", "1.", "0.5", "-0.5", "0.01"];

fn stray_pixels(name: &str, source: &str) -> Vec<String> {
    let code = source.split("#[cfg(test)]").next().unwrap_or_default();

    code.match_indices("px(")
        .filter(|(at, _)| {
            code[..*at]
                .chars()
                .last()
                .is_none_or(|before| !(before.is_alphanumeric() || before == '_' || before == '.'))
        })
        .filter_map(|(at, _)| {
            let rest = &code[at + 3..];
            let argument = &rest[..rest.find(')').unwrap_or(rest.len())];

            (!PIXEL_LITERALS.contains(&argument)).then(|| {
                let line = code[..at].lines().count();

                format!("{name}:{line}: px({argument})")
            })
        })
        .collect()
}

fn walk(folder: &Path, root: &Path, stray: &mut Vec<String>) {
    for entry in fs::read_dir(folder).unwrap_or_else(|error| panic!("{error}")) {
        let path = entry.unwrap_or_else(|error| panic!("{error}")).path();
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_owned();

        if path.is_dir() {
            if !TEST_FOLDERS.contains(&name.as_str()) {
                walk(&path, root, stray);
            }

            continue;
        }

        if !name.ends_with(".rs")
            || name.ends_with("_tests.rs")
            || TEST_FILES.contains(&name.as_str())
            || (path.parent() == Some(root) && PIXEL_FILES.contains(&name.as_str()))
        {
            continue;
        }

        let source = fs::read_to_string(&path).unwrap_or_else(|error| panic!("{error}"));
        let shown = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .display()
            .to_string();

        stray.extend(stray_pixels(&shown, &source));
    }
}

#[test]
fn the_apps_sizes_follow_the_zoom_outside_the_allowed_pixels() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut stray = Vec::new();

    walk(&root, &root, &mut stray);

    assert!(
        stray.is_empty(),
        "sizes written in pixels do not follow the zoom; write them with `ui::scale::u` (or `ui::scale::on` where gpui takes Pixels):\n{}",
        stray.join("\n")
    );
}

#[test]
fn the_lint_sees_a_stray_pixel_and_lets_a_hairline_pass() {
    let source = "div().h(px(1.)).w(px(24.)).px(u(6.))";

    assert_eq!(stray_pixels("probe.rs", source), ["probe.rs:1: px(24.)"]);
}
