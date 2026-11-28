use std::fs;
use std::path::Path;

/// Files that write pixels on purpose: the zoom itself, the focus ring's fixed width, the two themes gpui
/// takes in pixels (shadows, the scrollbar), which are set again at each zoom, and a wheel notch, which Chromium
/// does not zoom either.
const PIXEL_FILES: [&str; 5] = ["scale.rs", "focus.rs", "theme.rs", "scroll.rs", "glide.rs"];

/// Literals that must not follow the zoom: nothing, hairlines, and the tolerances of layout arithmetic.
const PIXEL_LITERALS: [&str; 5] = ["0.", "1.", "0.5", "-0.5", "0.01"];

/// Every `px(` call in the crate's code (tests aside) whose argument is not an allowed literal.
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

#[test]
fn sizes_follow_the_zoom_outside_the_allowed_pixels() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut stray = Vec::new();

    for entry in fs::read_dir(&folder).unwrap_or_else(|error| panic!("{error}")) {
        let path = entry.unwrap_or_else(|error| panic!("{error}")).path();
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_owned();

        if !name.ends_with(".rs")
            || name.ends_with("_tests.rs")
            || name == "testing.rs"
            || PIXEL_FILES.contains(&name.as_str())
        {
            continue;
        }

        let source = fs::read_to_string(&path).unwrap_or_else(|error| panic!("{error}"));

        stray.extend(stray_pixels(&name, &source));
    }

    assert!(
        stray.is_empty(),
        "sizes written in pixels do not follow the zoom; write them with `scale::u` (or `scale::on` where gpui takes Pixels):\n{}",
        stray.join("\n")
    );
}

#[test]
fn the_lint_sees_a_stray_pixel_and_lets_a_hairline_pass() {
    let source = "div().h(px(1.)).w(px(24.)).px(u(6.))";

    assert_eq!(stray_pixels("probe.rs", source), ["probe.rs:1: px(24.)"]);
}
