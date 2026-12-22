use std::path::PathBuf;

use data::ssh_config::ssh_slug;
use gpui::{
    AppContext, Context, Entity, EventEmitter, IntoElement, ParentElement, PathPromptOptions,
    Render, SharedString, Styled, Subscription, Task, Window, div, relative,
};
use gpui_base::input::{InputEvent, InputState};
use ui::scale::u;
use ui::{
    ActiveTheme, Button, ButtonVariant, Callout, CalloutTone, Field, FieldText, IconName, Inset,
    Panel, RadioGroup, RadioOption, Select, TextField, TypeExt,
};

use super::access::{Access, Knock, Reach};
use super::phrase::FieldName;
use super::reach_notice::ReachNotice;
use super::setup::{Draft, KeyChoice};
use super::store::{Addition, ServersArea};
use crate::i18n::{fill, locale, t};

const DEFAULT_PORT: &str = "22";
const PORT_MAX: u32 = 65_535;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Generate,
    Import,
    System,
}

impl Mode {
    const ALL: [Self; 3] = [Self::Generate, Self::Import, Self::System];

    fn slug(self) -> &'static str {
        match self {
            Self::Generate => "generate",
            Self::Import => "import",
            Self::System => "system",
        }
    }
}

/// Not a lenient parse, which would read "22abc" as 22.
pub fn port_of(typed: &str) -> Option<u32> {
    let text = typed.trim();

    if text.is_empty() || !text.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }

    text.parse::<u32>()
        .ok()
        .filter(|port| (1..=PORT_MAX).contains(port))
}

/// The form was left without adding anything.
pub struct FormCancelled;

/// The password lives only in this form, until it is sent.
pub struct AddForm {
    area: Entity<ServersArea>,
    mode: Mode,
    name: Entity<InputState>,
    slug: Entity<InputState>,
    host: Entity<InputState>,
    port: Entity<InputState>,
    user: Entity<InputState>,
    password: Entity<InputState>,
    file: Option<PathBuf>,
    system_host: String,
    reach: Option<Reach>,
    testing: Option<Task<()>>,
    /// The first server of all has nowhere to go back to.
    cancellable: bool,
    _typed: Vec<Subscription>,
}

impl EventEmitter<FormCancelled> for AddForm {}

fn input(
    value: &str,
    placeholder: &str,
    masked: bool,
    window: &mut Window,
    cx: &mut Context<AddForm>,
) -> Entity<InputState> {
    let value = value.to_owned();
    let placeholder = placeholder.to_owned();

    cx.new(move |cx| {
        let mut state = InputState::new(window, cx)
            .placeholder(placeholder)
            .masked(masked);

        state.set_value(value, window, cx);
        state
    })
}

impl AddForm {
    pub fn new(
        area: Entity<ServersArea>,
        cancellable: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let words = &t(cx).servers;
        let system_host = area
            .read(cx)
            .system_hosts
            .first()
            .cloned()
            .unwrap_or_default();

        let name = input("", words.add_name_placeholder, false, window, cx);
        let slug = input("", "", false, window, cx);
        let host = input("", "203.0.113.10", false, window, cx);
        let port = input(DEFAULT_PORT, DEFAULT_PORT, false, window, cx);
        let user = input("root", words.add_user_placeholder, false, window, cx);
        let password = input("", "", true, window, cx);

        let mut typed = Vec::new();

        // A reach result describes the address typed then; a new one is untested.
        for state in [&host, &port] {
            typed.push(cx.subscribe(state, |form, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    form.reach = None;
                    cx.notify();
                }
            }));
        }

        for state in [&name, &slug, &user, &password] {
            typed.push(cx.subscribe(state, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }));
        }

        Self {
            area,
            mode: Mode::Generate,
            name,
            slug,
            host,
            port,
            user,
            password,
            file: None,
            system_host,
            reach: None,
            testing: None,
            cancellable,
            _typed: typed,
        }
    }

    fn value(state: &Entity<InputState>, cx: &Context<Self>) -> String {
        state.read(cx).value().to_string()
    }

    /// An alias of `~/.ssh/config` carries its own port in that file.
    fn port_number(&self, cx: &Context<Self>) -> Option<u32> {
        if self.mode == Mode::System {
            return Some(22);
        }

        port_of(&Self::value(&self.port, cx))
    }

    fn asks_password(&self) -> bool {
        matches!(
            self.reach,
            Some(Reach::Reached {
                access: Access::Password,
                ..
            })
        )
    }

    /// A `~/.ssh/config` alias keeps its address in a file this window does not read.
    fn testable(&self, cx: &Context<Self>) -> bool {
        self.mode != Mode::System
            && !Self::value(&self.host, cx).trim().is_empty()
            && self.port_number(cx).is_some()
            && !Self::value(&self.user, cx).trim().is_empty()
    }

    fn ready(&self, cx: &Context<Self>) -> bool {
        if self.mode == Mode::System {
            return !self.system_host.is_empty();
        }

        !Self::value(&self.host, cx).trim().is_empty()
            && !Self::value(&self.user, cx).trim().is_empty()
            && (self.mode != Mode::Import || self.file.is_some())
            && (!self.asks_password() || !Self::value(&self.password, cx).is_empty())
    }

    fn submittable(&self, cx: &Context<Self>) -> bool {
        let untested = self.testable(cx) && self.reach.is_none();

        self.ready(cx) && self.port_number(cx).is_some() && !untested
    }

    fn pick_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        self.reach = None;
        self.mode = mode;
        cx.notify();
    }

    fn pick_file(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });

        cx.spawn(async move |form, cx| {
            if let Ok(Ok(Some(mut paths))) = picked.await
                && let Some(path) = paths.pop()
            {
                let _ = form.update(cx, |form, cx| {
                    form.reach = None;
                    form.file = Some(path);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn test(&mut self, cx: &mut Context<Self>) {
        let Some(port) = self.port_number(cx) else {
            return;
        };

        let target = Knock {
            host: Self::value(&self.host, cx).trim().to_owned(),
            port,
            user: Self::value(&self.user, cx).trim().to_owned(),
            key_file: self.file.clone().filter(|_| self.mode == Mode::Import),
        };
        let knocked = self.area.update(cx, |area, cx| area.knock(target, cx));

        self.testing = Some(cx.spawn(async move |form, cx| {
            let reach = knocked.await;

            let _ = form.update(cx, |form, cx| {
                form.reach = Some(reach);
                form.testing = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(port) = self.port_number(cx) else {
            return;
        };

        let key = match self.mode {
            Mode::Generate => KeyChoice::Generate,
            Mode::Import => KeyChoice::Import {
                file: self.file.clone().unwrap_or_default(),
            },
            Mode::System => KeyChoice::System {
                host: self.system_host.clone(),
            },
        };
        let password = self
            .asks_password()
            .then(|| Self::value(&self.password, cx));
        let draft = Draft {
            name: Self::value(&self.name, cx),
            slug: Self::value(&self.slug, cx),
            host: Self::value(&self.host, cx),
            port,
            user: Self::value(&self.user, cx),
            key,
        };

        self.password
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.area
            .update(cx, |area, cx| area.add(draft, password, cx));
    }
}

impl Render for AddForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let strings = t(cx);
        let words = &strings.servers;
        let colors = cx.theme().colors;
        let entity = cx.entity().downgrade();

        let (busy, error) = match &self.area.read(cx).addition {
            Addition::Adding => (true, None),
            Addition::Failed(phrase) => (false, Some(phrase.clone())),
            Addition::Idle | Addition::Added { .. } => (false, None),
        };
        let asks_password = self.asks_password();
        let refused = error.as_ref().and_then(|phrase| match phrase.field() {
            Some(FieldName::KeyFile) if self.mode == Mode::Import => Some(FieldName::KeyFile),
            Some(FieldName::Password) if asks_password => Some(FieldName::Password),
            _ => None,
        });
        let refusal_at = |field: FieldName| -> Option<SharedString> {
            error
                .as_ref()
                .filter(|_| refused == Some(field))
                .map(|phrase| phrase.line(strings).into())
        };

        let typed_port = Self::value(&self.port, cx);
        let port_problem = (self.mode != Mode::System
            && !typed_port.trim().is_empty()
            && port_of(&typed_port).is_none())
        .then(|| fill(words.add_port_problem, &[("max", &PORT_MAX.to_string())]));

        let testable = self.testable(cx);
        let untested = testable && self.reach.is_none();
        let submittable = self.submittable(cx);
        let enter = |field: TextField| {
            let form = entity.clone();

            field.on_submit(move |window, cx| {
                form.update(cx, |form, cx| {
                    if form.submittable(cx) {
                        form.submit(window, cx);
                    }
                })
                .ok();
            })
        };
        let manual = matches!(
            self.reach,
            Some(Reach::Failed(_))
                | Some(Reach::Reached {
                    access: Access::Manual(_),
                    ..
                })
        );

        let modes = Mode::ALL.into_iter().fold(
            RadioGroup::cards("servers-add-mode", words.add_modes, self.mode.slug()),
            |group, mode| {
                let (icon, title, detail) = match mode {
                    Mode::Generate => (
                        IconName::KeyRound,
                        words.mode_generate_title,
                        words.mode_generate_detail,
                    ),
                    Mode::Import => (
                        IconName::FileKey2,
                        words.mode_import_title,
                        words.mode_import_detail,
                    ),
                    Mode::System => (
                        IconName::Server,
                        words.mode_system_title,
                        words.mode_system_detail,
                    ),
                };
                let option = RadioOption::new(mode.slug(), title)
                    .icon(icon)
                    .detail(detail);

                group.option(if mode == Mode::Generate {
                    option.note(words.add_recommended)
                } else {
                    option
                })
            },
        );
        let picked = entity.clone();
        let modes = modes.on_change(move |value, _, cx| {
            if let Some(mode) = Mode::ALL
                .into_iter()
                .find(|mode| mode.slug() == value.as_ref())
            {
                picked.update(cx, |form, cx| form.pick_mode(mode, cx)).ok();
            }
        });

        let mut fields = div().grid().grid_cols(2).gap(u(20.)).child(half(Field::new(
            words.add_name_label,
            enter(TextField::line(&self.name).text(FieldText::Prose)),
        )));

        if self.mode == Mode::System {
            let hosts = &self.area.read(cx).system_hosts;
            let help = if hosts.is_empty() {
                words.add_no_hosts.to_owned()
            } else {
                locale(cx).plural(words.add_hosts_read, hosts.len())
            };
            let chosen = entity.clone();
            let select = hosts
                .iter()
                .fold(
                    Select::new(
                        "servers-add-system-host",
                        words.add_system_host_label,
                        self.system_host.clone(),
                    ),
                    |select, host| select.option(host.clone(), host.clone()),
                )
                .on_change(move |value, _, cx| {
                    let value = value.to_string();

                    chosen
                        .update(cx, |form, cx| {
                            form.system_host = value;
                            cx.notify();
                        })
                        .ok();
                });

            fields = fields.child(half(
                Field::new(words.add_system_host_label, select)
                    .required(true)
                    .help(help),
            ));
        } else {
            let typed_slug = Self::value(&self.slug, cx);
            let typed_name = Self::value(&self.name, cx);
            let ssh_name = ssh_slug(if typed_slug.trim().is_empty() {
                &typed_name
            } else {
                &typed_slug
            });
            let mut slug = Field::new(words.field_ssh_name, enter(TextField::line(&self.slug)));

            if let Some(ssh_name) = ssh_name {
                slug = slug.help(fill(words.field_ssh_name_help, &[("name", &ssh_name)]));
            }

            fields = fields
                .child(half(slug))
                .child(half(
                    Field::new(words.field_address, enter(TextField::line(&self.host)))
                        .required(true)
                        .help(words.add_address_help),
                ))
                .child(half(
                    Field::new(
                        words.add_port_label,
                        enter(TextField::line(&self.port).wrong(port_problem.is_some())),
                    )
                    .help(words.add_port_help)
                    .problem(port_problem),
                ))
                .child(half(
                    Field::new(words.add_user_label, enter(TextField::line(&self.user)))
                        .required(true)
                        .help(words.add_user_help),
                ));
        }

        let mut form = Panel::new()
            .inset(Inset::Lg)
            .child(
                div()
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(colors.ink)
                    .child(words.add_server),
            )
            .child(div().mt(u(20.)).child(modes))
            .child(div().mt(u(20.)).child(fields));

        if self.mode == Mode::Import {
            let pick = entity.clone();
            let chosen = self.file.as_ref().map_or_else(
                || words.add_no_file.to_owned(),
                |file| file.display().to_string(),
            );

            form = form.child(
                div().mt(u(20.)).child(
                    Field::new(
                        words.add_key_file_label,
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Button::new("servers-add-pick-file", words.add_pick_file)
                                    .icon(IconName::FileKey2)
                                    .on_click(move |_, _, cx| {
                                        pick.update(cx, |form, cx| form.pick_file(cx)).ok();
                                    }),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_data()
                                    .text_small()
                                    .text_color(colors.ink_3)
                                    .child(chosen),
                            ),
                    )
                    .problem(refusal_at(FieldName::KeyFile)),
                ),
            );
        }

        if let Some(reach) = self.reach.clone() {
            form = form.child(div().mt(u(20.)).child(ReachNotice::new(reach)));
        }

        if asks_password {
            let problem = refusal_at(FieldName::Password);

            form = form.child(
                div().mt(u(20.)).max_w(u(384.)).child(
                    Field::new(
                        words.add_password_label,
                        enter(TextField::line(&self.password).wrong(problem.is_some())),
                    )
                    .required(true)
                    .help(words.add_password_help)
                    .problem(problem),
                ),
            );
        }

        if let Some(phrase) = error.as_ref().filter(|_| refused.is_none()) {
            let (message, fix) = phrase.said(strings);

            form = form.child(
                div()
                    .mt(u(20.))
                    .child(Callout::new(CalloutTone::Danger, message).fix(fix).bare()),
            );
        }

        let label = if busy {
            if asks_password {
                words.add_installing
            } else {
                words.add_preparing
            }
        } else if asks_password {
            words.add_submit_with_password
        } else if manual {
            words.add_submit_anyway
        } else {
            words.add_submit
        };

        let test = entity.clone();
        let submit = entity.clone();
        let cancel = entity;

        form.child(
            div()
                .mt(u(20.))
                .flex()
                .flex_wrap()
                .items_center()
                .justify_end()
                .gap_2()
                .children(self.cancellable.then(|| {
                    Button::new("servers-add-cancel", strings.common.cancel)
                        .variant(ButtonVariant::Discreet)
                        .on_click(move |_, _, cx| {
                            cancel.update(cx, |_, cx| cx.emit(FormCancelled)).ok();
                        })
                }))
                .children(testable.then(|| {
                    Button::new(
                        "servers-add-test",
                        if self.reach.is_some() {
                            words.add_retest
                        } else {
                            words.add_test
                        },
                    )
                    .icon(IconName::PlugZap)
                    .variant(if untested {
                        ButtonVariant::Inverse
                    } else {
                        ButtonVariant::Default
                    })
                    .loading(self.testing.is_some())
                    .on_click(move |_, _, cx| {
                        test.update(cx, |form, cx| form.test(cx)).ok();
                    })
                }))
                .children((!untested).then(|| {
                    Button::new("servers-add-submit", label)
                        .icon(IconName::Plus)
                        .variant(ButtonVariant::Inverse)
                        .disabled(!submittable)
                        .loading(busy)
                        .on_click(move |_, window, cx| {
                            submit.update(cx, |form, cx| form.submit(window, cx)).ok();
                        })
                })),
        )
        .line_height(relative(1.5))
    }
}

/// One cell of the form's two-column grid.
fn half(field: impl IntoElement) -> gpui::Div {
    div().min_w_0().child(field)
}

#[cfg(test)]
mod tests {
    use super::port_of;

    #[test]
    fn a_port_is_a_whole_number_in_range_and_nothing_else() {
        assert_eq!(port_of(" 2222 "), Some(2222));
        assert_eq!(port_of("22abc"), None);
        assert_eq!(port_of("0"), None);
        assert_eq!(port_of("65536"), None);
        assert_eq!(port_of(""), None);
    }
}
