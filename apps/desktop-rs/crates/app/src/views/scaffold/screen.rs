use gpui::{
    AnyElement, App, Div, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, Styled, Window, div, prelude::FluentBuilder, px,
};
use ui::scale::u;
use ui::tokens::SPACE_SECTION;
use ui::{ActiveTheme, PageHeader, STEP_COLUMN, ScrollArea};

/// Below this the title would shrink to a stub: the header wraps instead, the actions on a line of their own.
pub const TITLE_MIN: f32 = 280.;

/// What the width matrix measures (`testing::width_matrix`), beside the header's own `ui::PAGE_HEADING`.
pub const BAND: &str = "screen-band";

/// Electron's `Screen` and `PageHeader`: `eyebrow` is the context, `title` the thing, `actions` the whole-thing gestures.
#[derive(IntoElement)]
pub struct Screen {
    id: ElementId,
    leading: Option<AnyElement>,
    eyebrow: Option<SharedString>,
    title: SharedString,
    meta: Vec<AnyElement>,
    description: Option<AnyElement>,
    actions: Vec<AnyElement>,
    tabs: Option<AnyElement>,
    notices: Vec<AnyElement>,
    fill: bool,
    column: bool,
    plain: bool,
    footer: Option<AnyElement>,
    children: Vec<AnyElement>,
}

impl Screen {
    /// Under the title: a count or a fact about the thing, never a sentence that narrates the screen.
    pub fn description(mut self, description: impl IntoElement) -> Self {
        self.description = Some(description.into_any_element());
        self
    }

    /// Pinned under the body, outside the scroll: the action bar a form ends on.
    pub fn footer(mut self, footer: impl IntoElement) -> Self {
        self.footer = Some(footer.into_any_element());
        self
    }

    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            leading: None,
            eyebrow: None,
            title: title.into(),
            meta: Vec::new(),
            description: None,
            actions: Vec::new(),
            tabs: None,
            notices: Vec::new(),
            fill: false,
            column: false,
            plain: false,
            footer: None,
            children: Vec::new(),
        }
    }

    pub fn leading(mut self, leading: impl IntoElement) -> Self {
        self.leading = Some(leading.into_any_element());
        self
    }

    pub fn eyebrow(mut self, eyebrow: impl Into<SharedString>) -> Self {
        self.eyebrow = Some(eyebrow.into());
        self
    }

    /// Beside the title: a state pill, a branch, a count.
    pub fn meta(mut self, meta: impl IntoElement) -> Self {
        self.meta.push(meta.into_any_element());
        self
    }

    pub fn action(mut self, action: impl IntoElement) -> Self {
        self.actions.push(action.into_any_element());
        self
    }

    pub fn tabs(mut self, tabs: impl IntoElement) -> Self {
        self.tabs = Some(tabs.into_any_element());
        self
    }

    /// A refusal or a wait that concerns the whole screen, above its sections.
    pub fn notice(mut self, notice: impl IntoElement) -> Self {
        self.notices.push(notice.into_any_element());
        self
    }

    /// The body takes the height left under the header instead of scrolling.
    pub fn fill(mut self) -> Self {
        self.fill = true;
        self
    }

    /// Header and body in one centred column, as the onboarding and Add a project read.
    pub fn column(mut self) -> Self {
        self.column = true;
        self
    }

    /// The header sits on the page, with no band of its own.
    pub fn plain(mut self) -> Self {
        self.plain = true;
        self
    }
}

impl ParentElement for Screen {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Screen {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.theme().colors;
        let tabbed = self.tabs.is_some();

        let mut header = PageHeader::new(
            ElementId::Name(format!("{}-header", self.id).into()),
            self.title,
        )
        .title_min(TITLE_MIN);

        if let Some(eyebrow) = self.eyebrow {
            header = header.eyebrow(eyebrow);
        }

        if let Some(leading) = self.leading {
            header = header.leading(leading);
        }

        if let Some(description) = self.description {
            header = header.description(description);
        }

        for meta in self.meta {
            header = header.meta(meta);
        }

        for action in self.actions {
            header = header.action(action);
        }

        let column = self.column;
        let inner = move |block: Div| {
            if column {
                block.mx_auto().w_full().max_w(u(STEP_COLUMN)).px_8()
            } else {
                block.px_8()
            }
        };

        let tabs = self.tabs.map(|tabs| div().mt_4().child(tabs));
        let band = div().debug_selector(|| BAND.into()).flex_none();
        let band = match (self.column, self.plain) {
            (true, true) => band.child(header.plain_column()).children(tabs),
            (_, true) => band
                .pt(u(40.))
                .pb_2()
                .child(inner(div()).child(header).children(tabs)),
            (_, false) => band
                .bg(colors.surface)
                .pt(u(20.))
                .when(!tabbed, |band| {
                    band.pb_6().border_b_1().border_color(colors.line)
                })
                // The tabs draw their line inside the gutters: this one carries it to the edges of the band.
                .when(tabbed, |band| {
                    band.relative().child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .bottom_0()
                            .h(px(1.))
                            .bg(colors.line),
                    )
                })
                .child(inner(div()).child(header).children(tabs)),
        };

        let notices = (!self.notices.is_empty()).then(|| {
            inner(div())
                .flex()
                .flex_col()
                .gap_2()
                .flex_none()
                .pt_4()
                .children(self.notices)
        });

        let body = if self.fill {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .children(notices)
                .child(div().flex_1().min_h_0().children(self.children))
                .into_any_element()
        } else {
            div()
                .flex_1()
                .min_h_0()
                .child(
                    ScrollArea::new(self.id).child(
                        div().flex().flex_col().children(notices).child(
                            inner(div())
                                .flex()
                                .flex_col()
                                .gap(u(SPACE_SECTION))
                                .py_8()
                                .children(self.children),
                        ),
                    ),
                )
                .into_any_element()
        };

        div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .bg(colors.base)
            .child(band)
            .child(body)
            .when_some(self.footer, |screen, footer| {
                screen.child(div().flex_none().child(footer))
            })
    }
}
