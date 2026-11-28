use contract::schema::ProbeResult;
use gpui::{AnyElement, App, InteractiveElement, IntoElement, ParentElement, Styled, div};
use ui::{ActiveTheme, Callout, CalloutTone, TypeExt};

use super::manifest::Resources;
use super::selection::ResourceWarning;
use super::words::warning_text;
use crate::format::memory;
use crate::i18n::{self, fill, t};

const MB_PER_GB: f64 = 1024.;

/// What the choice weighs against the machine, once, and a warning per resource it would exceed.
pub fn resources(
    needs: &Resources,
    probe: Option<&ProbeResult>,
    warnings: &[ResourceWarning],
    cx: &App,
) -> AnyElement {
    let locale = i18n::locale(cx);
    let words = &t(cx).catalog;
    let ram = memory(locale, Some(needs.ram_mb));
    let disk = memory(locale, Some(needs.disk_mb));

    let line = match probe {
        Some(probe) => fill(
            words.resources_line,
            &[
                ("ram", &ram),
                ("ramHas", &memory(locale, Some(probe.ram_mb))),
                ("disk", &disk),
                (
                    "diskHas",
                    &memory(locale, Some((probe.disk_free_gb * MB_PER_GB) as u64)),
                ),
            ],
        ),
        None => fill(
            words.resources_unmeasured,
            &[("ram", &ram), ("disk", &disk)],
        ),
    };

    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(
            div()
                .debug_selector(|| "catalog-resources".to_owned())
                .font_data()
                .text_small()
                .text_color(cx.theme().colors.ink_3)
                .child(line),
        )
        .children(
            warnings
                .iter()
                .map(|warning| Callout::new(CalloutTone::Warn, warning_text(locale, warning))),
        )
        .into_any_element()
}
