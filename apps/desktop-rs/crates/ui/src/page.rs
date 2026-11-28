use std::rc::Rc;
use std::time::Duration;

use gpui::{
    Animation, AnimationExt, AnyElement, App, ClickEvent, CursorStyle, ElementId, FontWeight,
    InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window, div,
    prelude::FluentBuilder, relative, svg,
};

use crate::action_bar::STEP_COLUMN;
use crate::clipped::Clipped;
use crate::focus::{child_id, ring};
use crate::icon::{Icon, IconName};
use crate::kbd::Kbd;
use crate::label::Label;
use crate::logo::Logo;
use crate::scale::u;
use crate::spinner::Spinner;
use crate::theme::ActiveTheme;
use crate::tokens::{MOTION_ENTER, RADIUS_MD, SPACE_GUTTER};
use crate::typography::TypeExt;

/// The head of a page: what it belongs to, its name, a word on its state, a sentence, and its gestures.
#[derive(IntoElement)]
pub struct PageHeader {
    id: ElementId,
    title: SharedString,
    eyebrow: Option<SharedString>,
    leading: Option<AnyElement>,
    meta: Vec<AnyElement>,
    description: Option<AnyElement>,
    actions: Vec<AnyElement>,
    title_min: f32,
    plain_column: bool,
}

impl PageHeader {
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            eyebrow: None,
            leading: None,
            meta: Vec::new(),
            description: None,
            actions: Vec::new(),
            title_min: TITLE_MIN,
            plain_column: false,
        }
    }

    /// Electron's `Screen column plain`, for onboarding and adding a project: the header sits on the page
    /// in the centred step column, with room above it; the screen draws no band behind it.
    pub fn plain_column(mut self) -> Self {
        self.plain_column = true;
        self
    }

    /// The narrowest the name may get before the gestures go to a line of their own.
    pub fn title_min(mut self, width: f32) -> Self {
        self.title_min = width;
        self
    }

    pub fn eyebrow(mut self, eyebrow: impl Into<SharedString>) -> Self {
        self.eyebrow = Some(eyebrow.into());
        self
    }

    pub fn leading(mut self, leading: impl IntoElement) -> Self {
        self.leading = Some(leading.into_any_element());
        self
    }

    /// Beside the name, such as a state pill.
    pub fn meta(mut self, meta: impl IntoElement) -> Self {
        self.meta.push(meta.into_any_element());
        self
    }

    pub fn description(mut self, description: impl IntoElement) -> Self {
        self.description = Some(description.into_any_element());
        self
    }

    pub fn action(mut self, action: impl IntoElement) -> Self {
        self.actions.push(action.into_any_element());
        self
    }
}

impl RenderOnce for PageHeader {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.theme().colors;

        div()
            .debug_selector(|| PAGE_HEADER.into())
            .when(self.plain_column, |header| {
                header
                    .w_full()
                    .max_w(u(STEP_COLUMN))
                    .mx_auto()
                    .px_8()
                    .pt_10()
                    .pb_2()
            })
            .flex()
            .flex_wrap()
            .items_start()
            .justify_between()
            .gap(u(SPACE_GUTTER))
            .child(
                div()
                    .debug_selector(|| PAGE_HEADING.into())
                    .flex()
                    .flex_1()
                    .min_w(u(self.title_min))
                    .max_w_full()
                    .items_start()
                    .gap_3()
                    .when_some(self.leading, |row, leading| {
                        row.child(div().flex_none().pt(u(2.)).child(leading))
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .when_some(self.eyebrow, |column, eyebrow| {
                                column.child(
                                    div()
                                        .min_w_0()
                                        .whitespace_nowrap()
                                        .truncate()
                                        .child(Label::new(eyebrow)),
                                )
                            })
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_3()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .flex()
                                            .min_w_0()
                                            .font_display()
                                            .text_size(u(24.))
                                            .line_height(relative(1.25))
                                            .text_color(colors.ink)
                                            .child(Clipped::new(
                                                child_id(&self.id, "title"),
                                                self.title,
                                            )),
                                    )
                                    .children(self.meta),
                            )
                            .when_some(self.description, |column, description| {
                                column.child(
                                    div()
                                        .mt(u(6.))
                                        .line_height(relative(1.625))
                                        .text_color(colors.ink_3)
                                        .child(description),
                                )
                            }),
                    ),
            )
            .when(!self.actions.is_empty(), |header| {
                header.child(
                    div()
                        .debug_selector(|| PAGE_ACTIONS.into())
                        .flex()
                        .flex_none()
                        .max_w_full()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .children(self.actions),
                )
            })
    }
}

/// What is absent, said quietly in the middle of its frame, and the gesture that fills it.
#[derive(IntoElement)]
pub struct EmptyState {
    icon: Option<IconName>,
    title: SharedString,
    detail: Option<SharedString>,
    action: Option<AnyElement>,
}

impl EmptyState {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            icon: None,
            title: title.into(),
            detail: None,
            action: None,
        }
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn action(mut self, action: impl IntoElement) -> Self {
        self.action = Some(action.into_any_element());
        self
    }
}

impl RenderOnce for EmptyState {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let ink_3 = cx.theme().colors.ink_3;

        div()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .size_full()
            .gap_2()
            .px_8()
            .py(u(40.))
            .text_center()
            .when_some(self.icon, |state, icon| {
                state.child(Icon::new(icon, ink_3).size(18.))
            })
            .child(div().text_control().text_color(ink_3).child(self.title))
            .when_some(self.detail, |state, detail| {
                state.child(
                    div()
                        .max_w(u(448.))
                        .text_small()
                        .line_height(relative(1.625))
                        .text_color(ink_3)
                        .child(detail),
                )
            })
            .when_some(self.action, |state, action| {
                state.child(div().mt_1().child(action))
            })
    }
}

/// A screen before the app proper — welcome, sign-in, the first server: the mark, a title, a lead, the gestures.
#[derive(IntoElement)]
pub struct GateScreen {
    id: ElementId,
    eyebrow: SharedString,
    title: SharedString,
    lead: Option<SharedString>,
    body: Vec<AnyElement>,
    actions: Vec<AnyElement>,
    narrow: bool,
    band: Option<AnyElement>,
}

impl GateScreen {
    pub fn new(
        id: impl Into<ElementId>,
        eyebrow: impl Into<SharedString>,
        title: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            eyebrow: eyebrow.into(),
            title: title.into(),
            lead: None,
            body: Vec::new(),
            actions: Vec::new(),
            narrow: false,
            band: None,
        }
    }

    pub fn lead(mut self, lead: impl Into<SharedString>) -> Self {
        self.lead = Some(lead.into());
        self
    }

    pub fn action(mut self, action: impl IntoElement) -> Self {
        self.actions.push(action.into_any_element());
        self
    }

    pub fn narrow(mut self) -> Self {
        self.narrow = true;
        self
    }

    /// The window's draggable band, laid over the top edge.
    pub fn band(mut self, band: impl IntoElement) -> Self {
        self.band = Some(band.into_any_element());
        self
    }
}

impl ParentElement for GateScreen {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.body.extend(elements);
    }
}

/// Each block of a gate rises into place a beat after the one above it, unless motion is reduced.
fn rise(id: &ElementId, step: usize, block: gpui::Div, cx: &App) -> AnyElement {
    if cx.reduce_motion() {
        return block.into_any_element();
    }

    let beat = MOTION_ENTER.millis / 4;

    block
        .with_animation(
            ElementId::NamedInteger(format!("{id}-rise").into(), step as u64),
            Animation::new(Duration::from_millis(
                MOTION_ENTER.millis + beat * step as u64,
            )),
            move |block, delta| {
                let delay =
                    (beat * step as u64) as f32 / (MOTION_ENTER.millis + beat * step as u64) as f32;
                let shown = ((delta - delay) / (1. - delay)).clamp(0., 1.);

                block.relative().opacity(shown).top(u(8. * (1. - shown)))
            },
        )
        .into_any_element()
}

impl RenderOnce for GateScreen {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.theme().colors;
        let width = if self.narrow { 448. } else { 576. };
        let steps = self.body.len();

        let head = rise(
            &self.id,
            0,
            div()
                .flex()
                .items_center()
                .gap(u(10.))
                .child(Logo::new(28.))
                .child(Label::new(self.eyebrow)),
            cx,
        );
        let title = rise(
            &self.id,
            1,
            div()
                .mt_4()
                .font_display()
                .text_size(u(30.))
                .line_height(relative(1.25))
                .text_color(colors.ink)
                .child(self.title),
            cx,
        );
        let lead = self.lead.map(|lead| {
            rise(
                &self.id,
                2,
                div()
                    .mt_3()
                    .line_height(relative(1.625))
                    .text_color(colors.ink_3)
                    .child(lead),
                cx,
            )
        });
        let actions = (!self.actions.is_empty()).then(|| {
            rise(
                &self.id,
                3 + steps.min(1),
                div()
                    .mt_8()
                    .pt_6()
                    .border_t_1()
                    .border_color(colors.line)
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .children(self.actions),
                cx,
            )
        });

        div()
            .relative()
            .size_full()
            .min_w_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(colors.base)
            .px_8()
            .py_12()
            .children(
                self.band
                    .map(|band| div().absolute().top_0().left_0().right_0().child(band)),
            )
            .child(
                div()
                    .w_full()
                    .max_w(u(width))
                    .font_ui()
                    .text_body()
                    .child(head)
                    .child(title)
                    .children(lead)
                    .when(steps > 0, |gate| {
                        gate.child(div().mt_8().flex().flex_col().gap_4().children(self.body))
                    })
                    .children(actions),
            )
    }
}

type Press = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// A wide button standing for a place to go: a mark, its name and a word on it, a shortcut, an arrow on hover.
#[derive(IntoElement)]
pub struct TileButton {
    id: ElementId,
    mark: AnyElement,
    title: SharedString,
    detail: Option<SharedString>,
    shortcut: Option<SharedString>,
    pending: bool,
    on_click: Option<Press>,
}

impl TileButton {
    pub fn new(
        id: impl Into<ElementId>,
        mark: impl IntoElement,
        title: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            mark: mark.into_any_element(),
            title: title.into(),
            detail: None,
            shortcut: None,
            pending: false,
            on_click: None,
        }
    }

    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn shortcut(mut self, shortcut: impl Into<SharedString>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }

    /// Its gesture runs: a spinner stands in the arrow's place and it takes no second press.
    pub fn pending(mut self, pending: bool) -> Self {
        self.pending = pending;
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for TileButton {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme().clone();
        let colors = theme.colors;
        let group: SharedString = format!("tile-{}", self.id).into();
        let arrow_ink = colors.ink_3;

        gpui_base::Button::new(self.id.clone())
            .accessibility_label(self.title.clone())
            .group(group.clone())
            .disabled(self.pending)
            .flex()
            .items_center()
            .justify_start()
            .gap_4()
            .w_full()
            .px_5()
            .py_4()
            .rounded(u(RADIUS_MD))
            .border_1()
            .border_color(colors.line)
            .bg(colors.surface)
            .shadow(theme.raised.clone())
            .font_ui()
            .cursor(if self.pending {
                CursorStyle::OperationNotAllowed
            } else {
                CursorStyle::PointingHand
            })
            .hover(|style| style.border_color(colors.line_strong).bg(colors.raised))
            .focus_visible(|style| style.shadow(ring(&theme)))
            .when_some(self.on_click.filter(|_| !self.pending), |tile, press| {
                tile.on_click(move |event, window, cx| press(event, window, cx))
            })
            .child(div().flex_none().child(self.mark))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(u(2.))
                    .child(
                        div()
                            .flex()
                            .font_weight(FontWeight::MEDIUM)
                            .text_body()
                            .text_color(colors.ink)
                            .child(Clipped::new(child_id(&self.id, "title"), self.title)),
                    )
                    .when_some(self.detail, |words, detail| {
                        words.child(
                            div()
                                .flex()
                                .font_data()
                                .text_small()
                                .text_color(colors.ink_3)
                                .child(Clipped::new(child_id(&self.id, "detail"), detail)),
                        )
                    }),
            )
            .children(self.shortcut.map(Kbd::new))
            .child(if self.pending {
                Spinner::new(child_id(&self.id, "spinner"), colors.ink_3)
                    .size(14.)
                    .into_any_element()
            } else {
                svg()
                    .path(IconName::ArrowRight.path())
                    .size(u(15.))
                    .flex_none()
                    .text_color(arrow_ink)
                    .opacity(0.)
                    .group_hover(group, |style| style.opacity(1.))
                    .into_any_element()
            })
    }
}

/// Words that lead somewhere, underlined, inside a sentence or a note.
#[derive(IntoElement)]
pub struct Link {
    id: ElementId,
    text: SharedString,
    on_click: Option<Press>,
}

impl Link {
    pub fn new(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            text: text.into(),
            on_click: None,
        }
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Link {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme().clone();
        let colors = theme.colors;

        gpui_base::Button::new(self.id)
            .accessibility_label(self.text.clone())
            .flex()
            .flex_none()
            .rounded(u(2.))
            .underline()
            .cursor(CursorStyle::PointingHand)
            .hover(|style| style.text_color(colors.ink))
            .focus_visible(|style| style.shadow(ring(&theme)))
            .when_some(self.on_click, |link, press| {
                link.on_click(move |event, window, cx| press(event, window, cx))
            })
            .child(self.text)
    }
}

pub(crate) const PAGE_HEADER: &str = "page-header";
const TITLE_MIN: f32 = 280.;

/// The header's name block and its gestures, for screens that test their layout by debug bounds.
pub const PAGE_HEADING: &str = "page-heading";
pub const PAGE_ACTIONS: &str = "page-actions";
