use data::servers::Server;
use data::ssh_config::{Origin, ssh_slug};
use gpui::{
    AppContext, Context, Entity, EventEmitter, IntoElement, ParentElement, Render, SharedString,
    Styled, Subscription, Window, div, relative,
};
use gpui_base::input::{InputEvent, InputState};
use ui::scale::u;
use ui::tokens::RADIUS_SM;
use ui::{
    ActiveTheme, Button, ButtonSize, ButtonVariant, Callout, CalloutTone, Field, FieldText,
    IconName, TextField, TypeExt,
};

use super::phrase::FieldName;
use super::setup::Changes;
use super::store::{EditState, ServersArea};
use crate::i18n::{fill, t};

/// The edit form is done with: saved and dismissed, or cancelled.
pub struct EditClosed;

/// A row's address, account and SSH name; the name applies on the spot, apart from the address changes.
pub struct RowEdit {
    area: Entity<ServersArea>,
    server: Server,
    name: Entity<InputState>,
    slug: Entity<InputState>,
    host: Entity<InputState>,
    port: Entity<InputState>,
    user: Entity<InputState>,
    _typed: Vec<Subscription>,
}

impl EventEmitter<EditClosed> for RowEdit {}

fn input(
    value: &str,
    placeholder: &str,
    window: &mut Window,
    cx: &mut Context<RowEdit>,
) -> Entity<InputState> {
    let value = value.to_owned();
    let placeholder = placeholder.to_owned();

    cx.new(move |cx| {
        let mut state = InputState::new(window, cx).placeholder(placeholder);

        state.set_value(value, window, cx);
        state
    })
}

impl RowEdit {
    pub fn new(
        area: Entity<ServersArea>,
        server: Server,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let drawn = ssh_slug(&server.name).unwrap_or_default();
        let name = input(&server.name, "", window, cx);
        let slug = input(
            server.slug.as_deref().unwrap_or_default(),
            &drawn,
            window,
            cx,
        );
        let host = input(&server.host, "", window, cx);
        let port = input(&server.port.to_string(), "", window, cx);
        let user = input(&server.user, "", window, cx);
        let typed = [&name, &slug, &host, &port, &user]
            .into_iter()
            .map(|state| {
                cx.subscribe(state, |_, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                })
            })
            .collect();

        Self {
            area,
            server,
            name,
            slug,
            host,
            port,
            user,
            _typed: typed,
        }
    }

    fn value(state: &Entity<InputState>, cx: &Context<Self>) -> String {
        state.read(cx).value().trim().to_owned()
    }

    fn changes(&self, cx: &Context<Self>) -> Changes {
        let host = Self::value(&self.host, cx);
        let port = Self::value(&self.port, cx);
        let user = Self::value(&self.user, cx);
        let slug = Self::value(&self.slug, cx);
        let typed_port = port.parse::<u32>().unwrap_or_default();

        Changes {
            host: (host != self.server.host).then_some(host),
            port: (typed_port != self.server.port).then_some(typed_port),
            user: (user != self.server.user).then_some(user),
            slug: (slug != self.server.slug.clone().unwrap_or_default()).then_some(slug),
        }
    }

    fn renamed(&self, cx: &Context<Self>) -> Option<String> {
        let name = Self::value(&self.name, cx);

        (!name.is_empty() && name != self.server.name).then_some(name)
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let changes = self.changes(cx);
        let renamed = self.renamed(cx);
        let id = self.server.id.clone();
        let changed = changes != Changes::default();

        if let Some(name) = &renamed {
            self.area.update(cx, |area, cx| area.rename(&id, name, cx));
        }

        if changed {
            self.area
                .update(cx, |area, cx| area.update(&id, &changes, cx));
        } else if renamed.is_some() {
            cx.emit(EditClosed);
        }
    }
}

impl Render for RowEdit {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let strings = t(cx);
        let words = &strings.servers;
        let colors = cx.theme().colors;
        let entity = cx.entity().downgrade();
        let id = self.server.id.clone();
        let edit = self.area.read(cx).edit.clone();

        if let EditState::Done {
            server_id,
            host_key_dropped,
        } = &edit
            && server_id == &id
        {
            let (tone, said, fix) = if *host_key_dropped {
                (
                    CalloutTone::Warn,
                    words.edit_host_key_dropped,
                    Some(words.edit_host_key_dropped_fix),
                )
            } else {
                (CalloutTone::Ok, words.edit_done, None)
            };

            return div()
                .pl(u(28.))
                .child(Callout::new(tone, said).fix(fix).dismiss(
                    strings.common.hide,
                    move |_, cx| {
                        entity.update(cx, |_, cx| cx.emit(EditClosed)).ok();
                    },
                ))
                .into_any_element();
        }

        let busy = edit == EditState::Working(id.clone());
        let refused = match &edit {
            EditState::Refused { server_id, phrase } if server_id == &id => Some(phrase.clone()),
            _ => None,
        };
        let wrong = refused.as_ref().and_then(|phrase| phrase.field());
        let problem = |field: FieldName| -> Option<SharedString> {
            refused
                .as_ref()
                .filter(|_| wrong == Some(field))
                .map(|phrase| phrase.line(strings).into())
        };
        let editable = self.server.origin == Origin::App;
        let changed = self.changes(cx) != Changes::default() || self.renamed(cx).is_some();
        let enter = |field: TextField| {
            let edit = entity.clone();

            field.on_submit(move |_, cx| {
                edit.update(cx, |edit, cx| {
                    if !busy {
                        edit.save(cx);
                    }
                })
                .ok();
            })
        };
        let typed_slug = Self::value(&self.slug, cx);
        let typed_name = Self::value(&self.name, cx);
        let ssh_name = ssh_slug(if typed_slug.is_empty() {
            &typed_name
        } else {
            &typed_slug
        });

        let mut form = div()
            .flex()
            .flex_col()
            .gap_4()
            .rounded(u(RADIUS_SM))
            .border_1()
            .border_color(colors.line)
            .bg(colors.sunken)
            .p_4()
            .child(
                Field::new(
                    words.field_name,
                    enter(
                        TextField::line(&self.name)
                            .text(FieldText::Prose)
                            .disabled(busy),
                    ),
                )
                .required(true),
            );

        if editable {
            let mut slug = Field::new(
                words.field_ssh_name,
                enter(
                    TextField::line(&self.slug)
                        .wrong(wrong == Some(FieldName::Slug))
                        .disabled(busy),
                ),
            )
            .problem(problem(FieldName::Slug));

            if let Some(ssh_name) = ssh_name {
                slug = slug.help(fill(words.field_ssh_name_help, &[("name", &ssh_name)]));
            }

            form = form.child(slug).child(
                div()
                    .flex()
                    .gap_3()
                    .child(
                        div().w(relative(0.5)).child(
                            Field::new(
                                words.field_host,
                                enter(
                                    TextField::line(&self.host)
                                        .wrong(wrong == Some(FieldName::Host))
                                        .disabled(busy),
                                ),
                            )
                            .required(true)
                            .problem(problem(FieldName::Host)),
                        ),
                    )
                    .child(
                        div().flex_1().child(
                            Field::new(
                                words.field_port,
                                enter(
                                    TextField::line(&self.port)
                                        .wrong(wrong == Some(FieldName::Port))
                                        .disabled(busy),
                                ),
                            )
                            .required(true)
                            .problem(problem(FieldName::Port)),
                        ),
                    )
                    .child(
                        div().flex_1().child(
                            Field::new(
                                words.field_user,
                                enter(
                                    TextField::line(&self.user)
                                        .wrong(wrong == Some(FieldName::User))
                                        .disabled(busy),
                                ),
                            )
                            .required(true)
                            .problem(problem(FieldName::User)),
                        ),
                    ),
            );
        }

        if let Some(phrase) = refused.as_ref().filter(|_| wrong.is_none()) {
            let (message, fix) = phrase.said(strings);

            form = form.child(
                div()
                    .text_small()
                    .line_height(relative(1.625))
                    .text_color(colors.danger)
                    .child(message)
                    .children(fix.map(|fix| div().text_color(colors.ink_3).child(fix))),
            );
        }

        if editable {
            form = form.child(
                div()
                    .text_small()
                    .line_height(relative(1.625))
                    .text_color(colors.ink_3)
                    .child(words.edit_note),
            );
        }

        let save = entity.clone();
        let cancel = entity;

        form.child(
            div()
                .flex()
                .items_center()
                .justify_end()
                .gap_2()
                .child(
                    Button::new(format!("server-edit-{id}-cancel"), strings.common.cancel)
                        .variant(ButtonVariant::Discreet)
                        .size(ButtonSize::Sm)
                        .disabled(busy)
                        .on_click(move |_, _, cx| {
                            cancel.update(cx, |_, cx| cx.emit(EditClosed)).ok();
                        }),
                )
                .child(
                    Button::new(format!("server-edit-{id}-save"), words.edit_save)
                        .icon(IconName::Check)
                        .variant(ButtonVariant::Inverse)
                        .size(ButtonSize::Sm)
                        .disabled(!changed)
                        .loading(busy)
                        .on_click(move |_, _, cx| {
                            save.update(cx, |edit, cx| edit.save(cx)).ok();
                        }),
                ),
        )
        .into_any_element()
    }
}
