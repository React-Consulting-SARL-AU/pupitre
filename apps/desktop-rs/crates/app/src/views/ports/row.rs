use contract::ports::{PortState, ReservedPort};
use gpui::{
    AnyElement, App, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, svg,
};
use ui::scale::u;
use ui::{ActiveTheme, ButtonVariant, IconButton, IconName, ServiceLogo, StatePill, TypeExt};

use crate::i18n::{fill, t};
use crate::looks::{Look, process_look, service_look, service_word, state_word};
use crate::stores::navigation::Navigation;
use crate::views::ports::{ROW, numbers};

const NUMBERS: f32 = 104.;
const LOGO: f32 = 16.;

fn state(one: &ReservedPort, cx: &App) -> (Look, &'static str) {
    let strings = t(cx);

    match one.state {
        PortState::Process(state) => (process_look(state), state_word(strings, state.into())),
        PortState::Service(state) => (service_look(state), service_word(strings, state)),
    }
}

/// What else stands on the port, in the words of whoever has to move it.
fn conflicts(one: &ReservedPort, cx: &App) -> Vec<String> {
    let words = &t(cx).ports;

    [
        one.held_by
            .as_ref()
            .map(|name| fill(words.held_by, &[("name", name)])),
        one.shares_with
            .as_ref()
            .map(|name| fill(words.shares_with, &[("name", name)])),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn detail(one: &ReservedPort, cx: &App) -> Option<String> {
    let words = &t(cx).ports;
    let kind = match (&one.process, &one.route, &one.service) {
        (Some(process), Some(route), _) => Some(format!(
            "{process} · {}",
            fill(words.route, &[("label", route)])
        )),
        (Some(process), None, _) => Some(process.clone()),
        (None, _, Some(_)) => Some(words.service.to_owned()),
        _ => None,
    };
    let web = one
        .addresses
        .iter()
        .map(|address| address.url.trim_start_matches("https://").to_owned());

    let facts: Vec<String> = kind.into_iter().chain(web).collect();

    (!facts.is_empty()).then(|| facts.join(" · "))
}

fn go(one: &ReservedPort, cx: &mut App) {
    Navigation::get(cx).update(cx, |navigation, cx| match (&one.project, &one.service) {
        (Some(project), _) => navigation.select(project, cx),
        (None, Some(service)) => navigation.open_service(service, cx),
        (None, None) => {}
    });
}

pub fn row(index: usize, one: &ReservedPort, cx: &App) -> AnyElement {
    let colors = cx.theme().colors;
    let words = &t(cx).ports;
    let (look, word) = state(one, cx);
    let title = one
        .project
        .clone()
        .or_else(|| one.name.clone())
        .unwrap_or_default();
    let target = one.clone();
    let opens: Vec<AnyElement> = one
        .addresses
        .iter()
        .enumerate()
        .map(|(rank, address)| {
            let url = address.url.clone();

            IconButton::new(
                ElementId::Name(format!("port-open-{index}-{rank}").into()),
                IconName::ExternalLink,
                fill(words.open, &[("address", &address.url)]),
            )
            .variant(ButtonVariant::Discreet)
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                cx.open_url(&url);
            })
            .into_any_element()
        })
        .collect();

    div()
        .id(ElementId::NamedInteger("port-row".into(), index as u64))
        .debug_selector(move || format!("{ROW}-{index}"))
        .flex()
        .w_full()
        .items_center()
        .gap_3()
        .px_4()
        .py_3()
        .cursor_pointer()
        .hover(|style| style.bg(colors.raised))
        .on_click(move |_, _, cx| go(&target, cx))
        .child(
            div()
                .flex_none()
                .w(u(NUMBERS))
                .font_data()
                .text_control()
                .text_color(colors.ink)
                .child(numbers(one.port, one.last())),
        )
        .children(
            one.service
                .as_deref()
                .map(|service| ServiceLogo::new(Some(service), title.clone(), LOGO)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .text_control()
                        .text_color(colors.ink)
                        .child(title),
                )
                .children(detail(one, cx).map(|detail| {
                    div()
                        .truncate()
                        .font_data()
                        .text_caption()
                        .text_color(colors.ink_3)
                        .child(detail)
                }))
                .children(conflicts(one, cx).into_iter().map(|conflict| {
                    div()
                        .flex()
                        .items_center()
                        .gap(u(6.))
                        .text_caption()
                        .text_color(colors.warn)
                        .child(
                            svg()
                                .path(IconName::TriangleAlert.path())
                                .size(u(12.))
                                .flex_none()
                                .text_color(colors.warn),
                        )
                        .child(div().min_w_0().child(conflict))
                })),
        )
        .children(opens)
        .child(StatePill::new(
            ElementId::NamedInteger("port-state".into(), index as u64),
            look.shape,
            look.tone,
            word,
        ))
        .child(
            svg()
                .path(IconName::ChevronRight.path())
                .size(u(14.))
                .flex_none()
                .text_color(colors.ink_4),
        )
        .into_any_element()
}
