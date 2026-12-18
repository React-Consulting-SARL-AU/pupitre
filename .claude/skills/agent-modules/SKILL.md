---
name: agent-modules
description: "Write a `pupitred` module in the crate of its category under `apps/agent-rs/crates/` (`db/src/redis/`, `runtime/src/python/`…) — `mod.rs`, `manifest.rs`, `module.rs`, `tests.rs`, the `modules::Module` trait, idempotent named steps, the `sys` helpers, `step` events, `failed`/`warned` accounting and replay command, registration in the crate's `register`, sentences in `crates/i18n`, `modtest`'s fake system, recorded transcripts, a run on the Docker test VPS. Use whenever a catalogue module is added or modified."
---

# Agent modules

A catalogue service is a module: it checks itself, installs, configures, updates, uninstalls and reports its state, on Ubuntu 22.04 and 24.04, `amd64` and `arm64`. The app knows no module by name: it displays the manifests that `catalog` returns, so a new module appears without rebuilding the app.

Read the closest neighbour before writing: a runtime per mise, `runtime/src/python`; a database, `db/src/postgres` or `db/src/redis`; a tool that talks to an API, `tool/src/neon`; SSH or firewall, `core-modules/src/hardening`; the machine's base, `core-modules/src/system`; an exposure, `exposure/src/cloudflare`; an AI agent, `ai/src/claude` (skills and preferences embedded from `ai/assets/agents/`). A module follows its neighbours' helpers and step names for the same gestures.

## Where things live

Paths under `apps/agent-rs/`.

| File | Role |
| --- | --- |
| `crates/<category>/src/<name>/{mod,manifest,module,tests}.rs` | the module; `mod.rs` exports `ID` and `Module` |
| `crates/<category>/src/lib.rs` | `register(registry)`: one `registry.register(<name>::Module)` line per module |
| `crates/<category>/src/tests.rs` | the category's registry for tests, and `run_transcripts` over its recorded folder; a new module adds its line |
| `crates/i18n/src/catalog/modules.rs` | every sentence of every manifest and module, French and English |
| `crates/sys/src/` | the helpers (`apt`, `systemd`, `file`, `user`, `env`, `net`), `fake.rs` (`FakeSys`, `FakeState`), `lock.rs` |
| `crates/modtest/src/` | `new_context`, `Options`, `values`, `secrets`, `run_transcripts` |
| `testdata/internal/modules/<category>/testdata/*.jsonl` | recorded transcripts |
| `test/vps/` | the throwaway server in a container |
| `packages/shared/src/catalog` · `docs/contracts/service-catalog.md` | the catalogue's contract: a new module has its entry and its row there |

Categories: `core-modules` (`core.*`), `runtime`, `db`, `ai`, `editor`, `exposure`, `tool`. The identifier is `<category>.<name>` (`db.redis`); the manifest's category is the contract's (`database`). `Registry::register` panics on a manifest the schema refuses, a duplicate identifier, or a `managed` field without a `connection`. `crates/pupitred/src/main.rs` already calls each `register`.

What the customer chooses belongs to the module: the version when several exist, the port when a service listens, the account names the module creates. Each field carries the `default` that reproduces the previous behaviour; a name that reaches an SQL query or a configuration file is held to an identifier pattern and falls back to the default.

A step name, a file's path and bytes, an error code, an event: servers installed by earlier agents replay them and the recorded transcripts compare them. Changing one in an existing module is a behaviour change to decide, not a refactoring.

## Rules specific to modules

Complementing `apps/agent-rs/CLAUDE.md` (no script on disk, argv only, no secret logged, no inbound connection, contract from `packages/shared`, root does not follow a link from `dev`):

- A secret reaches a program through its standard input or environment (`user::run_with` and `Input`), because `ps` reads an argv. The journal masks any secret known to the context, but a secret is never written in a message.
- A module never talks to another module: what it needs, it declares in `requires`.
- A module reads its values from the manifest and writes under `/etc/pupitre/`, `/var/lib/pupitre/` and the configuration of what it installs, nothing else.
- Nothing without a valid licence: the engine refuses `install` with `license_required`; a module does not bypass it.

## The trait

```rust
pub trait Module: Send + Sync {
    fn manifest(&self) -> Manifest;
    fn check(&self, ctx: &Context) -> Result<Status>;
    fn install(&self, ctx: &Context) -> Result<()>;
    fn configure(&self, ctx: &Context) -> Result<()>;
    fn upgrade(&self, ctx: &Context) -> Result<()>;
    fn uninstall(&self, ctx: &Context) -> Result<()>;
    fn status(&self, ctx: &Context) -> Result<Status>;

    fn account(&self) -> Option<&dyn Account> { None }
    fn refreshed_on_start(&self) -> bool { false }
    fn preflighter(&self) -> Option<&dyn Preflighter> { None }
}
```

| Method | Does | Does not |
| --- | --- | --- |
| `check` | fills in `installed`, `version`, `configured`, `upgradable`; serves the probe, the replay and `upgrade` | modify anything |
| `install` | packages, binaries, folders | the configuration that depends on the user's values |
| `configure` | configuration files, accounts, secrets, systemd unit | reinstall |
| `upgrade` | updates the package or version, then replays `configure` | change the chosen values |
| `uninstall` | removes what the module installed: package, configuration, its `/etc/pupitre/env` key | touch the data or what the customer installed themselves |
| `status` | completes `check` with `state`, `port`, `unit`, `credentials` (values are keys of `/etc/pupitre/env`, never secrets) | trigger an action |
| `preflighter` | what only the machine knows about a field (port taken, folder occupied), called by `install.check`: `modules::port_taken(ctx, "port")` | check a format: the engine applies the manifest's constraints itself |
| `account` | how `service.status` asks a vendor CLI whether `dev` is signed in | run on a snapshot |
| `refreshed_on_start` | `true` when `configure` only lays what the binary ships, so the daemon replays it at start | — |

`status.service(&manifest)` converts a `modules::Status` into the contract's `ServiceStatus`; a module does not build that type. The engine resolves `requires` and `conflicts`, chains `install` then `configure` per module (`configure` only runs if `install` did not fail), writes `/var/lib/pupitre/report.json`, and `upgrade` only touches modules whose `check` says `installed`.

## Steps

A method is a series of short, named steps; each checks before acting and returns `Outcome::Skipped` if the work is done, which is what makes `install` replayable in under 30 seconds.

```rust
ctx.step("install-package", || {
    if apt::installed(ctx, PKG) {
        return Ok(Outcome::Skipped);
    }

    apt::install(ctx, &[PKG])?;

    Ok(Outcome::Done)
})
```

- A failing step (`Outcome::Failed`, an error, a panic) stops that module, lands in `failed[]` with its replay command (`sudo pupitred install --only=db.redis`, from `modules::replay(id)`; a gesture not replayed through `install` uses `ctx.replaying("…")`), and the following modules continue.
- `ctx.warn("…")` signals a non-blocking problem: it feeds `warned[]` and sets the module to `warn`.
- Names are kebab-case, verb and object (`install-package`, `write-config`, `create-app-user`). A step over about twenty lines is split; a method chaining several is a list of calls to small functions, each holding one step (`write_config(ctx)?`, `store_password(ctx)?` in `db/src/redis/module.rs`).
- `ctx.once("apt-update", || …)` runs its body once per installation, all modules combined. `ctx.log(…)` writes to the module's journal.

## Values and secrets

Fields arrive through `ctx.value`, `ctx.string`, `ctx.int`, `ctx.bool`, `ctx.string_list` (the manifest's `default` when the app sent nothing) and `ctx.secret`, `ctx.secret_list` for `secret` fields.

A secret comes from the protocol's secret stream, never from `params`: one line grouped by module identifier (`{ "db.redis": { "password": "…" } }`, `InstallSecrets` in `docs/contracts/agent-protocol.md`), each module receiving only its own entry. The engine keeps modules, `config` and secrets in `/etc/pupitre/install.json` (0600 root) so that `sudo pupitred install --only=<module>` replays with the same values; a module does not read that file.

A secret is written to `/etc/pupitre/env` through `env::set(ctx, "REDIS_PASSWORD", &value)?`, which returns whether the file changed (`false` gives the step's `Skipped`), and into the configuration file that needs it, in 0600 or 0640 root. A `secret` field with `generate: true` arrives already generated by the app.

Sentences (summary, labels, helps, messages) are keys of `crates/i18n/src/catalog/modules.rs`, read with `t!("module.db.redis.port.label")`: one `Message { fr, en }` per key, neither empty. No sentence in a module.

## `sys` helpers

All take `ctx` first (`&dyn sys::Context`, which `modules::Context` satisfies), log the command and path but never a content, and return `sys::Result`. Read the helper's file for signatures. What is not obvious:

- `apt`: runs with `DPkg::Lock::Timeout=600` (waits up to ten minutes for `unattended-upgrades`); `update` runs once per installation, `refresh` at every call (after adding a repository), `refresh_added` removes the added repository if apt cannot read it; `fix` repairs an interrupted dpkg; `upgrade` returns whether a new version was installed; a repository key is placed only if its fingerprint is one `apt::pinned(url)` names.
- `systemd`: `write_unit` runs `daemon-reload`; `state` reads systemd, never guesses.
- `file`: `write_atomic` writes a temporary file in the same folder then renames; `same`/`same_at` compare content (and mode) for idempotence; `ensure_line`, `ensure_block` and `remove` say whether they changed anything; `ensure_block` family manages a named block in a file someone else owns.
- `user::run(ctx, "dev", &[…])` runs as the named user with `user::environment`, argv only, returns stdout; what goes through `Input.stdin` never reaches the journal.
- `env`: `/etc/pupitre/env` in 0600 root; `set` and `unset` say whether the file changed.
- `net::listening(ctx)` lists listening TCP ports.
- `lock` takes no context: the engine, migrations, keys, backups and update hold it, never a module.

## Tests

`modtest::new_context(&fake, Options { manifest, values: modtest::values(json), secrets: secrets(&[…]), held, emit, now, .. })` builds a context on `FakeSys`, a machine in memory that never touches the host. `fake.lock()` gives its `FakeState` to seed and read back: `files`/`modes`/`owners`, `packages`/`upgrades`/`fail_package`, `units`/`restarts`, `replies`/`answer`/`fail_program`/`fail_line`/`fail_once`, `calls`/`commands()`, `fed_to`, `env_value`. Without `now`, the clock advances 10 ms per read. `ctx.events()` returns step events; `ctx.output()` the journal lines, secrets masked.

Three tests minimum per module (see `db/src/redis/tests.rs`): a replay on an installed machine that only skips and restarts nothing; no secret in `ctx.output()` and the secret stored in `/etc/pupitre/env`; a failing step reporting its replay command. A manifest's result is held to the schema with `contract::validate_value("ServiceStatusResult", &status.service(&manifest()))`.

## Recorded transcripts

Each `.jsonl` under `testdata/internal/modules/<category>/testdata/` is a conversation (`> ` request, `$ ` secrets line, `< ` expected output, `@key value` directive, `#` comment) replayed against the real handlers, recorded by agent 2.7.0; it holds every later agent to the same bytes. An existing transcript changes only with the behaviour it records, on purpose. Nothing here records one: a new transcript is a file in the same format next to the others.

## On a real system

Unit tests do not prove an `apt` line. Try the module on the container of `test/vps` (`README.md` there), never on one of the owner's machines:

```bash
bun --cwd=apps/agent-rs run build:dev
cd apps/agent-rs/test/vps && docker compose up -d --build
```

Install from the app (a development run pushes the agent found under `PUPITRE_AGENT_DIST`, here `apps/agent-rs/dist/dev`, onto the server added at `127.0.0.1:2222`), then on the machine `sudo pupitred install --only=<category>.<name>` (the replay, which only skips) and `sudo pupitred report`, and check by hand what the module promises (port bound to `127.0.0.1`, password required, nothing of the secret in `/var/log/pupitre.log` or the report). No automated integration suite exists against a server; say in the hand-back what was run and what it answered.

Lint and tests: `bun --cwd=apps/agent-rs run lint` and `run test`; while iterating, the category's crate alone, `cargo test --locked -p pupitre-db` (`pupitre-core-modules` for `core.*`).
