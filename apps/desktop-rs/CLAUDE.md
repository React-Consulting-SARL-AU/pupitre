# apps/desktop-rs — Guidelines

The desktop app, a native Rust program drawn with GPUI. Monorepo → [`../../CLAUDE.md`](../../CLAUDE.md) · internals → [`docs/desktop.md`](../../docs/desktop.md) · protocol → [`docs/contracts/agent-protocol.md`](../../docs/contracts/agent-protocol.md) · migrations → [`docs/contracts/config-migrations.md`](../../docs/contracts/config-migrations.md) · design → [`DESIGN.md`](../../docs/product/DESIGN.md) · building a screen → `desktop-screens` skill.

It replaced the Electron app of 2.x in 3.0.0 ([decision 0023](../../docs/decisions/0023-desktop-app-in-rust-on-gpui.md)); that app is in the history, under the tag `v2.7.0`. What remains of it here is the import of its data folder (`crates/data`), which is why the word Electron still appears in the code.

Stack: Rust 2024 · `gpui-pre =0.3.14` · `gpui-base =0.11.0` (behaviour, unstyled) · our `crates/ui` (the styled primitives) · `alacritty_terminal` under tmux's control mode, never a local pty · the system's `ssh`, never an SSH library · Lucide icons only. `unsafe` is forbidden workspace-wide.

## What the app never does

- It has no second model: it displays what `snapshot` returns. New information appears in the agent first.
- A screen never reaches a server by itself: it names a server, a command, a service to `Runtime::client(cx)`, and the client's gate (`crates/agent-client/src/gate.rs`) lets through only the commands of its allow-list, to a known server and a service the last snapshot declared.
- Never one `ssh` per call: one client for every server (`crates/agent-client`), five channels per server — control, work, beat, follow on `sudo -n pupitred serve`, and privileged, opened on demand with the sudo password for what the contract's `requires_privilege` designates. → [channels](../../docs/desktop.md#the-channels-to-the-agent)
- Never `~/.ssh/config` rewritten: the SSH config is the app's own (`<data folder>/ssh/config`, `-F`), shared through an `Include` line on an explicit gesture. → [SSH](../../docs/desktop.md#ssh-configuration-keys-sharing)
- Never a secret in a store, a log, a command or a command line: the protocol's secrets line (`Call::secrets`), `SSH_ASKPASS` for a password, forgotten after sending. → [key](../../docs/desktop.md#placing-the-key-on-a-server)
- Never the bearer token, nor any secret, outside the system keychain (`data::vault`): no file of the data folder holds one. Without an account, only a development build installs; the build kind follows the platform, not the folder. → [account](../../docs/desktop.md#the-account-and-the-installation)
- Never a heavy file on the agent's channel: `rsync` or `scp` on the app's SSH configuration (`views/transfers`). → [transfers](../../docs/desktop.md#the-transfers)
- Never an app file rewritten without a revision: every file of the data folder goes through `data::files::VersionedFile` with its registry in `crates/data/src/migrations.rs`, one numbered entry per change of shape. → [files](../../docs/desktop.md#the-files-the-app-keeps)
- Never `upgrade` of the modules before `agent.upgrade`, channel closing, `agent.migrate`. → [update](../../docs/desktop.md#updating-the-agent)
- Never a tmux client attached to a pty: every terminal speaks to tmux in control mode (`crates/terminal`), so scrollback, search and links stay the app's. → [terminals](../../docs/desktop.md#the-terminals)
- Never an onboarding screen that acts from a draw: `views/onboarding/machine.rs` decides, the store executes. → [onboarding](../../docs/desktop.md#the-onboarding)
- Never the Pupitre 2 data folder written: the import reads it, and `--data` opens it read only.

## Crates

| Crate | Package | What it holds | Owner |
| --- | --- | --- | --- |
| `crates/app` | `pupitre-desktop` | the binary: boot, stores, screens, demo agent | shell lot (structure); one screen lot per `views/<area>/` |
| `crates/ui` | `pupitre-ui` | tokens, theme, every control and overlay, icons, `Screen` parts (`Section`, `Panel`, `Fact`) | ui lot |
| `crates/contract` | `pupitre-contract` | protocol types generated from `apps/agent-rs/contract/schema.json` (`schema::*`), tables from `contract/app.json` | protocol lot |
| `crates/agent-client` | `pupitre-agent-client` | one client for every server, five channels, refusals, gate | protocol lot |
| `crates/platform` | `pupitre-platform` | `app.pupitre.studio` client | protocol lot |
| `crates/data` | `pupitre-data` | versioned files and their migrations, stores, ssh config, keys, secrets, the importer of a Pupitre 2 (Electron) data folder | data lot |
| `crates/terminal` | `pupitre-terminal` | terminals on tmux control mode | terminal lot |
| `crates/system`, `updater`, `local-mcp` | | OS integration, self-update, the laptop MCP socket | system lot |

A crate's API changes only through its owner. A need found elsewhere is written to the coordinator, never patched in passing. `views/gallery/` belongs to the ui lot.

## `crates/app` layout

```txt
src/main.rs            flags, then boot
src/boot.rs            Plan (where the servers come from), the window, Main: import stage → shell stage
src/runtime/           Runtime global: the AgentClient, the Source (Demo | Electron(a Pupitre 2 folder, read only) | Own(folder))
src/memory.rs          memory.json in our folder (`data::memory`): what the window remembers between runs, each store owns its keys
src/os.rs              the system, through `crates/integration`, own folder only: instance lock, rollback, menus,
                       links (`os::Links`, event `OpenedLink`), app updates (`os::Updates`: state, check, install)
src/stores/            app-wide stores: navigation, servers, snapshot, appearance, channels (`state_of(server)`,
                       event `Reconnected { server, purpose }` on lost → open, to reread by yourself);
                       load.rs (Load<T>), pending.rs (Gestures)
src/i18n/<subject>.rs  one file per subject, EN and FR; `menu.rs` for the app menu
src/views/router.rs    View → views::<area>::screen — every arm already exists
src/views/scaffold/    Screen on `ui::PageHeader` (eyebrow, title, meta, description, actions, tabs, notices, fill,
                       column, plain, footer pinned under the scroll and drawn bare: `ui::ActionBar` draws its own
                       line), refused(id, error, cx) -> ui::ErrorNotice (chain .retry/.dismiss/.bare), said(),
                       account_said(); empty states are `ui::EmptyState`
src/views/shell/       Shell (sidebar | band + page), sidebar, server switch, palette (⌘K), keymap (key context
                       "Shell"), view_title
src/views/<area>/      one folder per area: mod.rs (screen()), store.rs, one file per component of substance
src/demo/              --demo: this binary answers as the agent; recordings in demo/*.json; demo/areas/<area>.rs
src/testing.rs         the test harness (Nowhere launcher, demo fleet, recordings)
src/screenshots.rs     headless Metal captures
```

## Registration points (where parallel agents meet)

Everything below is already declared once; a screen lot only **edits the body of its own entry**.

| What | Where | What you touch |
| --- | --- | --- |
| a view | `stores/navigation.rs::View` and `views/router.rs` | nothing for an existing view: write `views/<area>/mod.rs::screen`; a new view is one variant and one router arm, through the shell lot |
| a screen | `views/<area>/mod.rs` (`access`, `activity`, `backups`, `dashboard`, `files`, `help`, `project`, `project_add`, `services`, `settings`, `terminals`) | your folder only |
| a new area folder | `views/mod.rs` | one `pub mod <area>;` line, alphabetically, once your `mod.rs` exists |
| the service add flow | `views/services/add.rs::add_flow` | the catalogue and install lot fills its body |
| a `pupitre://` link | `os::Links::get(cx)`: subscribe to `OpenedLink`, or `take()` what came before the window | your subscription |
| sidebar panels | `views/transfers/mod.rs::sidebar_panel`, `views/forwards/mod.rs::sidebar_panel` | your function only |
| strings | `i18n/<subject>.rs` | your subject file only; add the field to the struct and to `EN` and `FR`; shared words (`cancel`, `retry`, `field_required`…) live in `common.rs` |
| demo answers | `demo/areas/<area>.rs::answer(demo, cmd, params)` | your area file; extra recorded data in `demo/<area>/*.json` via `include_str!` |
| icons | `crates/ui` `IconName` + `assets.rs` + `assets/icons/*.svg` (Lucide, 1.5 stroke) | ask the ui lot, or add one entry in each of the three, alphabetically |
| remembered UI state | `memory.rs`: `recall(cx, key)` / `remember(cx, [(key, value)])` | your own keys; a key already in use keeps its name (`pupitre.navigation.v1`…), since `memory.json` is read back from one version to the next and filled by the import |

Shared files you must not rewrite: `stores/{navigation,servers,snapshot,appearance}.rs`, `views/shell/*`, `views/scaffold/*`, `boot.rs`, `i18n/mod.rs`, `demo/recordings` shape. Ask the shell lot.
The snapshot recordings (`demo/atelier.json`, `demo/labo.json`) are shared: add fields, never reshape, and re-run `cargo test -p pupitre-desktop demo` after.

## Adding a screen, step by step

1. Read the nearest existing screen under `views/` — its `mod.rs`, its `store.rs`, its strings — and the commands it will call: their types in `contract::schema`, their timeouts and channels in `contract::commands`, and the allow-list in `crates/agent-client/src/gate.rs` (a command no screen called yet is added there, by the protocol lot).
2. Strings: every sentence goes into `i18n/<area>.rs`, in `EN` and `FR` — one snake_case field per sentence, named for where it shows (`machine_disk_title`); a singular/plural pair is one `Plural`. Fill placeholders with `fill(text, &[("name", …)])`.
3. Store: `views/<area>/store.rs`, an entity holding `Load<T>` per reading and `Pending` for the gestures (below). Keep it reachable as a GPUI global made on first use (`DashboardStore::get(cx)` and `ServicesStore::get(cx)` are the models), subscribe to `Servers`' `Switched` to drop the previous server's state.
4. Screen: `views/<area>/mod.rs::screen(window, cx) -> AnyElement` returns `Screen::new(id, title).eyebrow(server name)…` with `ui::Section`s on `ui::Panel`s and `ui::Fact`s. One component per file when it has substance (`views/<area>/<thing>.rs`).
5. Demo: answer your commands in `demo/areas/<area>.rs`, so `--demo` shows the screen working.
6. Tests (below), then `rustfmt --edition 2024 <your files>`, `cargo clippy -p pupitre-desktop --all-targets -- -D warnings`, `cargo test -p pupitre-desktop`.

## Store, pending, refusal

```rust
pub struct Services {
    list: Load<ServiceListResult>,   // Loading | Ready(T) | Refused(CallError)
    pending: Pending,                // the gestures waiting on an answer, by key
}

impl Gestures for Services {
    fn pending(&mut self) -> &mut Pending { &mut self.pending }
}

impl Services {
    pub fn stop(&mut self, server: String, id: String, cx: &mut Context<Self>) {
        let client = Runtime::client(cx);
        let key = format!("stop:{id}");
        let work = async move {
            client.call::<ActionResult>(&server, "service.stop", json!({ "id": id }), Call::new()).await
        };

        self.gesture(key, cx, work, |this, answer, cx| {
            this.problem = answer.err();
            Snapshot::get(cx).update(cx, |snapshot, cx| snapshot.reread(cx));
        });
    }
}
```

- The button shows the wait from the store: `.loading(store.pending.is("stop:db.postgres"))`. A second press while one runs is ignored by `gesture`.
- A refusal is shown where it happened with `scaffold::refused(id, &error, cx).retry(label, handler)`: the agent's `message` and `fix` as it wrote them; our own refusals (`Refusal::*`) are worded in `i18n/refusals.rs`.
- Every wait says what is happening (`ui::WaitingLine`); nothing is guessed between two snapshots: after a gesture, `Snapshot::reread`.
- Never a second model: what the agent returns is what is shown.

## Screens

- `Screen` → `Section` → `Panel` → `Fact`; `eyebrow` = the context (the server's name), `title` = the thing; whole-thing gestures in `Screen::action`.
- Onboarding and Add a project are step columns: `Screen::new(…).column().plain()` (the centred 768 px column, no band).
- Every control comes from `crates/ui`. Every icon-only button is `ui::IconButton`, which carries its tooltip; an icon + label button carries none.
- Tokens only (`cx.theme().colors.*`, `ui::tokens::*`); colour only for state. No sentence outside `i18n`. No description that narrates the screen.
- A form ends on its button at the foot, active when something changed; a refused field carries its sentence under it.
- **Every screen passes the width matrix** (`testing::width_matrix`, run over the router by `views::router::tests`): at 940 px (the window's minimum width, `boot.rs`), 1200, 1440 and 1600, the header stays inside the window, the title block keeps `TITLE_MIN` (280 px) and the actions never overlap it — they wrap to their own line. A screen gets this by using `scaffold::Screen`; a hand-made header does not.
- Never start a read or a write from a draw (a `render` or a `screen()` function): a refused read would start again on every frame. Read when the page opens (a store method), on a gesture, or on the beat.
- Reach a server through `Runtime::ssh_target(cx, id)` / `Runtime::ssh_name(cx, id)` and `Runtime::get(cx).ssh` (the `ssh` program): servers are looked up at connect time, so one added or moved to `dev` is reachable at once.

## App-wide services (call these, do not rebuild them)

| Need | Accessor | Notes |
| --- | --- | --- |
| an agent call | `Runtime::client(cx)` | `Call::new().privileged()` forces the root channel; `.secrets(json)` writes the secrets line |
| reach a server with `ssh` | `Runtime::ssh_target(cx, id)`, `Runtime::get(cx).ssh`, `Runtime::data_folder(cx)` | the demo has no folder: `None` |
| the platform's address | `Runtime::get(cx).platform` (`PlatformAddress`: `platform_url()`, `agent_platform_url()`, `build_kind()`) | read at boot from `packages/shared` and `PUPITRE_PLATFORM_URL` / `PUPITRE_AGENT_PLATFORM_URL`; tests point at `.invalid` |
| a secret in the keychain | `runtime::secrets::Secrets::get(cx).vault()` (`data::vault::Vault`) | keychain "dev.pupitre.app" on the own folder, memory otherwise; never put a secret in a store |
| the sudo password of `dev` | `runtime::sudo::SudoPasswords::get(cx)`: `state(server)`, `reveal(server)` (one reveal or copy, never stored), `forget(server, cx)`; `runtime::sudo::secure(server, on_event, cx)` (`harden.sudo`), `runtime::sudo::enter(server, password, cx)` (proven by a privileged ping, then kept) | the privileged channel opens on demand with it; `SudoRefused::said(strings)` words a refusal |
| the platform account | `stores::account::AccountArea::get(cx)`: `state` (`Option<AccountState>`), `sign_in`, `devices`; `read`, `refresh`, `switch_organization(id, cx)`, `sign_in(cx)`, `cancel_sign_in`, `sign_out`, `read_devices`, `revoke_device`; `gate()` (`Reading`/`Closed`/`Open`, the shell shows the account gate while closed; the demo is always open); `open(cx)`, `once_open(cx, f)` | every call runs off the interface thread; word an `AccountError` with `scaffold::account_said`; the account is read again every `RECHECK` (an hour) and on wake, so the seven days offline run out in the session |
| behind a closed gate | nothing reaches a server: no channel opens, no snapshot is read, the laptop's agents are not served, no kept forward reopens; a gate closing mid-session (sign-out, right withdrawn, tolerance out) closes the channels, forgets the snapshot, ends the open forwards (kept ones stay remembered and reopen with the gate) and detaches the terminals (tabs stay listed, tmux keeps running on the server, a tab reattaches when visited past the gate) — `stores::gate` | only the gate and Settings show; reads are closed too, not only the commands that change something |
| the console session (platform calls: fleet, backups, enrolment, key approvals) | `AccountArea::get(cx).read(cx).platform()` → `Arc<platform::Account>` (`fleet()`, `backups(..)`, `key_approvals()`, `approve_key(..)`, `enroll(..)`, `release_bytes(..)`…) | blocking: call it inside `cx.background_executor().spawn` |
| send the agent to a new server | the onboarding's `delivery::courier(cx)`; `runtime::delivery::AgentCourier` is laid there at boot (not in the demo): probe, enrolment, signed release (or the carried agent on a development build, `PUPITRE_AGENT_DIST`), the binary over SSH with the sudo password, the agent's token exchange, then `keys.trust` | phases on the `UnboundedSender<SendPhase>`; `runtime::delivery::PROBE_SCRIPT` is the machine report |
| devices waiting to be allowed | `stores::account::approvals::Approvals::get(cx)`: `list`, `progress`, `read(cx)`, `approve(&approval, cx)`; `approval_said(error, approval, strings)` | signed with the device key by `ssh-keygen -Y sign`; the Settings Account panel shows them |
| the agent picker shortcut | `views::terminals::open_first_agent(cx)` (menu "New agent", ⌘⇧T) | opens in the project on screen, else at the server |
| mail to support, site pages | `runtime::contact_support(cx)`; `runtime::help::open_help(HelpPage::{Docs, Legal}, cx)`; Settings › About's import from Pupitre 2 (`views::import::start_later_import`) | `platform::{SUPPORT_CONTACT, SITE_ORIGIN}`; the mail names the build and the system, the pages follow the language |
| sizes, rates and dates | `format::{weight, rate, dated, day, since, clock, memory, uptime}` | strings in `i18n/format.rs` (units, months) |
| a forward to this computer | `views::forwards::store::Forwards::get(cx).open(server, port, label, Opening, cx)` | `Refused::said(strings)`; the sidebar panel shows it |
| a sentence for screen readers | `stores::announcements::announce(text, Urgency, cx)` | the shell's `ui::LiveRegion` says it |
| a journal for `ui::JournalPane` | `journal::JournalBuffer` + `journal::pane_rows(buffer, strings, locale)` | addresses become links, Pupitre's marks become rules |
| demo events | `demo::events::{steps, file, line, pause}` on `demo.events` | a server added in `--demo` answers as a fresh machine (`fresh_recording`); projects added in the demo are in its snapshot (`demo::areas::declared`), an agent upgrade changes the version `hello` and `snapshot` say (`demo::areas::agent_version`) |
| the console's backups | `views::backups::console(cx)` | the demo's recording, else `stores::account::console::AccountConsole` over the account; the console id is the hello's, else `fleet::Server::platform_id()` (the grant noted at enrolment) |
| a server's key and console id | `fleet::Server::{key_path, platform_id()}` | read from `servers.json`; `runtime::folder::system_hosts(home)` are the `~/.ssh/config` names the app's blocks never take |
| the agent update's sources | `runtime::updates::provide_updates(cx)` (boot, outside the demo) | carried agent from `runtime::delivery::agent_dist()`, the shell probe for an agent that never answered, the platform's latest release fetched off the interface thread (`views::updates::store::Releases`); the banner sits above the page in the shell |
| the laptop's AI agents (MCP) | `runtime::mcp::{listen(path, cx), close(cx), pending(cx), answer(id, allowed, cx)}`; `views::settings::LocalAgents::resume(cx)` (boot, own folder) | the switch opens and closes the socket; each MCP connection reaches the app through `runtime::mcp::bridge::Bridge`; a change waits on the allow dialog the shell draws over every page (no window: refused) |
| the reader's home | `Runtime::home(cx)`; `views::settings::ssh::user_ssh_config(cx)`; `runtime::home_env(home)` for a folder lookup | never `$HOME` past `boot::plan()`: a harness `Plan` keeps every path in its folder and its home |
| boot wiring | `boot::wire_runtime(&plan, cx)` (the app and the e2e harness run the same); `Plan::for_harness(folder, home, ssh, secrets, platform)` in tests | the platform address comes from the plan, never from the environment past `plan()` |
| re-enrol a restricted server | `runtime::reenroll::Reenroll::get(cx)`: `repair(server, arch, cx)`, `of(server)` | the shell's notice shows it while the snapshot says `restricted` |
| the agent's console sync | `runtime::platform_sync(server, cx)` | fire and forget, as the onboarding's `Effect::PlatformSync` |
| `pupitre://` links | `os::follow_links(cx)` | server, project and account links; held until the shell is wired |
| the keyboard sheet | `views::shell::open_shortcuts(cx)` (Help menu, ⌘/) | lists only what the app binds |
| a project's tabs by keyboard | ⌘⌥1–9, ⌘⌥←/→ (`views::project::shortcuts`) | caught by the shell whatever holds focus; `Tab::hint` names them |
| a link a screen opens | `views::access::store::open_link(link, cx)` | an `https://` address goes through the gate's key (`open_address`), anything else opens as it is |
| a window back from the tray | `background::bring_back(cx)` (dock, tray Open, an MCP approval) | `background::needs(cx)` is what the last-window decision reads; every decision is logged |
| a crash report | `runtime::crash::note_gesture(..)`; reports in `<own>/logs/crash.log`, else `$TMPDIR/pupitre-logs` | installed for every run in `main` |
| a trial identity | `PUPITRE_BUNDLE_ID=dev.pupitre.app.trial`: `Runtime::is_trial(cx)`, `boot::app_title(cx)`, `runtime::secrets::secrets_service(own)` | folder, keychain service, lock and socket follow the bundle id; the agents switch previews, keeps `mcp-entries-before.json` and restores |
| a database's own client | `ServicesStore::shell` → `Terminals::open_reserved(title, command, cx)` | the command is one line, quoted, run under its own tmux session |

## Checks, packaging, release

- **Through bun, like the other workspaces**: `bun --cwd=apps/desktop-rs run lint` (`cargo fmt --all --check`, then `cargo clippy --locked --workspace --all-targets -- -D warnings`), `test` (`cargo test --locked --workspace`), `build` (the release binary). `lint:fix` formats the whole workspace: never while other lots are at work.
- **CI** builds and tests this workspace on macOS (with clippy), Ubuntu 22.04 and Windows Server 2025: its Linux and Windows code is compiled nowhere else. A `cfg(windows)` or `cfg(target_os = "linux")` branch is written for that job to read.
- **The version** is `[workspace.package] version` in `Cargo.toml`, which the release writes; every crate reads it as `CARGO_PKG_VERSION`, `hello` included.
- **Packaging**: `packaging/macos/package.sh` (universal `.app`, `.app.tar.gz`, `.dmg`; signed and notarized only when handed `APPLE_*`), `packaging/linux/package.sh` (AppImage, `.deb`; `APPIMAGETOOL`), `packaging/windows/package.ps1` (Inno Setup; Trusted Signing when handed `AZURE_SIGNING_*`). They read `PUPITRE_RELEASE_VERSION`, `PUPITRE_PACKAGE_DIR` and `CARGO_TARGET_DIR`; the build reads `PUPITRE_DOWNLOADS_URL`, `PUPITRE_UPDATE_CHANNEL`, `PUPITRE_RELEASE_PUBLIC_KEY`. `bun --cwd=apps/desktop-rs run package:macos` gives an unsigned bundle on a Mac.
- **The contract beside the app**: `contract/app.json` and `contract/release-manifest.fixtures.json` are written by `bun run contracts:export` from `packages/shared`: the update feed's schema, its fixtures (signed with the `[7; 32]` seed the updater's tests use), and the tables `build.rs` files still parse out of TypeScript. Never edit them by hand.

## Tests

- **Never `run_until_parked`, never an unbounded run**: settle with `testing::settle(&cx.executor())`, which fails a test whose tasks reschedule themselves instead of spinning a core, and run suites under a wall-clock limit (`timeout 300 <test binary>`).

- **Store and screen logic**: `#[gpui::test] fn …(cx: &mut TestAppContext)`; start from `cx.update(|cx| testing::app(Locale::En, cx))` then `testing::show_recording("demo-atelier", cx)`. Assert on the store, then on the drawn tree with `debug_selector` where it matters.
- **Keyboard and focus**: windows live under `gpui_base::Root` (Tab, Shift-Tab, dialog focus traps). Use `crates/ui/src/testing.rs::rooted` as the model, `press(key)` for key down + up.
- **Agent wiring**: `tests/demo.rs` drives `--demo-agent` through the real `SshLauncher`; the protocol lot's `fake_ssh` binary (`crates/agent-client/src/bin/fake_ssh.rs`) replays exact channels.
- **Screenshots**: `cargo test -p pupitre-desktop screenshots -- --ignored` writes `target/screenshots/*.png` in both themes with GPUI's headless Metal renderer (`screenshots::shell_on(cx, locale, View::X)`). Look at them before reporting a screen.
- **Recorded exchanges**: `testdata/transcripts/*.jsonl` are exchanges recorded against the agent; `crates/contract/tests/transcripts.rs` holds every recorded answer to the schema and `crates/agent-client/tests/client.rs` replays them.
- **By hand**: `bun run dev:desktop` from the root, which is `cargo run -p pupitre-desktop -- --demo` (no server at all), or `--data "<a Pupitre 2 data folder>"` (read only). Never point the app at a real server from an agent, never open a window on screen from a test. Green tests are not enough: a screen change is looked at — the screenshots above, or the running demo — before being announced.

## Rules that keep parallel lots apart

- Work in your folder; add, never reshape, at a registration point; never `cargo clean`, never `cargo fmt` the workspace: format only your files, `rustfmt --edition 2024 <files>`.
- Files are edited with Edit/Write, never `sed` or a script.
- Another lot's build error is theirs: report it, do not fix it.
- No comments except a one-line non-obvious why; blank lines between logical blocks; zero dead code.
- Never commit.
