use gpui::{
    AnyElement, Context, ElementId, Entity, IntoElement, ParentElement, Render, Window, div,
};
use ui::{Button, ButtonVariant, IconName, SkeletonRows, Tab as TabButton, TabBar, TabbedPane};

use crate::i18n::{Strings, t};
use crate::stores::servers::Servers;
use crate::views::backups::destination::destination;
use crate::views::backups::list::list_section;
use crate::views::backups::name_dialog::name_dialog;
use crate::views::backups::outcome::outcome_section;
use crate::views::backups::revert::{revert_dialog, revert_progress};
use crate::views::backups::setup::{CONTENT_FIELDS, FREQUENCY_FIELDS, Setup};
use crate::views::backups::status::status_section;
use crate::views::backups::store::{BackupsPage, Tab};
use crate::views::config::draft::DraftState;
use crate::views::config::module_config::ModuleConfig;
use crate::views::scaffold::{Screen, refused};

fn tab_title(strings: &Strings, tab: Tab) -> &'static str {
    let words = &strings.backups;

    match tab {
        Tab::Overview => words.tab_overview,
        Tab::Frequency => words.tab_frequency,
        Tab::Content => words.tab_content,
        Tab::Destination => words.tab_destination,
    }
}

impl BackupsPage {
    /// Electron's `BackupsOverview`: the revert under way, the last run, the state, and the list.
    fn overview(
        &self,
        page: &Entity<Self>,
        with_status: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut shown: Vec<AnyElement> = Vec::new();
        let docker = self.docker(cx);

        shown.extend(revert_progress(page, self, cx));
        shown.extend(outcome_section(page, self, cx).map(IntoElement::into_any_element));

        if with_status {
            shown.push(status_section(page, &self.status, docker, cx).into_any_element());
        }

        if let Some(list) = &self.list
            && (self.configured() || !self.listed().is_empty())
        {
            shown.push(list_section(page, self, list, cx).into_any_element());
        }

        shown.extend(revert_dialog(page, self, window, cx));
        shown
    }

    /// One shared draft of `core.backup` behind both panes: an Apply sends the other pane's changes too.
    fn settings_pane(&self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let words = &t(cx).backups;
        let (title, fields): (&str, &[&str]) = match tab {
            Tab::Frequency => (words.schedule_title, &FREQUENCY_FIELDS),
            _ => (words.contents_title, &CONTENT_FIELDS),
        };
        let draft = self.draft.clone();
        let keys: Vec<String> = fields.iter().map(|key| (*key).to_owned()).collect();
        let config = window.use_keyed_state(
            ElementId::Name(format!("backup-settings-{}-{tab:?}", self.server).into()),
            cx,
            move |_, cx| ModuleConfig::new(draft, Some(keys), cx),
        );

        ui::Section::new(title)
            .child(ui::Panel::new().inset(ui::Inset::Lg).child(config))
            .children(crate::views::backups::setup::apply_outcome(self, cx))
            .into_any_element()
    }

    fn pane(
        &self,
        page: &Entity<Self>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        if self.tab == Tab::Overview {
            return self.overview(page, true, window, cx);
        }

        let Some(module) = self.manifest(cx) else {
            return Vec::new();
        };

        match self.tab {
            Tab::Destination => destination(page, self, &module, window, cx),
            tab => vec![self.settings_pane(tab, window, cx)],
        }
    }
}

impl Render for BackupsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let strings = t(cx);
        let words = &strings.backups;
        let page = cx.entity();
        let configured = self.configured();
        let eyebrow = Servers::get(cx)
            .read(cx)
            .list()
            .iter()
            .find(|server| server.id == self.server)
            .map(|server| server.name.clone())
            .unwrap_or_default();

        let mut screen = Screen::new("backups", words.title).eyebrow(eyebrow);

        if configured {
            let page = page.clone();

            screen = screen.action(
                Button::new("backup-run-now", words.run_now)
                    .icon(IconName::HardDriveUpload)
                    .variant(ButtonVariant::Inverse)
                    .loading(self.running())
                    .disabled(self.busy())
                    .on_click(move |_, _, cx| page.update(cx, |page, cx| page.ask_name(true, cx))),
            );
        }

        let mut body: Vec<AnyElement> = Vec::new();

        if configured {
            let current = Tab::ALL
                .iter()
                .position(|tab| *tab == self.tab)
                .unwrap_or(0);
            let bar = Tab::ALL.into_iter().fold(
                TabBar::new("backup-tabs", words.tabs).selected(current),
                |bar, tab| {
                    let page = page.clone();

                    bar.child(
                        TabButton::new(
                            ElementId::Name(format!("backup-tab-{tab:?}").into()),
                            tab_title(strings, tab),
                        )
                        .vertical()
                        .selected(tab == self.tab)
                        .on_click(move |_, _, cx| page.update(cx, |page, cx| page.show(tab, cx))),
                    )
                },
            );

            body.push(
                TabbedPane::new(bar)
                    .children(self.pane(&page, window, cx))
                    .into_any_element(),
            );
        } else if self.setting_up() {
            match (self.manifest(cx), &self.draft.read(cx).state) {
                (Some(module), _) => {
                    let (page_entity, connection, draft) =
                        (page.clone(), self.connection.clone(), self.draft.clone());
                    let setup = window.use_keyed_state(
                        ElementId::Name(format!("backup-setup-{}", self.server).into()),
                        cx,
                        move |window, cx| {
                            Setup::new(page_entity, connection, draft, module, window, cx)
                        },
                    );

                    body.push(setup.into_any_element());
                }
                (None, DraftState::Failed(error)) => {
                    body.push(refused("backup-setup-refused", error, cx).into_any_element());
                }
                (None, _) => {
                    body.push(
                        SkeletonRows::new("backup-setup-reading", words.setup_title, 5)
                            .into_any_element(),
                    );
                }
            }

            body.extend(self.overview(&page, false, window, cx));
        } else {
            let docker = self.docker(cx);

            body.push(status_section(&page, &self.status, docker, cx).into_any_element());
        }

        screen
            .children(body)
            .child(div().child(name_dialog(&page, self.naming, window, cx)))
    }
}
