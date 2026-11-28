use std::rc::Rc;

use gpui::{AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, div};
use ui::scale::u;
use ui::{
    ActionBar, ActiveTheme, AgentDot, AgentIcon, AgentKind, AgentState, Button, ButtonVariant,
    Callout, CalloutTone, Clipped, CopyButton, CopyField, CountPill, EmptyState, ErrorNotice,
    GateScreen, Icon, IconName, Inset, JournalContent, JournalMarkKind, JournalPane, JournalPiece,
    JournalRow, Link, ListRow, LiveDuration, Markdown, PageHeader, Panel, PhaseState, Progress,
    RadioGroup, RadioOption, Section, StatusDot, StatusShape, StepFailure, Tab, TabBar, TileButton,
    Tone, TypeExt, WaitingLine, WaitingNotice,
};

use super::forms::keep;
use super::{Gallery, row, slot};

const README: &str = "## Start-up\n\nThe project starts with `bun run dev` and listens on **127.0.0.1:3000**.\n\n- Pull before you start\n- Keep one window per process\n\n```sh\npupitred status --json\n```\n\n> Secrets are filled in the app, never here.\n\nSee [the docs](https://pupitre.studio/docs).\n\n| Part | Where | Port |\n| --- | --- | ---: |\n| Back office | `web/` | 3001 |\n| API that answers the shop and the nightly report | `api/` | 8081 |\n\n1. Before a release\n   - pull the branch\n   - run the migrations\n2. After it\n\nThe full notes live at https://github.com/eapc-dev/intranet/blob/main/docs/deployment/production-checklist.md for anyone on call.";

fn seconds(seconds: u64) -> SharedString {
    format!("{seconds} s").into()
}

fn journal() -> Rc<Vec<JournalRow>> {
    let line = |id: u64, words: &str| JournalRow {
        id,
        content: JournalContent::Line(vec![JournalPiece::Text(words.to_owned().into())]),
    };

    Rc::new(vec![
        JournalRow {
            id: 0,
            content: JournalContent::Mark(JournalMarkKind::Up, "Started · 14:02".into()),
        },
        line(1, "$ vite --host 127.0.0.1"),
        JournalRow {
            id: 2,
            content: JournalContent::Line(vec![
                JournalPiece::Text("  ➜  Local:   ".into()),
                JournalPiece::Address("http://127.0.0.1:5173/".into()),
            ]),
        },
        line(
            3,
            "  ready in 412 ms; a long line wraps inside the pane instead of running past its edge",
        ),
        JournalRow {
            id: 4,
            content: JournalContent::Mark(JournalMarkKind::Restart, "Restarted · 14:09".into()),
        },
        line(5, "hmr update /src/App.tsx"),
    ])
}

impl Gallery {
    pub(super) fn notices(&self, cx: &mut Context<Self>) -> AnyElement {
        let waiting = WaitingNotice::new("gallery-waiting", "Installing PostgreSQL")
            .detail("The server downloads the image")
            .phase("Pull", PhaseState::Done)
            .phase("Configure", PhaseState::Running)
            .phase("Start", PhaseState::Ahead)
            .elapsed(seconds);

        let failure = StepFailure::new(
            "gallery-failure",
            ErrorNotice::new("gallery-failure-notice", "The install stopped at Configure")
                .fix(Some("sudo -n pupitred doctor"))
                .retry("Retry", |_, _| {}),
        )
        .journal(
            "Show the journal",
            "Hide the journal",
            div()
                .font_data()
                .text_small()
                .child("step configure: exit 1"),
        );

        let panel = Panel::new()
            .inset(Inset::Lg)
            .gap_4()
            .child(
                row("error", cx).child(
                    slot().child(
                        ErrorNotice::new("gallery-error", "The server did not answer")
                            .fix(Some("Check that the machine is up, then try again")),
                    ),
                ),
            )
            .child(row("error bare", cx).child(
                slot().child(ErrorNotice::new("gallery-error-bare", "The address is taken").bare()),
            ))
            .child(row("step failure", cx).child(slot().child(failure)))
            .child(row("waiting", cx).child(slot().child(waiting)))
            .child(row("duration", cx).child(LiveDuration::new("gallery-duration", seconds)))
            .child(
                row("waiting line", cx).child(
                    WaitingLine::new("gallery-waiting-line", "Reading the folders")
                        .trailing(LiveDuration::new("gallery-waiting-for", seconds)),
                ),
            )
            .child(
                row("warnings", cx).child(
                    slot().child(
                        Callout::new(CalloutTone::Warn, "The install finished with two warnings")
                            .child(div().child("· php-gd was compiled without WebP"))
                            .child(div().child("· composer is pinned to 2.7")),
                    ),
                ),
            )
            .child(
                row("running", cx).child(
                    div()
                        .w(u(320.))
                        .child(Progress::new("prun", "Install", Some(55.)).running(true)),
                ),
            )
            .child(
                row("clipped", cx).child(div().w(u(160.)).child(Clipped::new(
                    "gallery-clipped",
                    "intranet/client · 127.0.0.1:3001 · behind the gate",
                ))),
            );

        Section::new("ErrorNotice · StepFailure · WaitingNotice · LiveDuration · Clipped")
            .child(panel)
            .into_any_element()
    }

    pub(super) fn pages(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;

        let header = PageHeader::new("gallery-header", "intranet")
            .eyebrow("Project")
            .meta(
                div()
                    .font_data()
                    .text_small()
                    .text_color(colors.ink_3)
                    .child("main · 3 processes"),
            )
            .description(div().child("github.com/eapc-dev/intranet"))
            .action(Button::new("gallery-header-pull", "Pull").icon(IconName::ArrowDownToLine))
            .action(Button::new("gallery-header-start", "Start").variant(ButtonVariant::Inverse));

        let gate = GateScreen::new("gallery-gate", "Server", "This server needs a licence")
            .lead("Three servers are free per organization.")
            .narrow()
            .action(
                Button::new("gallery-gate-go", "See the licence").variant(ButtonVariant::Inverse),
            );

        let tiles = slot()
            .flex()
            .flex_wrap()
            .gap_3()
            .child(
                div().w(u(280.)).child(
                    TileButton::new(
                        "gallery-tile",
                        Icon::new(IconName::FolderGit2, colors.ink).size(20.),
                        "Clone a repository",
                    )
                    .detail("From GitHub or any Git address")
                    .shortcut("⌘N"),
                ),
            )
            .child(
                div().w(u(280.)).child(
                    TileButton::new(
                        "gallery-tile-pending",
                        Icon::new(IconName::FolderPlus, colors.ink).size(20.),
                        "Start an empty project",
                    )
                    .pending(true),
                ),
            );

        let rows = Panel::new()
            .list()
            .child(
                ListRow::new("gallery-row", "intranet/client")
                    .leading(StatusDot::new(StatusShape::Filled, Tone::Ok))
                    .detail("127.0.0.1:3001 · https://intranet-ppt.react-lab.dev")
                    .trailing(Button::new("gallery-row-open", "Open")),
            )
            .child(
                ListRow::new(
                    "gallery-row-long",
                    "a project whose name runs far past the room it has",
                )
                .detail("and whose detail is cut the same way, its whole text in a bubble")
                .trailing(Button::new("gallery-row-stop", "Stop")),
            );

        let project_tabs = TabBar::new("gallery-project-tabs", "Project")
            .selected(0)
            .child(
                Tab::new("gallery-tab-overview", "Overview")
                    .icon(IconName::LayoutGrid)
                    .selected(true)
                    .hint("⌘⌥1"),
            )
            .child(
                Tab::new("gallery-tab-terminals", "Terminals")
                    .icon(IconName::SquareTerminal)
                    .count(2)
                    .hint("⌘⌥2")
                    .trailing(AgentDot::new(
                        "gallery-tab-agents",
                        AgentState::Attention,
                        "Waiting for you",
                    )),
            );

        let panel = Panel::new()
            .inset(Inset::Lg)
            .gap_4()
            .child(header)
            .child(row("project tabs", cx).child(slot().child(project_tabs)))
            .child(
                row("plain column", cx).child(
                    slot().child(
                        PageHeader::new("gallery-plain", "Add a project")
                            .eyebrow("Atelier")
                            .plain_column(),
                    ),
                ),
            )
            .child(row("list rows", cx).child(slot().child(rows)))
            .child(row("tiles", cx).child(tiles))
            .child(row("link", cx).child(Link::new("gallery-link", "Read the licence")))
            .child(
                row("empty", cx).child(
                    slot().child(
                        EmptyState::new("No project yet")
                            .icon(IconName::FolderCode)
                            .detail("A project is a repository the server runs")
                            .action(Button::new("gallery-empty-add", "Add a project")),
                    ),
                ),
            )
            .child(row("gate", cx).child(slot().h(u(360.)).child(gate)))
            .child(
                ActionBar::new()
                    .note(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child("Saved on the server")
                            .child(Link::new("gallery-bar-link", "Undo")),
                    )
                    .child(Button::new("gallery-bar-save", "Save").variant(ButtonVariant::Inverse)),
            );

        Section::new("PageHeader · ListRow · TileButton · Link · EmptyState · GateScreen")
            .child(panel)
            .into_any_element()
    }

    pub(super) fn readers(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;

        let unit = RadioGroup::segmented("gallery-unit", "Unit", self.unit.clone())
            .option(RadioOption::new("mb", "MB"))
            .option(RadioOption::new("gb", "GB"))
            .option(RadioOption::new("tb", "TB"))
            .on_change(keep(cx, |gallery, next| gallery.unit = next));

        let mode = RadioGroup::cards("gallery-mode", "Exposure", self.mode.clone())
            .option(
                RadioOption::new("local", "Local")
                    .icon(IconName::Laptop)
                    .detail("Only through a forward from this computer"),
            )
            .option(
                RadioOption::new("gate", "Behind the gate")
                    .icon(IconName::ShieldCheck)
                    .detail("A public address that asks for the device key")
                    .note("Default"),
            )
            .on_change(keep(cx, |gallery, next| gallery.mode = next));

        let mut agents = row("agents", cx).gap_4();

        for kind in [
            AgentKind::Claude,
            AgentKind::Codex,
            AgentKind::Copilot,
            AgentKind::Cursor,
            AgentKind::Gemini,
            AgentKind::Hermes,
            AgentKind::Opencode,
            AgentKind::Shell,
        ] {
            agents = agents.child(AgentIcon::new(kind, colors.ink_2).size(16.));
        }

        let mut dots = row("agent dots", cx).gap_4();

        for (index, (state, label)) in [
            (AgentState::Working, "Working"),
            (AgentState::Attention, "Waiting for you"),
            (AgentState::Idle, "Idle"),
            (AgentState::Asleep, "Asleep"),
            (AgentState::Finished, "Finished"),
        ]
        .into_iter()
        .enumerate()
        {
            dots = dots.child(AgentDot::new(
                SharedString::from(format!("gallery-agent-{index}")),
                state,
                label,
            ));
        }

        let mut icons = div().flex().flex_wrap().gap_3().flex_1();

        for name in IconName::ALL {
            icons = icons.child(Icon::new(name, colors.ink_2).size(16.));
        }

        let panel = Panel::new()
            .inset(Inset::Lg)
            .gap_4()
            .child(row("segmented", cx).child(unit))
            .child(row("cards", cx).child(slot().child(mode)))
            .child(
                row("copy", cx)
                    .child(CopyButton::new(
                        "gallery-copy",
                        "Copy",
                        "Copied",
                        "ssh dev@atelier",
                    ))
                    .child(CopyButton::reading(
                        "gallery-copy-all",
                        "Copy all",
                        "Copied",
                        |_| "the whole console, read at the press".into(),
                    ))
                    .child(CountPill::new("12")),
            )
            .child(
                row("copy field", cx).child(
                    div().w(u(420.)).child(
                        CopyField::new(
                            "gallery-copy-field",
                            "Device key",
                            "ppk_4f1c9a2e7b",
                            "Copy the device key",
                            "Copied",
                        )
                        .help("Sent as the Pupitre-Key header"),
                    ),
                ),
            )
            .child(agents)
            .child(dots)
            .child(
                row("journal", cx).child(slot().h(u(180.)).child(JournalPane::new(
                    "gallery-journal",
                    "Journal of web",
                    journal(),
                ))),
            )
            .child(
                row("markdown", cx).child(
                    slot()
                        .max_w(u(560.))
                        .child(Markdown::new("gallery-markdown", README)),
                ),
            )
            .child(row("icons", cx).items_start().child(icons));

        Section::new("Segmented · ModeCards · Copy · Agents · JournalPane · Markdown · Icons")
            .child(panel)
            .into_any_element()
    }
}
