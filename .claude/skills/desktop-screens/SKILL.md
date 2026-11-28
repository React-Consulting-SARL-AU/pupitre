---
name: desktop-screens
description: "Add or rework a screen of the desktop app `apps/desktop-rs` (Rust, GPUI) — a protocol command typed in `crates/contract` and allowed by the gate of `crates/agent-client`, a store entity in `views/<area>/store.rs` holding `Load<T>` readings and `Pending` gestures, a view in `stores/navigation.rs` and `views/router.rs`, texts in `i18n/<area>.rs` in English and French, `Screen` · `Section` · `Panel` · `Fact` from `crates/ui` on the generated tokens, a refusal's `message` and `fix` displayed as the agent wrote them, demo answers in `demo/areas/<area>.rs`, `#[gpui::test]` store tests, the width matrix, headless screenshots. Use whenever a screen is touched."
---

# Desktop app screens

The app is a client of the agent: it displays what `pupitred` returns and has no second model. A screen starts with the protocol command it reads, reuses the primitives of `crates/ui`, and ends with its tests. **Read [`apps/desktop-rs/CLAUDE.md`](../../../apps/desktop-rs/CLAUDE.md) first**: this skill says how a screen is built, the guide says what the app never does, where parallel work meets, and which app-wide services already exist.

The existing code is the reference: before writing, open the screen closest to what you are asked for (`views/access/` for a list read from the agent, `views/services/` for a sheet with a form, `views/files/` for a view that holds its own height, `views/onboarding/` for a step of a flow) and copy its shape.

## Where things live

Paths under `apps/desktop-rs/crates/` unless they start elsewhere.

| File | Role |
| --- | --- |
| `packages/shared/src/agent-protocol/` · `docs/contracts/agent-protocol.md` | the commands, their parameters, their results, their events — nothing is redeclared elsewhere |
| `contract/` | `schema::*`, the protocol's types generated at build time from `apps/agent-rs/contract/schema.json`; `commands`, each command's timeout, channel and privilege |
| `agent-client/src/client.rs` · `channel.rs` | one client for every server: `client.call::<Result>(&server, "cmd", params, Call::new())`, five channels per server |
| `agent-client/src/gate.rs` | the allow-list: the only commands a screen can name, to a known server and a service the last snapshot declared |
| `app/src/runtime/` | `Runtime::client(cx)` and the app-wide services (secrets, sudo, delivery, MCP…) |
| `app/src/stores/` | app-wide stores: `navigation` (`View`), `servers` (the active server, `Switched`), `snapshot`, `appearance`, `channels`; `load.rs` (`Load<T>`), `pending.rs` (`Pending`, `Gestures`) |
| `app/src/views/<area>/mod.rs` | `screen(window, cx) -> AnyElement`, what the router draws |
| `app/src/views/<area>/store.rs` | the area's store, a GPUI entity kept as a global |
| `app/src/views/<area>/<thing>.rs` | one component of substance per file |
| `app/src/views/router.rs` | `View` → `views::<area>::screen` |
| `app/src/views/scaffold/` | `Screen`, `refused(id, &error, cx)`, `said()` |
| `app/src/views/shell/` | the sidebar, the palette, the keymap: where a view opens |
| `app/src/i18n/<area>.rs` | the area's texts, a struct with one `&'static str` field per sentence, `EN` and `FR` |
| `ui/src/` | every control and overlay, styled on the tokens generated from `packages/design` |
| `app/src/demo/areas/<area>.rs` · `app/demo/` | what `--demo` answers for the area's commands, and its recorded data |
| `app/src/testing.rs` | `testing::app`, `show_recording`, `settle`, `width_matrix` |
| `app/src/screenshots.rs` · `views/<area>/screenshots.rs` | headless captures in both themes |

Style: `rustfmt --edition 2024 <your files>` — never `cargo fmt` on the workspace while others work in it. One component per file when it has substance. No comment except a one-line, non-obvious why.

## The path of a piece of data

```
screen() ──► store entity ──► Runtime::client(cx).call(server, cmd, params, Call) ──► gate ──► channel (ssh) ──► pupitred
```

- **The protocol goes through the client.** A command a screen reads or triggers must be in the gate's allow-list; the gate also checks that the server is known and that a named service is one the agent has just listed. The channel follows from the command (`contract::commands`): beat for what is reread on a timer, work for a long command, follow for a journal, privileged for what the contract reserves. `Call::new().privileged()` forces the root channel, `.secrets(json)` writes the secrets line.
- **Something this computer adds or holds** — a key, a token, a local path, an `ssh`, a file — is an app-wide service, not a call from a draw: look in the guide's table before writing one (`Runtime::ssh_target`, `Secrets`, `SudoPasswords`, `Forwards`, `open_link`…).
- **A screen names, the client validates.** A server identifier, a project name, a label, an action. No free string from the interface reaches a shell (`docs/security.md`).
- **The result is kept as it came.** `Result<T, CallError>` lands in a `Load<T>`; the store does not complete it: what the agent did not say, the screen does not show. `scaffold::refused` renders the agent's `message` then its `fix`; the app's own refusals are worded in `i18n/refusals.rs` or in the area's strings.
- **No secret in a store, a log or a command.** A secret leaves on the secrets line and is never kept after sending; one that must stay is a keychain item, through `Secrets`.
- **Never a read or a write from a draw.** A `screen()` or `render` function runs on every frame: a refused read would start again each time. Read when the store is made, on a gesture, on `Switched`, or on the beat.

## Adding a screen, in order

1. **The protocol type.** The command and its result exist in `docs/contracts/agent-protocol.md` and in `@pupitre/shared/agent-protocol`, and `bun run contracts:export` has carried them into `schema.json`. Otherwise, stop: the need is flagged to the owner and the contract is amended first.
2. **The gate.** A command no screen called yet enters the allow-list of `agent-client/src/gate.rs`; a new command in the contract is refused to screens until then, on purpose.
3. **The texts**, `i18n/<area>.rs`: one snake_case field per sentence, named for where it shows, in the struct and in `EN` and `FR`. A singular/plural pair is one `Plural`; placeholders are filled with `fill(text, &[("name", …)])`. Shared words (`cancel`, `retry`, `field_required`…) are in `common.rs`. No sentence in a view.
4. **The store**, `views/<area>/store.rs`: an entity holding one `Load<T>` per reading — `Loading`, `Ready(T)`, `Refused(CallError)`, never a bare `Option` — and a `Pending` for the gestures, with `impl Gestures`. It is reachable through `Store::get(cx)`, made on first use and kept as a global, and it subscribes to `Servers`' `Switched` to drop the previous server's state.
5. **The view**, if the screen is a page: its variant in `stores/navigation.rs::View`, its arm in `views/router.rs`, `pub mod <area>;` in `views/mod.rs`, its entry in the shell's sidebar and its command in the palette if it is expected there. These are shared files: add, never reshape.
6. **The screen**, `views/<area>/mod.rs::screen`: `Screen::new(id, title).eyebrow(…)` with `Section`s on `Panel`s and `Fact`s; sub-components in sibling files.
7. **The demo**, `demo/areas/<area>.rs::answer(demo, cmd, params)`, registered in `AREAS` of `demo/areas/mod.rs`, with its recorded data under `app/demo/<area>/`: `bun run dev:desktop` then shows the screen working.
8. **The tests**: the store, the width matrix, the screenshots — below.

## Components

- **Look for the primitive before writing**: `Button`, `IconButton`, `ConfirmButton` / `ConfirmDialog`, `Dialog`, `Menu`, `Select`, `Combobox`, `NumberField`, `TextField`, `Field`, `CheckBox` / `CheckLine`, `Switch` / `SwitchLine`, `RadioGroup`, the tab bars of `tabs.rs`, `Details`, `FoldingSection`, `Popover`, `Hint`, `Callout`, `CopyField`, `Toast`, `Table`, `VirtualList`, `StatusDot`, `StatePill`, `SkeletonRows`, `EmptyState`, `ErrorNotice`, `WaitingNotice`, `WaitingLine`, `JournalPane`, `ServiceLogo`, `Icon` — the `pub use` lines of `crates/ui/src/lib.rs` are the list. If one is missing, it is born in `crates/ui` with a variant, never in the area's folder, and `views/gallery/` shows it in every state (`cargo run -p pupitre-desktop -- --gallery`).
- **A shell page starts with `scaffold::Screen`**: `eyebrow` is the context (the server's name on its pages), `title` is the thing or the page, `action` carries the gestures on the whole thing, `tabs` a tab bar, `fill` when the body holds its own height. A step of a flow is `Screen::new(…).column().plain()`. No page draws its own header: a hand-made one does not pass the width matrix.
- **Every section is `ui::Section`**: its title, `aside` for what qualifies it, `action` for its gestures on the same line. **Every frame is `ui::Panel`**: `list()` for rows, `inset(Inset::Lg)` for air. **Every fact is `ui::Fact`**. A page does not write the same piece of data twice.
- **Every gesture answers where it was made.** The store runs it through `self.gesture(key, cx, work, done)`; the button reads `.loading(store.pending.is(key))`. A second press while the first is out is ignored by `gesture`. A form ends on its button at the foot (`ui::ActionBar`), active when something has changed; a refused field carries its sentence under it.
- **A confirmation is `ConfirmButton`** when it fits on the gesture's line, a `Dialog` when it carries a consequence to read or several outcomes. Never a red block drawn in the card.
- **A button that has only an icon is `ui::IconButton`**, which carries its tooltip; an icon + label button carries none.
- **Tokens only**: `cx.theme().colors.*`, `ui::tokens::*`, the type helpers (`font_data()` for any data, `text_small()`…), sizes through `ui::scale::u`. State colours for state only. Never a colour, a size or a duration written by hand.
- **State is read by shape first**: filled dot for online, empty circle for stopped, struck dot for failed, breathing dot for in progress. Colour confirms.
- **Every wait says what is happening** (`ui::WaitingLine`, `SkeletonRows` with its sentence): never a spinner alone. **Every error says the remedy** (`refused(…).retry(label, handler)`).
- Lucide only (`IconName`, `crates/ui/assets/icons/*.svg`, 1.5 stroke), never coloured. An action button carries its icon before its label.
- No shadow, no gradient, no illustration, no description that narrates the screen.

## Example: the Access page, as it is written

A server's access keys: the list comes from the agent (`access.list`), what touches this computer — drawing a key, keeping it in the keychain, revoking it — stays in the store and in `views/access/held.rs`. Excerpts from `views/access/` — open the files for the rest.

### The store — `views/access/store.rs`

```rust
pub struct Access {
    server: Option<String>,
    pub keys: Load<Vec<AccessKey>>,
    pub held: Held,
    pub refused: Option<(String, CallError)>,
    pub gesture: Gesture,
    pending: Pending,
    read: Option<Task<()>>,
    _switched: Subscription,
}

impl Gestures for Access {
    fn pending(&mut self) -> &mut Pending {
        &mut self.pending
    }
}

impl Access {
    /// A read keeps the rows on screen: only another server starts from the wait again.
    pub fn reread(&mut self, cx: &mut Context<Self>) {
        let Some(server) = self.server.clone() else {
            return;
        };
        let client = Runtime::client(cx);

        self.read = Some(cx.spawn(async move |this, cx| {
            let answer = client
                .call::<AccessListResult>(&server, "access.list", (), Call::new())
                .await;

            let _ = this.update(cx, |this, cx| this.take(&server, answer, cx));
        }));
    }

    pub fn revoke(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(server) = self.server.clone() else {
            return;
        };
        let client = Runtime::client(cx);
        let keys = HeldKeys::get(cx);
        let params = AccessRevokeParams { id: id.clone() };
        let forgotten = id.clone();
        let work = async move {
            client
                .call::<AccessRevokeResult>(&server, "access.revoke", params, Call::new())
                .await
                .inspect(|_| keys.forget(&server, &forgotten))
        };

        self.refused = None;
        self.gesture = Gesture::Idle;
        self.gesture(revoke_key(&id), cx, work, move |this, answer, cx| match answer {
            Ok(_) => this.reread(cx),
            Err(error) => this.refused = Some((id, error)),
        });
    }
}
```

`Access::get(cx)` makes the entity once, reads on creation, and on `Switched` resets to `Load::Loading` and reads again. `take` drops an answer that arrives for a server the reader has left. The refusal of a gesture lands beside the row that made it (`refused`, `gesture`), not in `keys`.

### The screen — `views/access/mod.rs` · `keys.rs`

```rust
pub fn screen(window: &mut Window, cx: &mut App) -> AnyElement {
    let store = Access::get(cx);
    let words = &t(cx).access;
    let eyebrow = Servers::get(cx)
        .read(cx)
        .server()
        .map(|server| server.name.clone())
        .unwrap_or_default();

    Screen::new("access", words.title)
        .eyebrow(eyebrow)
        .child(keys(&store, None, words.keys_title, window, cx))
        .child(usage(cx))
        .into_any_element()
}
```

`keys` is a `Section` — its count in `aside`, "New key" in `action` — that draws each state of the reading:

```rust
let body: AnyElement = match &access.keys {
    Load::Loading => {
        SkeletonRows::new("access-reading", strings.access.keys_reading, 2).into_any_element()
    }
    Load::Refused(error) => {
        let store = store.clone();

        refused("access-refused", error, cx)
            .retry(strings.common.retry, move |_, cx| {
                store.update(cx, |access, cx| access.reread(cx));
            })
            .into_any_element()
    }
    Load::Ready(_) if shown.is_empty() => Panel::new()
        .inset(Inset::Lg)
        .child(EmptyState::new(strings.access.keys_none).icon(IconName::KeyRound).detail(strings.access.keys_none_detail))
        .into_any_element(),
    Load::Ready(_) => Panel::new().list().children(/* one row per key */).into_any_element(),
};
```

A row revokes through a `ConfirmButton` that waits on `pending.is(&revoke_key(id))`; creating a key opens a dialog kept with `window.use_keyed_state`. The same section is reused on a project's configuration, narrowed by `project`.

An **onboarding step** is not read this way: `views/onboarding/machine.rs` says what entering a step triggers, and the store runs the effect.

### The store test — in `views/access/store.rs`

```rust
#[gpui::test]
fn a_refused_list_is_kept_and_a_later_answer_replaces_it(cx: &mut TestAppContext) {
    let access = cx.update(|cx| {
        testing::app(Locale::En, cx);
        Access::get(cx)
    });

    testing::settle(&cx.executor());

    access.update(cx, |access, cx| {
        let server = access.server.clone().unwrap_or_default();

        assert!(access.keys.refusal().is_some());

        access.take(&server, Ok(AccessListResult { keys: vec![key("ci", None)] }), cx);

        assert_eq!(access.keys.ready().map(Vec::len), Some(1));
    });
}
```

`testing::app` wires the app on a launcher that reaches nothing; `testing::show_recording("demo-atelier", cx)` puts a recorded server on screen. Settle with `testing::settle(&cx.executor())`, **never `run_until_parked`**, and run a suite under a wall-clock limit (`timeout 300 <test binary>`).

### The demo — `demo/areas/access.rs`

`answer(demo, cmd, params)` returns `Some(…)` for the area's commands: `access.list` from `app/demo/access/keys.json`, minus what a gesture revoked and plus what one created, kept in the demo's state folder so the next read shows it. An answer has the contract's shape: the same types deserialize it.

### The screenshots — `views/access/screenshots.rs`

An ignored test, macOS only, that opens the shell on the view with `screenshots::shell_on(&mut cx, Locale::En, View::Access)`, hands the store a recorded answer, and writes both themes with `both_themes(&mut cx, window, "access")` under `target/screenshots/`.

## Before handing back

1. The command and the type come from `contract::schema`; nothing is redeclared by hand, and the gate allows the command.
2. The screen only sends identifiers; no read or write starts from a draw.
3. The store keeps the answer as it came; `fix` reaches the screen as the agent wrote it; no sentence outside `i18n`, each one in `EN` and `FR`.
4. `Screen` · `Section` · `Panel` · `Fact`; tokens only; no primitive reinvented outside `crates/ui`; one component per file.
5. Every gesture runs through `gesture` and shows its wait on the control that made it; every wait says what is happening; every error says the remedy; every icon-only button is an `IconButton`.
6. Tests: the store with `#[gpui::test]`; the width matrix passes (`views::router::tests` runs `testing::width_matrix` over every view at 940, 1200, 1440 and 1600 px); keyboard and focus where the screen has a dialog or a form (`crates/ui/src/testing.rs::rooted`, `press(key)`); the demo answers the area's commands (`cargo test -p pupitre-desktop demo`).
7. `rustfmt --edition 2024 <your files>`, `cargo clippy -p pupitre-desktop --all-targets -- -D warnings`, `cargo test -p pupitre-desktop` green. Then the screen itself: `cargo test -p pupitre-desktop screenshots -- --ignored` and the images under `target/screenshots/` looked at in both themes, or `bun run dev:desktop` and the screen opened. Never point the app at a real server, never open a window from a test.
