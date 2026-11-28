use crate::format::decimal;
use crate::i18n::{Locale, fill};

use super::selection::{Blocked, ResourceWarning};

pub fn category_name(locale: Locale, category: &str) -> String {
    let words = &locale.strings().catalog;

    match category {
        "core" => words.category_core,
        "runtime" => words.category_runtime,
        "database" => words.category_database,
        "ai" => words.category_ai,
        "editor" => words.category_editor,
        "exposure" => words.category_exposure,
        "tool" => words.category_tool,
        other => other,
    }
    .to_owned()
}

pub fn blocked_text(locale: Locale, blocked: &Blocked) -> String {
    let words = &locale.strings().catalog;

    match blocked {
        Blocked::Installed => words.blocked_installed.to_owned(),
        Blocked::Arch(arch) => fill(words.blocked_arch, &[("arch", arch)]),
        Blocked::ConflictInstalled(name) => {
            fill(words.blocked_conflict_installed, &[("name", name)])
        }
        Blocked::Conflict(name) => fill(words.blocked_conflict, &[("name", name)]),
    }
}

pub fn warning_text(locale: Locale, warning: &ResourceWarning) -> String {
    let words = &locale.strings().catalog;

    match warning {
        ResourceWarning::Ram { asked, has } => fill(
            words.warning_ram,
            &[("asked", &asked.to_string()), ("has", &has.to_string())],
        ),
        ResourceWarning::Disk { asked_gb, has_gb } => fill(
            words.warning_disk,
            &[
                ("asked", &decimal(locale, *asked_gb, 1)),
                ("has", &decimal(locale, *has_gb, 1)),
            ],
        ),
    }
}
