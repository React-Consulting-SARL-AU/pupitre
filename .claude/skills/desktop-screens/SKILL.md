---
name: desktop-screens
description: "Add or rework a screen of the desktop app `apps/desktop-rs` (Rust, GPUI) — a protocol command typed in `crates/contract` and allowed by the gate of `crates/agent-client`, a store entity in `views/<area>/store.rs` holding `Load<T>` readings and `Pending` gestures, a view in `stores/navigation.rs` and `views/router.rs`, texts in `i18n/<area>.rs` in English and French, `Screen` · `Section` · `Panel` · `Fact` from `crates/ui`, a refusal's `message` and `fix` displayed as the agent wrote them, demo answers in `demo/areas/<area>.rs`, `#[gpui::test]` store tests, the width matrix, headless screenshots. Use whenever a screen is touched."
---

# Desktop app screens

Read [`apps/desktop-rs/CLAUDE.md`](../../../apps/desktop-rs/CLAUDE.md) first: it holds what the app never does, the registration points, the app-wide services table and the test rules. This skill adds the order of work and the conventions behind a screen.

The nearest existing screen is the model; open it before writing: `views/access/` (list read from the agent, store with `Load<T>` and gestures), `views/services/` (sheet with a form), `views/files/` (view that holds its own height), `views/onboarding/` (step of a flow, driven by `machine.rs`).

Paths under `apps/desktop-rs/crates/`.

| File | Role |
| --- | --- |
| `packages/shared/src/agent-protocol/` · `docs/contracts/agent-protocol.md` | the commands, parameters, results, events: nothing is redeclared elsewhere |
| `contract/` | `schema::*` generated at build from `apps/agent-rs/contract/schema.json`; `commands` holds each command's timeout, channel and privilege |
| `agent-client/src/gate.rs` | the allow-list of commands a screen can name |
| `app/src/views/<area>/{mod,store}.rs` | `screen(window, cx) -> AnyElement`; the area's store, a GPUI entity kept as a global |
| `app/src/views/{router,scaffold,shell}` | `View` → screen arm; `Screen`, `refused`, `said`; sidebar, palette, keymap |
| `app/src/i18n/<area>.rs` · `common.rs` · `refusals.rs` | the area's texts; shared words (`cancel`, `retry`, `field_required`…); the app's own refusals |
| `app/src/demo/areas/<area>.rs` · `app/demo/<area>/` | what `--demo` answers for the area's commands, and its recorded data |
| `app/src/testing.rs` · `screenshots.rs` · `views/<area>/screenshots.rs` | `app`, `show_recording`, `settle`, `width_matrix`; headless captures in both themes |
| `ui/src/` | every control and overlay, on the tokens generated from `packages/design` |

## Order of work

1. The protocol type: the command and its result exist in `docs/contracts/agent-protocol.md` and `@pupitre/shared/agent-protocol`, and `bun run contracts:export` carried them into `schema.json`. Otherwise stop and flag it to the owner: the contract is amended first.
2. The gate: a command no screen called yet enters the allow-list of `agent-client/src/gate.rs`; a new contract command is refused to screens until then, on purpose.
3. The texts in `i18n/<area>.rs`, EN and FR: one snake_case field per sentence named for where it shows (`machine_disk_title`); a singular/plural pair is one `Plural`; placeholders through `fill(text, &[("name", …)])`. No sentence in a view.
4. The store: one `Load<T>` per reading (`Loading`, `Ready(T)`, `Refused(CallError)`, never a bare `Option`), a `Pending` for gestures with `impl Gestures`, reachable through `Store::get(cx)`, made on first use, subscribed to `Servers`' `Switched` to drop the previous server's state.
5. The view, if it is a page: its variant in `stores/navigation.rs::View`, its arm in `views/router.rs`, `pub mod <area>;` in `views/mod.rs`, its sidebar entry and palette command. These are shared files: add, never reshape.
6. The screen and its sub-components in sibling files.
7. The demo: `answer(demo, cmd, params)` registered in `AREAS` of `demo/areas/mod.rs`, answering with the contract's shape, so `bun run dev:desktop` shows the screen working.
8. The tests.

## Data and refusals

- The result is kept as it came: `Result<T, CallError>` lands in a `Load<T>`, and the store does not complete it (what the agent did not say, the screen does not show). `scaffold::refused(id, &error, cx)` renders the agent's `message` then its `fix` verbatim; after a gesture, `Snapshot::reread`.
- A screen names, the client validates: only identifiers (server, project, label, action) go out, no free string from the interface reaches a shell (`docs/security.md`).
- What this computer adds or holds (a key, a token, a local path, an `ssh`, a file) is an app-wide service from the CLAUDE.md table, never a call from a draw.
- A secret leaves on the secrets line (`Call::secrets`) and is never kept after sending; one that must stay is a keychain item through `Secrets`.
- `Call::new().privileged()` forces the root channel; otherwise the channel follows from the command (`contract::commands`): beat for what is reread on a timer, work for a long command, follow for a journal, privileged for what the contract reserves.

## Components

- Look for the primitive before writing: the `pub use` lines of `crates/ui/src/lib.rs` are the list. A missing one is born in `crates/ui` with a variant, never in the area's folder, and `views/gallery/` shows it in every state (`cargo run -p pupitre-desktop -- --gallery`).
- A shell page starts with `scaffold::Screen`: `eyebrow` is the context (the server's name), `title` the thing or page, `action` the gestures on the whole thing, `tabs` a tab bar, `fill` when the body holds its own height; a step of a flow is `Screen::new(…).column().plain()`. No page draws its own header: a hand-made one fails the width matrix.
- Sections are `ui::Section` (`aside` for what qualifies it, `action` for its gestures); frames are `ui::Panel` (`list()` for rows, `inset(Inset::Lg)` for air); facts are `ui::Fact`. A page never writes the same piece of data twice.
- Every gesture answers where it was made: `self.gesture(key, cx, work, done)` in the store (a second press while the first is out is ignored), `.loading(store.pending.is(key))` on the button. A form ends on its button at the foot (`ui::ActionBar`), active when something changed; a refused field carries its sentence under it.
- A confirmation is `ConfirmButton` when it fits on the gesture's line, a `Dialog` when it carries a consequence to read or several outcomes; never a red block drawn in the card.
- An icon-only button is `ui::IconButton` (it carries its tooltip); an icon + label button carries none.
- Tokens only: `cx.theme().colors.*`, `ui::tokens::*`, the type helpers (`font_data()` for any data, `text_small()`…), sizes through `ui::scale::u`. State colours for state only.
- State is read by shape first: filled dot online, empty circle stopped, struck dot failed, breathing dot in progress; colour confirms.
- Every wait says what is happening (`ui::WaitingLine`, `SkeletonRows` with its sentence), never a spinner alone; every error says the remedy (`refused(…).retry(label, handler)`).
- Lucide icons only (`IconName`, `crates/ui/assets/icons/*.svg`, 1.5 stroke), never coloured, before the label on an action button. No shadow, gradient or illustration.

## Tests

- The store: `#[gpui::test]` starting from `testing::app(Locale::En, cx)`; `testing::show_recording("demo-atelier", cx)` puts a recorded server on screen; settle with `testing::settle(&cx.executor())`.
- The width matrix runs over every view in `views::router::tests` at 940, 1200, 1440 and 1600 px.
- Keyboard and focus, where there is a dialog or form: `crates/ui/src/testing.rs::rooted` and `press(key)`.
- The demo: `cargo test -p pupitre-desktop demo`.
- Screenshots: an ignored macOS test per area, `screenshots::shell_on(&mut cx, Locale::En, View::X)` then `both_themes(&mut cx, window, "name")`, run with `cargo test -p pupitre-desktop screenshots -- --ignored` and looked at under `target/screenshots/` in both themes.
