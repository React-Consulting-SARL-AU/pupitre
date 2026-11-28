use std::collections::{BTreeMap, BTreeSet};

use gpui::{
    AppContext, Context, Entity, EventEmitter, Focusable, IntoElement, ParentElement, Render,
    SharedString, Styled, Subscription, Window, div,
};
use gpui_base::input::{InputEvent, InputState};
use serde_json::Value;
use ui::scale::{on, u};
use ui::tokens::SPACE_GUTTER;
use ui::{ActionBar, Button, ButtonVariant, Callout, CalloutTone, IconName};

use crate::i18n::{self, t};
use crate::views::catalog::screen::Action;
use crate::views::catalog::store::Catalog;
use crate::views::catalog::validate::Problem;
use crate::views::scaffold::Screen;

/// The index sits beside the form on a wide window, above it otherwise, as Electron's `lg` grid.
const WIDE: f32 = 1024.;
const INDEX_WIDTH: f32 = 208.;

pub enum ConfigEvent {
    Back,
    Install,
}

/// Where a typed line goes: a value of the form, a rank of a list, or the vault.
#[derive(Clone)]
pub(super) enum Binding {
    Text,
    Number,
    /// What the empty line says: saved, kept by the server, or to paste.
    Secret(String),
    Item(usize),
}

/// The configuration step: one chosen service at a time, its asked fields first, the rest folded.
pub struct ConfigScreen {
    server_name: Option<SharedString>,
    /// Only these services, for a replay that must ask a secret again.
    only: Option<Vec<String>>,
    submit_label: Option<SharedString>,
    back: bool,
    action: Option<Action>,
    plain: bool,
    notice: Option<SharedString>,
    pub(super) store: Entity<Catalog>,
    pub(super) open: Option<String>,
    /// Modules whose advanced fold the reader opened.
    pub(super) advanced: BTreeSet<String>,
    /// A generated secret shown once, kept here only while the screen lives.
    pub(super) shown: BTreeMap<String, String>,
    inputs: BTreeMap<String, Entity<InputState>>,
    subscriptions: Vec<Subscription>,
    /// Inside another page's section: the fields alone, no frame, index or bar of its own.
    pub(super) embedded: bool,
    /// Only these fields of the service, for a page that spreads one configuration over several tabs.
    pub(super) fields: Option<Vec<String>>,
}

impl EventEmitter<ConfigEvent> for ConfigScreen {}

impl ConfigScreen {
    pub fn new(server_name: Option<SharedString>, cx: &mut Context<Self>) -> Self {
        let store = Catalog::get(cx);

        Self::over(store, server_name, cx)
    }

    /// The fields of the one service `store` holds, drawn bare for the page that embeds them.
    pub fn embedded(
        store: Entity<Catalog>,
        fields: Option<Vec<String>>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            embedded: true,
            fields,
            ..Self::over(store, None, cx)
        }
    }

    fn over(
        store: Entity<Catalog>,
        server_name: Option<SharedString>,
        cx: &mut Context<Self>,
    ) -> Self {
        let observed = cx.observe(&store, |_, _, cx| cx.notify());

        Self {
            embedded: false,
            fields: None,
            server_name,
            only: None,
            submit_label: None,
            back: true,
            action: None,
            plain: false,
            notice: None,
            store,
            open: None,
            advanced: BTreeSet::new(),
            shown: BTreeMap::new(),
            inputs: BTreeMap::new(),
            subscriptions: vec![observed],
        }
    }

    pub fn set_only(&mut self, modules: Option<Vec<String>>) {
        self.open = modules
            .as_ref()
            .and_then(|modules| modules.first().cloned());
        self.only = modules;
    }

    pub fn set_submit_label(&mut self, label: impl Into<SharedString>) {
        self.submit_label = Some(label.into());
    }

    /// A replay cannot go back to the catalogue: the selection it would show is not this run's.
    pub fn set_back(&mut self, back: bool) {
        self.back = back;
    }

    pub fn set_action(&mut self, action: Action) {
        self.action = Some(action);
    }

    /// Inside the onboarding's frame: the header sits on the page, with no band of its own.
    pub fn set_plain(&mut self) {
        self.plain = true;
    }

    /// Why only some services are asked again, above the form.
    pub fn set_notice(&mut self, notice: Option<SharedString>) {
        self.notice = notice;
    }

    /// The services asked here, in the catalogue's order the selection keeps.
    pub(super) fn asked(&self, cx: &gpui::App) -> Vec<String> {
        self.store
            .read(cx)
            .selected
            .iter()
            .filter(|id| self.only.as_ref().is_none_or(|only| only.contains(id)))
            .cloned()
            .collect()
    }

    pub(super) fn mine(&self, problems: Vec<Problem>) -> Vec<Problem> {
        problems
            .into_iter()
            .filter(|one| {
                self.only
                    .as_ref()
                    .is_none_or(|only| only.contains(&one.module))
            })
            .collect()
    }

    pub(super) fn current(&self, asked: &[String]) -> Option<usize> {
        if asked.is_empty() {
            return None;
        }

        Some(
            self.open
                .as_ref()
                .and_then(|open| asked.iter().position(|id| id == open))
                .unwrap_or(0),
        )
    }

    pub(super) fn show(&mut self, module: &str, cx: &mut Context<Self>) {
        self.open = Some(module.to_owned());
        cx.notify();
    }

    /// The refused field takes focus once its service is the one on screen.
    fn go_to(&mut self, problem: Option<&Problem>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(problem) = problem else {
            return;
        };

        self.show(&problem.module, cx);

        let key = format!("{}.{}", problem.module, problem.field);
        let input = self
            .inputs
            .iter()
            .find(|(name, _)| **name == key || name.starts_with(&format!("{key}.")))
            .map(|(_, input)| input.clone());

        if let Some(input) = input {
            window.focus(&input.read(cx).focus_handle(cx), cx);
        }
    }

    /// One editing state per field or list rank, typed into once and read back from the store.
    pub(super) fn input(
        &mut self,
        module: &str,
        key: &str,
        binding: Binding,
        initial: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        let name = format!("{module}.{key}");

        if let Some(input) = self.inputs.get(&name) {
            return input.clone();
        }

        let placeholder = match &binding {
            Binding::Secret(placeholder) => Some(placeholder.clone()),
            _ => None,
        };
        let input = cx.new(|cx| {
            let mut state = InputState::new(window, cx).masked(placeholder.is_some());

            if let Some(placeholder) = placeholder {
                state = state.placeholder(placeholder);
            }

            state.set_value(initial, window, cx);
            state
        });
        let (module, key) = (module.to_owned(), key.to_owned());
        let subscription = cx.subscribe_in(&input, window, move |screen, input, event, _, cx| {
            if !matches!(event, InputEvent::Change) {
                return;
            }

            let typed = input.read(cx).value().to_string();

            screen.typed(&module, &key, &binding, typed, cx);
        });

        self.subscriptions.push(subscription);
        self.inputs.insert(name, input.clone());
        input
    }

    fn typed(
        &mut self,
        module: &str,
        key: &str,
        binding: &Binding,
        typed: String,
        cx: &mut Context<Self>,
    ) {
        match binding {
            Binding::Text => self.store.update(cx, |store, cx| {
                store.set_value(module, key, Value::String(typed), cx)
            }),
            Binding::Number => {
                let number = typed.trim().parse::<i64>().map_or(Value::Null, Value::from);

                self.store
                    .update(cx, |store, cx| store.set_value(module, key, number, cx));
            }
            Binding::Secret(_) => self
                .store
                .update(cx, |store, cx| store.set_secret(module, key, &typed, cx)),
            Binding::Item(index) => {
                let (root, _) = key.rsplit_once('.').unwrap_or((key, ""));
                let mut items = self.items(module, root, cx);

                if *index >= items.len() {
                    items.resize(index + 1, String::new());
                }

                items[*index] = typed;
                self.set_items(module, root, items, cx);
            }
        }
    }

    pub(super) fn items(&self, module: &str, key: &str, cx: &gpui::App) -> Vec<String> {
        self.store
            .read(cx)
            .values
            .get(module)
            .and_then(|values| values.get(key))
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .map(|item| item.as_str().unwrap_or_default().to_owned())
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(super) fn set_items(
        &mut self,
        module: &str,
        key: &str,
        items: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        let list = Value::Array(items.into_iter().map(Value::String).collect());

        self.store
            .update(cx, |store, cx| store.set_value(module, key, list, cx));
    }

    /// A removed rank shifts the ones after it, so their editing states are drawn again from the values.
    pub(super) fn forget_items(&mut self, module: &str, key: &str) {
        let prefix = format!("{module}.{key}.");

        self.inputs.retain(|name, _| !name.starts_with(&prefix));
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let left = self.mine(self.store.read(cx).problems());

        if let Some(first) = left.first().cloned() {
            self.store.update(cx, |store, cx| store.attempt(cx));
            self.go_to(Some(&first), window, cx);
            return;
        }

        let asked = self.asked(cx);
        let screen = cx.entity().downgrade();

        self.store.update(cx, |store, cx| {
            store.check(asked, cx, move |_, refused, cx| {
                let _ = screen.update(cx, |screen, cx| match refused.first() {
                    Some(first) => screen.show(&first.module, cx),
                    None => cx.emit(ConfigEvent::Install),
                });
            });
        });
    }

    fn bar(
        &self,
        index: usize,
        total: usize,
        left: &[Problem],
        cx: &mut Context<Self>,
    ) -> ActionBar {
        let words = &t(cx).config;
        let checking = self.store.read(cx).checking();
        let last = index + 1 >= total;
        let asked = self.asked(cx);
        let note = if checking {
            words.checking.to_owned()
        } else if left.is_empty() {
            words.ready.to_owned()
        } else {
            i18n::locale(cx).plural(words.remaining, left.len())
        };
        let mut bar = ActionBar::new().note(note);

        if index > 0 {
            let previous = asked[index - 1].clone();

            bar = bar.child(
                Button::new("config-previous", words.previous)
                    .icon(IconName::ArrowLeft)
                    .variant(ButtonVariant::Discreet)
                    .on_click(cx.listener(move |screen, _, _, cx| screen.show(&previous, cx))),
            );
        }

        if index == 0 && self.back {
            bar = bar.child(
                Button::new("config-back", words.back)
                    .icon(IconName::ArrowLeft)
                    .variant(ButtonVariant::Discreet)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ConfigEvent::Back))),
            );
        }

        if !last {
            let next = asked[index + 1].clone();

            bar = bar.child(
                Button::new("config-next", words.next)
                    .icon(IconName::ArrowRight)
                    .variant(if left.is_empty() {
                        ButtonVariant::Default
                    } else {
                        ButtonVariant::Inverse
                    })
                    .on_click(cx.listener(move |screen, _, _, cx| screen.show(&next, cx))),
            );
        }

        let mut install = Button::new(
            "config-install",
            self.submit_label
                .clone()
                .unwrap_or_else(|| words.install.into()),
        )
        .icon(IconName::Download)
        .loading(checking)
        .variant(if left.is_empty() || last {
            ButtonVariant::Inverse
        } else {
            ButtonVariant::Default
        })
        .on_click(cx.listener(|screen, _, window, cx| screen.submit(window, cx)));

        if !left.is_empty() {
            install = install.hint(words.remaining_go_to);
        }

        bar.child(install)
    }
}

impl Render for ConfigScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let words = &t(cx).config;
        let asked = self.asked(cx);
        let left = self.mine(self.store.read(cx).problems());
        let marked = self.mine(self.store.read(cx).shown());
        let index = self.current(&asked);
        let wide = window.viewport_size().width >= on(WIDE, window);

        if self.embedded {
            let group = asked
                .first()
                .cloned()
                .map(|module| self.module_group(&module, 0, 1, &marked, window, cx));

            return div().children(group).into_any_element();
        }

        let names: Vec<(String, String)> = asked
            .iter()
            .map(|id| (id.clone(), self.store.read(cx).name_of(id)))
            .collect();
        let nav = self.index(&names, index, &left, &marked, wide, cx);
        let group = index.map(|index| {
            let module = asked[index].clone();

            self.module_group(&module, index, asked.len(), &marked, window, cx)
        });

        let content = if wide {
            div()
                .flex()
                .items_start()
                .gap(u(SPACE_GUTTER))
                .child(div().flex_none().w(u(INDEX_WIDTH)).child(nav))
                .child(div().flex_1().min_w_0().children(group))
        } else {
            div()
                .flex()
                .flex_col()
                .gap(u(SPACE_GUTTER))
                .child(nav)
                .children(group)
        };

        let eyebrow = self
            .server_name
            .clone()
            .unwrap_or_else(|| words.this_server.into());
        let notice = self
            .notice
            .clone()
            .map(|notice| Callout::new(CalloutTone::Info, notice));
        let mut screen = Screen::new("config", words.title)
            .column()
            .eyebrow(eyebrow)
            .children(notice)
            .child(content)
            .footer(self.bar(index.unwrap_or(0), asked.len(), &left, cx));

        if self.plain {
            screen = screen.plain();
        }

        if let Some(action) = &self.action {
            screen = screen.action(action(window, cx));
        }

        screen.into_any_element()
    }
}

impl ConfigScreen {
    pub(super) fn problems_of(
        &self,
        module: &str,
        marked: &[Problem],
        cx: &gpui::App,
    ) -> Vec<(String, String)> {
        let locale = i18n::locale(cx);

        marked
            .iter()
            .filter(|one| one.module == module)
            .map(|one| (one.field.clone(), super::problem::problem_text(locale, one)))
            .collect()
    }
}
