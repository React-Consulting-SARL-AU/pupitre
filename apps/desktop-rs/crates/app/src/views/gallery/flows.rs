use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, div};
use ui::scale::u;
use ui::tokens::RADIUS_MD;
use ui::{
    ActiveTheme, Button, ButtonVariant, Clipped, Fact, FactList, Field, FoldingRow, FoldingSection,
    Hint, IconButton, IconName, Inset, Panel, Section, ServiceLogo, StatusDot, StatusShape, Steps,
    Tone,
};

use super::{Gallery, row, slot};

const EDITORS: [(&str, &str); 4] = [
    ("editor.vscode", "VS Code"),
    ("editor.jetbrains", "JetBrains Gateway"),
    ("ai.cursor", "Cursor"),
    ("editor.zed", "Zed"),
];

impl Gallery {
    pub(super) fn flows(&self, cx: &mut Context<Self>) -> AnyElement {
        let line = cx.theme().colors.line;
        let well = move |width: f32| {
            div()
                .w(u(width))
                .h(u(36.))
                .rounded(u(RADIUS_MD))
                .border_1()
                .border_color(line)
        };
        let mut editors = row("editor logos", cx).gap_2();

        for (module, name) in EDITORS {
            editors = editors.child(IconButton::logo(
                format!("gallery-editor-{module}"),
                module,
                IconName::FolderCode,
                format!("Open intranet in {name}"),
            ));
        }

        let connection = FoldingRow::new("gallery-connection", "GitHub")
            .leading(ServiceLogo::new(Some("tool.github"), "GitHub", 16.))
            .detail(
                div()
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .child(StatusDot::new(StatusShape::Filled, Tone::Ok).size(9.))
                    .child("Held by eapc-dev"),
            )
            .open(true)
            .child(div().child("The connection's card: its token, the account, Disconnect."));

        let panel = Panel::new()
            .inset(Inset::Lg)
            .gap_4()
            .child(
                row("folding", cx).child(
                    slot().child(
                        FoldingSection::new("gallery-folding", "Advanced")
                            .aside(div().child("port, user, key"))
                            .open(true)
                            .child(
                                div().child(
                                    "Port 22 · user dev · key ~/.pupitre/atelier/id_ed25519",
                                ),
                            ),
                    ),
                ),
            )
            .child(
                row("folding row", cx).child(
                    slot().child(
                        Panel::new().list().child(connection).child(
                            FoldingRow::new("gallery-infisical", "Infisical")
                                .detail(div().child("Not connected")),
                        ),
                    ),
                ),
            )
            .child(
                row("spoken label", cx).child(
                    Button::new("gallery-delete-backup", "Delete")
                        .variant(ButtonVariant::Danger)
                        .accessible("Delete the backup of 12 May"),
                ),
            )
            .child(editors)
            .child(
                row("hinted field", cx).child(
                    slot()
                        .flex()
                        .items_start()
                        .gap_4()
                        .child(Field::new("Host", well(200.)))
                        .child(Field::new("Port", well(120.)).hint(Hint::new(
                            "gallery-port-hint",
                            "About the port",
                            "Where the dev server listens.",
                        ))),
                ),
            )
            .child(
                row("rail", cx).child(
                    div().w(u(240.)).child(
                        Steps::rail("gallery-rail", "Onboarding")
                            .step("Server")
                            .step("Inspection")
                            .step("Hardening")
                            .step("Done")
                            .current(1)
                            .under_current(div().child("Reading the machine")),
                    ),
                ),
            )
            .child(
                row("numbered", cx).child(
                    slot().child(
                        Steps::numbered("gallery-numbered", "Backup setup")
                            .step("Bucket")
                            .step("Passphrase")
                            .step("Frequency")
                            .step("Content")
                            .current(2)
                            .on_go(|_, _, _| {}),
                    ),
                ),
            )
            .child(
                row("narrow card", cx).child(
                    Panel::new().inset(Inset::Lg).w(u(330.)).child(
                        FactList::new()
                            .columns(3)
                            .child(Fact::new("Configuration", "Durcie"))
                            .child(Fact::token(
                                "gallery-address",
                                "Adresse",
                                "dev@203.0.113.10:22",
                            ))
                            .child(Fact::new("Dernière vérification", "il y a 3 minutes")),
                    ),
                ),
            )
            .child(
                row("fitted figure", cx)
                    .gap_4()
                    .child(
                        div()
                            .w(u(180.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(
                                Clipped::new("gallery-figure-wide", "6,0 Go / 16 Go").fit(20., 15.),
                            ),
                    )
                    .child(
                        div()
                            .w(u(110.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(
                                Clipped::new("gallery-figure-short", "6,0 Go / 16 Go")
                                    .fit(20., 15.),
                            ),
                    ),
            );

        Section::new(
            "FoldingSection · FoldingRow · Steps · logo IconButton · Field hint · FactList",
        )
        .child(panel)
        .into_any_element()
    }
}
