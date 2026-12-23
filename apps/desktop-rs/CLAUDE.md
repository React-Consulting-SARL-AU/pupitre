# apps/desktop-rs

The desktop app, a native Rust program drawn with GPUI. Internals → [`docs/desktop.md`](../../docs/desktop.md) · protocol → [`docs/contracts/agent-protocol.md`](../../docs/contracts/agent-protocol.md) · migrations → [`docs/contracts/config-migrations.md`](../../docs/contracts/config-migrations.md) · design → [`DESIGN.md`](../../docs/product/DESIGN.md) · building a screen → `desktop-screens` skill.

It replaced the Electron app of 2.x in 3.0.0 ([decision 0023](../../docs/decisions/0023-desktop-app-in-rust-on-gpui.md)); that app is in the history under the tag `v2.7.0`. What remains is the import of its data folder (`crates/data`), which is why the word Electron still appears in the code.

Fixed choices: `gpui-pre` and `gpui-base` at the exact versions pinned in `Cargo.toml` · terminals through `alacritty_terminal` under tmux's control mode, never a local pty · the system's `ssh`, never an SSH library · Lucide icons only · `unsafe` forbidden workspace-wide.

## What the app never does

- It has no second model: it displays what `snapshot` returns. New information appears in the agent first.
- A screen never reaches a server by itself: it goes through `Runtime::client(cx)`, whose gate (`crates/agent-client/src/gate.rs`) lets through only the commands of its allow-list, to a known server and a service the last snapshot declared.
- Never one `ssh` per call: one client for every server (`crates/agent-client`), seven channels per server. → [channels](../../docs/desktop.md#the-channels-to-the-agent)
- Never `~/.ssh/config` rewritten: the SSH config is the app's own (`<data folder>/ssh/config`, `-F`), shared through an `Include` line on an explicit gesture. → [SSH](../../docs/desktop.md#ssh-configuration-keys-sharing)
- Never a secret in a store, a log, a command or a command line: the protocol's secrets line (`Call::secrets`), `SSH_ASKPASS` for a password, forgotten after sending. → [key](../../docs/desktop.md#placing-the-key-on-a-server)
- Never the bearer token, nor any secret, outside the system keychain (`data::vault`). Without an account, only a development build installs; the build kind follows the platform, not the folder. → [account](../../docs/desktop.md#the-account-and-the-installation)
- Never a heavy file on the agent's channel: `rsync` or `scp` on the app's SSH configuration (`views/transfers`). → [transfers](../../docs/desktop.md#the-transfers)
- Never an app file rewritten without a revision: every file of the data folder goes through `data::files::VersionedFile`, with one numbered entry per change of shape in `crates/data/src/migrations.rs`. → [files](../../docs/desktop.md#the-files-the-app-keeps)
- Never `upgrade` of the modules before `agent.upgrade`, channel closing, `agent.migrate`. → [update](../../docs/desktop.md#updating-the-agent)
- Never a tmux client attached to a pty: scrollback, search and links stay the app's. → [terminals](../../docs/desktop.md#the-terminals)
- Never an onboarding screen that acts from a draw: `views/onboarding/machine.rs` decides, the store executes. → [onboarding](../../docs/desktop.md#the-onboarding)
- Never the Pupitre 2 data folder written: the import reads it, and `--data` opens it read only.
- Never a read or a write started from a draw (`render`, `screen()`): a refused read would start again on every frame. Read when the page opens, on a gesture, or on the beat.
- Behind a closed account gate nothing reaches a server: no channel opens, no snapshot is read, no kept forward reopens. A gate closing mid-session closes the channels, forgets the snapshot, ends the open forwards and detaches the terminals (tmux keeps running on the server). Only the gate and Settings show. See `stores::gate`.

## Screens

- The nearest existing screen under `views/` is the model: `mod.rs`, `store.rs`, strings, demo answers in `demo/areas/<area>.rs` so `--demo` shows it working.
- Commands a screen calls are typed in `contract::schema` and allowed by `crates/agent-client/src/gate.rs`. A command no screen called yet is added there by whoever owns the protocol, not patched in passing.
- A gesture shows its wait from the store (`Pending`); after a gesture, `Snapshot::reread`: nothing is guessed between two snapshots. A refusal is shown where it happened, with the agent's `message` and `fix` as it wrote them; our own refusals are worded in `i18n/refusals.rs`.
- No sentence outside `i18n/<area>.rs`, in `EN` and `FR`; shared words live in `common.rs`. No description that narrates the screen.
- A form ends on its button at the foot, active when something changed; a refused field carries its sentence under it.
- Every screen passes the width matrix (`testing::width_matrix`) from 940 px (the window's minimum) up: a hand-made header does not, `scaffold::Screen` does.
- Reach a server through `Runtime::ssh_target(cx, id)` and `Runtime::get(cx).ssh`: servers are looked up at connect time.
- `memory.json` is read back from one version to the next and filled by the import: a key already in use keeps its name.
- The demo's snapshot recordings (`demo/atelier.json`, `demo/labo.json`) are shared: add fields, never reshape.
- `contract/app.json` and `contract/release-manifest.fixtures.json` are written by `bun run contracts:export`: never edit them by hand.

## Tests and checks

- Never `run_until_parked`, never an unbounded run: settle with `testing::settle(&cx.executor())` and run suites under a wall-clock limit (`timeout 300 <test binary>`).
- CI builds this workspace on macOS, Ubuntu 22.04 and Windows Server 2025: the Linux and Windows code is compiled nowhere else, so write `cfg(windows)` and `cfg(target_os = "linux")` branches for that job to read.
- Screenshots (`cargo test -p pupitre-desktop screenshots -- --ignored`, in `target/screenshots`) or the running demo are looked at before announcing a screen change: green tests are not enough.
- Never point the app at a real server from an agent, never open a window on screen from a test. Run it with `bun run dev:desktop` (`--demo`) or `--data "<a Pupitre 2 data folder>"` (read only).
- `lint:fix` formats the whole workspace: not while other agents work in it, and never `cargo clean`; format only your files with `rustfmt --edition 2024 <files>`. Another agent's build error is theirs: report it.
