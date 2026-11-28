use gpui::{
    AnyElement, App, Context, Entity, IntoElement, ParentElement, SharedString, Styled, Window, div,
};
use gpui_base::input::{InputState, TextareaState};
use ui::scale::u;
use ui::{
    ActionBar, Button, ButtonVariant, CheckBox, CheckLine, Combobox, Field, FieldText, Inset, Look,
    NumberField, Panel, RadioGroup, RadioOption, RequiredLegend, Section, Select, ServiceLogo,
    Switch, SwitchLine, TextField, Tone,
};

use super::{Gallery, id, row};

const WIDTH: f32 = 320.;

fn line_state(
    key: &'static str,
    value: &'static str,
    masked: bool,
    window: &mut Window,
    cx: &mut Context<Gallery>,
) -> Entity<InputState> {
    window.use_keyed_state(key, cx, move |window, cx| {
        let mut state = InputState::new(window, cx)
            .placeholder("web-api")
            .masked(masked);

        state.set_value(value, window, cx);
        state
    })
}

/// A change handler that writes the picked value into the gallery, so the control shows it back.
pub(super) fn keep(
    cx: &mut Context<Gallery>,
    write: impl Fn(&mut Gallery, SharedString) + 'static,
) -> impl Fn(&SharedString, &mut Window, &mut App) + 'static {
    let gallery = cx.entity().downgrade();

    move |next, _, cx| {
        let next = next.clone();

        gallery
            .update(cx, |gallery, cx| {
                write(gallery, next);
                cx.notify();
            })
            .ok();
    }
}

fn sized(control: impl IntoElement) -> gpui::Div {
    div().w(u(WIDTH)).child(control)
}

impl Gallery {
    pub(super) fn text_fields(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let looks = [
            ("rest", "", Look::Live, false),
            ("filled", "web-api", Look::Live, false),
            ("hover", "web-api", Look::Hover, false),
            ("focused", "web-api", Look::Focused, false),
            ("disabled", "web-api", Look::Live, true),
        ];
        let mut panel = Panel::new().inset(Inset::Lg).gap_3();

        for (caption, value, look, disabled) in looks {
            let state = line_state(caption, value, false, window, cx);

            panel = panel.child(
                row(caption, cx)
                    .child(sized(TextField::line(&state).look(look).disabled(disabled))),
            );
        }

        let wrong = line_state("wrong", "web api", false, window, cx);
        let address = line_state("prefix", "pupitre.studio", false, window, cx);
        let secret = line_state("password", "hunter2", true, window, cx);
        let port = line_state("number", "3000", false, window, cx);
        let notes = window.use_keyed_state("textarea", cx, |window, cx| {
            let mut state = TextareaState::new(window, cx).auto_grow(2, 8);

            state.set_value("Two lines\nof prose", window, cx);
            state
        });

        let panel = panel
            .child(row("wrong", cx).child(sized(TextField::line(&wrong).wrong(true))))
            .child(row("prefix", cx).child(sized(
                TextField::line(&address).prefix("https://").suffix("/"),
            )))
            .child(row("password", cx).child(sized(TextField::line(&secret))))
            .child(
                row("textarea", cx).child(sized(TextField::lines(&notes).text(FieldText::Prose))),
            )
            .child(
                row("number", cx).child(div().w(u(160.)).child(NumberField::new(
                    &port,
                    "Lower the port",
                    "Raise the port",
                ))),
            )
            .child(
                row("number wrong", cx).child(div().w(u(160.)).child(
                    NumberField::new(&port, "Lower the port", "Raise the port").wrong(true),
                )),
            )
            .child(row("number off", cx).child(div().w(u(160.)).child(
                NumberField::new(&port, "Lower the port", "Raise the port").disabled(true),
            )));

        Section::new("TextField · NumberField")
            .child(panel)
            .into_any_element()
    }

    pub(super) fn fields(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let name = line_state("field-name", "web api", false, window, cx);
        let host = line_state("field-host", "", false, window, cx);

        let panel = Panel::new()
            .inset(Inset::Lg)
            .gap_6()
            .child(sized(
                Field::new("Project name", TextField::line(&name).wrong(true))
                    .required(true)
                    .help("Letters, digits and dashes")
                    .problem(Some("No spaces in a name")),
            ))
            .child(sized(
                Field::new("Host", TextField::line(&host))
                    .help("Leave empty to use the server's address"),
            ))
            .child(RequiredLegend::new("Required fields"));

        let bars = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                ActionBar::new()
                    .note("The project restarts once it is saved")
                    .child(Button::new("bar-cancel", "Cancel").variant(ButtonVariant::Discreet))
                    .child(Button::new("bar-save", "Save").variant(ButtonVariant::Inverse)),
            )
            .child(
                ActionBar::new()
                    .note("Port 3010 is held by intranet/client")
                    .tone(Tone::Danger)
                    .child(
                        Button::new("bar-save-refused", "Save")
                            .variant(ButtonVariant::Inverse)
                            .disabled(true),
                    ),
            );

        Section::new("Field · RequiredLegend · ActionBar")
            .child(panel)
            .child(bars)
            .into_any_element()
    }

    pub(super) fn toggles(&self, cx: &mut Context<Self>) -> AnyElement {
        let looks = [
            ("rest", Look::Live, false),
            ("hover", Look::Hover, false),
            ("focused", Look::Focused, false),
            ("disabled", Look::Live, true),
        ];
        let mut panel = Panel::new().inset(Inset::Lg).gap_3();

        for (caption, look, disabled) in looks {
            let mut line = row(caption, cx);

            for checked in [false, true] {
                let state = if checked { "on" } else { "off" };

                line = line
                    .child(
                        Switch::new(id(&["switch", caption, state]), caption, checked)
                            .look(look)
                            .disabled(disabled),
                    )
                    .child(
                        CheckBox::new(id(&["check", caption, state]), caption, checked)
                            .look(look)
                            .disabled(disabled),
                    );
            }

            panel = panel.child(line);
        }

        let locked =
            row("locked", cx).child(CheckBox::new("check-locked", "locked", true).locked(true));

        let detail = "The project comes back by itself after the server restarts.";
        let mut lines = Panel::new().inset(Inset::Lg).gap_4();

        for (caption, look, disabled, checked) in [
            ("line rest", Look::Live, false, false),
            ("line on", Look::Live, false, true),
            ("line hover", Look::Hover, false, false),
            ("line focus", Look::Focused, false, true),
            ("line off", Look::Live, true, false),
        ] {
            lines = lines.child(
                row(caption, cx).child(
                    div()
                        .w(u(WIDTH))
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(
                            CheckLine::new(id(&["check-line", caption]), "Start on boot", checked)
                                .detail(detail)
                                .look(look)
                                .disabled(disabled),
                        )
                        .child(
                            SwitchLine::new(
                                id(&["switch-line", caption]),
                                "Keep the logs",
                                checked,
                            )
                            .detail("Seven days on the server.")
                            .look(look)
                            .disabled(disabled),
                        ),
                ),
            );
        }

        lines =
            lines.child(row("line small", cx).child(
                CheckLine::new("check-line-small", "Include the hidden files", true).small(),
            ));

        Section::new("Switch · CheckBox · CheckLine · SwitchLine")
            .child(panel.child(locked))
            .child(lines)
            .into_any_element()
    }

    pub(super) fn choices(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let options = || {
            [
                RadioOption::new("local", "Local"),
                RadioOption::new("gate", "Behind the gate").detail("Pupitre-Key required"),
                RadioOption::new("public", "Public"),
            ]
        };
        let mut live = RadioGroup::new("radio-live", "Exposure", self.exposure.clone())
            .on_change(keep(cx, |gallery, next| gallery.exposure = next));
        let mut disabled = RadioGroup::new("radio-disabled", "Exposure", "gate").disabled(true);

        for option in options() {
            live = live.option(option);
        }
        for option in options() {
            disabled = disabled.option(option);
        }

        let mut engines = RadioGroup::new("radio-engine", "Database", self.engine.clone())
            .on_change(keep(cx, |gallery, next| gallery.engine = next));

        for (module, name) in [
            ("db.postgres", "PostgreSQL"),
            ("db.mysql", "MySQL"),
            ("db.mongodb", "MongoDB"),
        ] {
            engines = engines.option(RadioOption::new(module, name).leading(ServiceLogo::new(
                Some(module),
                name,
                16.,
            )));
        }

        let select = |id: &'static str| {
            Select::new(id, "Exposure", self.exposure.clone())
                .option("local", "Local")
                .option("gate", "Behind the gate")
                .option("public", "Public")
        };
        let live_select =
            select("select-live").on_change(keep(cx, |gallery, next| gallery.exposure = next));
        let zones = Select::new("select-zone", "Zone", "")
            .placeholder("Choose a zone")
            .group("Europe")
            .option("fsn1", "Falkenstein")
            .option("hel1", "Helsinki")
            .group("America")
            .option("ash", "Ashburn");

        let query = window.use_keyed_state("combobox-region", cx, |window, cx| {
            InputState::new(window, cx).placeholder("Region")
        });
        let combobox = |id: &'static str| {
            let mut combobox = Combobox::new(id, "Region", &query, self.region.clone());

            for (index, region) in REGIONS.iter().enumerate() {
                combobox = combobox.option(SharedString::from(format!("r{index}")), *region);
            }
            combobox
        };
        let live_combobox = combobox("combobox-live")
            .on_change(keep(cx, |gallery, next| gallery.region = Some(next)));

        let panel = Panel::new()
            .inset(Inset::Lg)
            .gap_3()
            .child(row("radio", cx).child(sized(live)))
            .child(row("radio off", cx).child(sized(disabled)))
            .child(row("radio logo", cx).child(sized(engines)))
            .child(row("select", cx).child(sized(live_select)))
            .child(row("select empty", cx).child(sized(zones)))
            .child(row("select hover", cx).child(sized(select("select-hover").look(Look::Hover))))
            .child(row("select focus", cx).child(sized(select("select-focus").look(Look::Focused))))
            .child(row("select wrong", cx).child(sized(select("select-wrong").wrong(true))))
            .child(row("select off", cx).child(sized(select("select-off").disabled(true))))
            .child(row("combobox", cx).child(sized(live_combobox)))
            .child(
                row("combo hover", cx).child(sized(combobox("combobox-hover").look(Look::Hover))),
            )
            .child(
                row("combo focus", cx).child(sized(combobox("combobox-focus").look(Look::Focused))),
            )
            .child(row("combo wrong", cx).child(sized(combobox("combobox-wrong").wrong(true))))
            .child(row("combo off", cx).child(sized(combobox("combobox-off").disabled(true))));

        Section::new("RadioGroup · Select · Combobox")
            .child(panel)
            .into_any_element()
    }
}

const REGIONS: [&str; 24] = [
    "Amsterdam",
    "Ashburn",
    "Atlanta",
    "Chicago",
    "Dallas",
    "Frankfurt",
    "Helsinki",
    "Hillsboro",
    "Johannesburg",
    "London",
    "Los Angeles",
    "Madrid",
    "Miami",
    "Milan",
    "Mumbai",
    "Nuremberg",
    "Paris",
    "Seattle",
    "Singapore",
    "Stockholm",
    "Sydney",
    "Tokyo",
    "Toronto",
    "Warsaw",
];
