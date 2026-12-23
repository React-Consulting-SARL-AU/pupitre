use contract::naming::{Naming, valid_affix};
use gpui::{AnyElement, App, ElementId, IntoElement, ParentElement, Styled, Window, div};
use ui::scale::u;
use ui::{ActiveTheme, Field, Inset, Panel, Section, TextField, TypeExt};

use crate::i18n::{fill, t};
use crate::views::project::fields::bound;
use crate::views::project::web_names::{Affix, TypedNaming};

pub struct NamingFields<'a> {
    /// Keeps the field states of two forms apart.
    pub scope: &'static str,
    pub value: &'a TypedNaming,
    pub server: &'a Naming,
    /// The addresses the save gives another name, from and to.
    pub renames: &'a [(String, String)],
}

/// The prefix and suffix of a project's subdomains; each left empty shows the server's in its place.
pub fn naming_section(
    fields: NamingFields<'_>,
    window: &mut Window,
    cx: &mut App,
    on_change: impl Fn(Affix, String, &mut App) + Clone + 'static,
) -> AnyElement {
    let words = &t(cx).project_config;
    let colors = cx.theme().colors;

    let mut field = |affix: Affix, label: &'static str, typed: &str, server: &str| {
        let write = on_change.clone();
        let state = bound(
            ElementId::Name(format!("{}-{}", fields.scope, affix.as_str()).into()),
            typed,
            server.to_owned(),
            window,
            cx,
            move |value, cx| write(affix, value, cx),
        );
        let wrong = !valid_affix(typed);
        let help = if !typed.trim().is_empty() && server.is_empty() {
            words.naming_only.to_owned()
        } else if !typed.trim().is_empty() {
            words.naming_own.to_owned()
        } else if server.is_empty() {
            words.naming_none.to_owned()
        } else {
            fill(words.naming_server, &[("affix", server)])
        };

        let field = Field::new(label, TextField::line(&state).wrong(wrong));

        if wrong {
            field.problem(Some(words.naming_unfit))
        } else {
            field.help(help)
        }
    };

    let prefix = field(
        Affix::Prefix,
        words.naming_prefix,
        &fields.value.prefix,
        &fields.server.prefix,
    );
    let suffix = field(
        Affix::Suffix,
        words.naming_suffix,
        &fields.value.suffix,
        &fields.server.suffix,
    );

    let renames = (!fields.renames.is_empty()).then(|| {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .text_small()
            .text_color(colors.ink_2)
            .child(words.naming_renames)
            .children(fields.renames.iter().map(|(from, to)| {
                div()
                    .font_data()
                    .text_color(colors.ink_3)
                    .child(format!("{from} → {to}"))
            }))
    });

    Section::new(words.naming_title)
        .child(
            Panel::new().inset(Inset::Lg).child(
                div()
                    .flex()
                    .flex_col()
                    .gap(u(20.))
                    .child(
                        div()
                            .text_small()
                            .text_color(colors.ink_3)
                            .child(words.naming_help),
                    )
                    .child(
                        div()
                            .grid()
                            .grid_cols(2)
                            .gap_6()
                            .child(prefix)
                            .child(suffix),
                    )
                    .children(renames),
            ),
        )
        .into_any_element()
}
