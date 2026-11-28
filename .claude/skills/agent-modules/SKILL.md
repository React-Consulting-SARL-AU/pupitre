---
name: agent-modules
description: "Write a `pupitred` module in the crate of its category under `apps/agent-rs/crates/` (`db/src/redis/`, `runtime/src/python/`…) — `mod.rs`, `manifest.rs`, `module.rs`, `tests.rs`, the `modules::Module` trait, short named idempotent steps, the `sys` helpers, `step` events, `failed`/`warned` accounting and replay command, registration in the crate's `register`, sentences in `crates/i18n`, reading the closest neighbouring module before writing, unit tests on `modtest`'s fake system, recorded transcripts, a run on the Docker test VPS. Use whenever a catalogue module is added or modified."
---

# Agent modules

A catalogue service is a **module**: a unit of code that knows how to check itself, install, configure, update, uninstall and report its state, on Ubuntu 22.04 and 24.04, `amd64` and `arm64`. The app knows no module by name: it displays the manifests that `catalog` returns. A module added here appears in the app without rebuilding the app.

## Governed files

Paths under `apps/agent-rs/` unless they start elsewhere.

| File | Role |
| --- | --- |
| `crates/<category>/src/<name>/manifest.rs` | the manifest, conforming to `docs/contracts/service-catalog.md`, and the identifier |
| `crates/<category>/src/<name>/module.rs` | the `modules::Module` implementation and its steps |
| `crates/<category>/src/<name>/tests.rs` | the unit tests on a fake system |
| `crates/<category>/src/<name>/mod.rs` | the folder's `mod` lines and what it exports (`ID`, `Module`) |
| `crates/<category>/src/lib.rs` | `register(registry)`: one `registry.register(<name>::Module)` line per module |
| `crates/<category>/src/tests.rs` | the category's registry for tests, and `transcripts()` over its recorded folder |
| `crates/modules/src/` | the `Module` trait, the `Context`, the `Registry`, the engine, validation, preflight, the journal |
| `crates/modtest/src/` | `new_context`, `Options`, `values`, `secrets`, the demonstration modules `Passing` and `Failing`, `run_transcripts` |
| `crates/sys/src/{apt,systemd,file,user,env,net}.rs` | the system helpers, all taking a `&dyn sys::Context`; `net` says what is already listening |
| `crates/sys/src/fake.rs` | `FakeSys` and `FakeState`, the machine in memory the tests seed and read back |
| `crates/sys/src/lock.rs` | the machine's file locks: installation, migration, keys, backups, update |
| `crates/i18n/src/catalog/modules.rs` | every sentence of every manifest and module, French and English |
| `contract/schema.json` | the JSON Schema exported from `packages/shared`; `crates/contract` holds the types and validates against it |
| `testdata/internal/modules/<category>/testdata/*.jsonl` | recorded protocol transcripts the category is held to |
| `test/vps/` | the throwaway server in a container, where a module is tried for real |
| `packages/shared/src/catalog` | the catalogue's contract; a new module has its entry there |
| `docs/contracts/service-catalog.md` | manifest, categories, fields, presets, and the table of modules |
| `docs/contracts/agent-protocol.md` | `install`, `uninstall`, `upgrade`, `report`, `step` events, secret stream |
| `docs/contracts/config-migrations.md` | what it costs to rename a field already answered on a machine |

The category crates: `core-modules` (`core.*`), `runtime`, `db`, `ai`, `editor`, `exposure`, `tool`.

## State of the repository

The catalogue is complete: the modules of `docs/contracts/service-catalog.md` exist in the category crates, `crates/sys` carries the helpers and the lock, `modtest` the test context. A new module is added next to the others: read the closest neighbour before writing — a runtime per mise looks like `runtime/src/python`, a database like `db/src/postgres`, a tool that talks to an API like `tool/src/neon`.

What the customer chooses is part of the module: the **version** when several can be installed, the **port** when a service listens, the **account names** the module creates. Each field carries the `default` that reproduces the previous behaviour, and a name that goes through an SQL query or a configuration file is held to an identifier pattern, falling back to the default rather than an unrecognised value.

**What a server already holds does not move.** A step name, a file's path and bytes, an error code, an event: servers installed by any earlier agent replay them, and the recorded transcripts compare them. Changing one in an existing module is a change of behaviour to decide, not a refactoring.

## Prohibitions

Taken from `apps/agent-rs/CLAUDE.md` and `docs/security.md`. A PR that violates one of them is refused.

- **No script dropped on the customer's disk.** No `.sh`, no source file, no archive. A binary, `/etc/pupitre/` in 0600 root, generated systemd units, configuration files.
- **No command line built as a string.** Always an argv: `user::run(ctx, "dev", &["redis-cli", "ping"])`. Never `sh -c` with a value coming from the protocol, a manifest or a file.
- **No secret logged, and none in an argv.** Neither in `/var/log/pupitre.log`, nor in a `step` event, nor in the report, nor in an error; `ps` reads an argv, so a secret reaches a program through its standard input or its environment (`user::run_with` and `Input`). The journal replaces with `[secret]` any secret value known to the context; a secret is nonetheless never written in a message.
- **No inbound connection, no network call other than outbound HTTPS** to the platform or a package repository.
- **Nothing without a valid licence**: the engine refuses `install` with `license_required`; a module does not bypass this check.
- **The contract comes from `packages/shared`** through `contract/schema.json`: a protocol or manifest type is not redeclared by hand.
- **Root does not follow a link from `dev`.** Under `/home/dev`, write through the helpers, which go through `sys::trusted`, never through a hand-resolved path.

## Anatomy of a module

```
crates/db/src/redis/
├── mod.rs        mod lines, pub use manifest::ID and module::Module
├── manifest.rs   the manifest and the identifier
├── module.rs     the unit struct, impl modules::Module, the steps
└── tests.rs      idempotence, no secret, a failing step
```

The folder is in the crate of the manifest's category. The identifier is `<category>.<name>` (`db.redis`), the manifest's category is the contract's (`database`). The module is registered by one line in the crate's `register`:

```rust
// crates/db/src/lib.rs
pub fn register(registry: &mut Registry) {
    registry.register(mailpit::Module);
    registry.register(mongodb::Module);
    registry.register(mysql::Module);
    registry.register(postgres::Module);
    registry.register(redis::Module);
}
```

`Registry::register` validates the manifest against the schema and panics on a manifest the contract refuses, on an identifier registered twice, and on a `managed` field without a `connection`. `crates/pupitred/src/main.rs` calls each category's `register`; a new module adds nothing there.

### The trait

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

pub struct Status {
    pub installed: bool,
    pub configured: bool,
    pub version: String,
    pub versions: Vec<String>,
    pub upgradable: bool,
    pub state: ServiceState,
    pub port: i64,
    pub unit: String,
    pub path: String,
    pub credentials: BTreeMap<String, String>,
}
```

| Method | Does | Does not |
| --- | --- | --- |
| `manifest` | returns the manifest, constant | read the system |
| `check` | fills in `installed`, `version`, `configured`, `upgradable`; serves the probe, the replay and `upgrade` | modify anything |
| `install` | packages, binaries, folders | the configuration that depends on the user's values |
| `configure` | configuration files, accounts, secrets, systemd unit | reinstall |
| `upgrade` | updates the package or the version, then replays `configure` | change the chosen values |
| `uninstall` | removes what the module installed: package, configuration, `/etc/pupitre/env` key | touch the data or what the customer installed themselves |
| `status` | completes `check` with `state`, `port`, `unit` and `credentials`, whose values are **keys** of `/etc/pupitre/env`, never secrets | trigger an action |
| `preflighter` | what only the machine knows about a field — a port already taken, an occupied folder —, called by `install.check` | check a format: the engine applies the manifest's constraints itself |
| `account` | how `service.status` asks a vendor CLI whether `dev` is signed in | run on a snapshot |
| `refreshed_on_start` | `true` when `configure` only lays what the binary ships, so the daemon replays it at start on a machine left behind | — |

`status.service(&manifest)` converts a `modules::Status` into a `contract::ServiceStatus` for `service.status` and `snapshot`; a module does not build that type itself.

The engine resolves `requires` and `conflicts`, orders, chains `install` then `configure` for each requested module, and writes the report to `/var/lib/pupitre/report.json`. `upgrade` only touches the modules for which `check` says `installed`. A module never talks to another module: what it needs, it declares in `requires`.

### The steps

A method is a series of **short, named** steps. Each step checks before acting and returns `Outcome::Skipped` if the work is already done; this is what makes `install` replayable in under 30 seconds on an installed machine.

```rust
fn install(&self, ctx: &Context) -> Result<()> {
    ctx.step("install-package", || {
        if apt::installed(ctx, PKG) {
            return Ok(Outcome::Skipped);
        }

        apt::install(ctx, &[PKG])?;

        Ok(Outcome::Done)
    })
}
```

`ctx.step` emits the protocol's `step` event with `status: "start"`, then `"ok"`, `"skip"` or `"fail"`, and the duration `ms`. A step that fails (`Outcome::Failed`, an error, or a panic) stops **that module**, records it in `failed[]` with its replay command `sudo pupitred install --only=db.redis`, and returns a `StepError`; the following modules continue. The replay command comes from `modules::replay(id)`; a gesture that is not replayed through `install` replaces it with `ctx.replaying("…")`. A non-blocking problem is signalled with `ctx.warn("…")`, which feeds `warned[]`, attaches as a message to the step in progress and sets the module to `warn`. The engine (`crates/modules/src/engine.rs`) only runs `configure` if `install` did not fail; `crates/modules/src/context.rs` keeps the accounting.

Step names in kebab-case, a verb and an object: `install-package`, `write-config`, `create-app-user`, `enable-service`, `import-dumps`. A step that exceeds about twenty lines is split, and a method that chains several is a list of calls to small functions, each holding one step (`write_config(ctx)?`, `store_password(ctx)?` in `db/src/redis/module.rs`).

`ctx.once("apt-update", || …)` only runs its body once per installation, all modules combined; `ctx.log(…)` writes to the module's journal.

### Values and secrets

The manifest's fields arrive in the context: `ctx.value("engine")`, `ctx.string`, `ctx.int`, `ctx.bool`, `ctx.string_list` for `text`, `number`, `select`, `version`, `boolean` and lists, with the manifest's `default` when the app sent nothing; `ctx.secret("password")` and `ctx.secret_list` for `secret`.

A secret comes from the protocol's secret stream, never from `params`. `install`'s secret line has the shape of `config`, grouped by module identifier (`InstallSecrets` schema of `docs/contracts/agent-protocol.md`):

```json
{ "db.redis": { "password": "…" }, "db.postgres": { "app_password": "…" } }
```

The engine gives each module only its own entry; a malformed line is refused with `bad_request` before any installation. The engine keeps modules, `config` and secrets in `/etc/pupitre/install.json` (0600 root) so that `sudo pupitred install --only=<module>` replays with the same values; a module does not read this file.

A secret is written to `/etc/pupitre/env` through `env::set(ctx, "REDIS_PASSWORD", &value)?`, which returns whether the file changed — `false` if the value is already there, which gives the step's `Skipped` — and into the configuration file that needs it, in 0600 or 0640 root; it appears nowhere else. A `secret` field with `generate: true` arrives already generated by the app.

### The sentences

A manifest's `summary`, labels and helps, and any message a module words, are keys of `crates/i18n/src/catalog/modules.rs`, read with `t!("module.db.redis.port.label")`: one `Message { fr, en }` per key, neither empty. No sentence is written in a module.

### The `sys` helpers

All take `ctx` as first argument: a `&dyn sys::Context`, which `modules::Context` satisfies. They log the command and the path, never a content. They return `sys::Result`, which `?` carries into a step.

| Module | Functions | What it guarantees |
| --- | --- | --- |
| `apt` | `installed(ctx, pkg) -> bool`, `missing(ctx, &pkgs)`, `version(ctx, pkg)`, `update(ctx)`, `refresh(ctx)`, `refresh_added(ctx, source, &keyrings)`, `install(ctx, &pkgs)`, `fix(ctx)`, `remove(ctx, &pkgs)`, `upgrade(ctx, pkg) -> Result<bool>`, `download_key(ctx, url, path)`, `dearmor_key(ctx, url, keyring)` | `apt-get -o DPkg::Lock::Timeout=600 -o Dpkg::Use-Pty=0` under `DEBIAN_FRONTEND=noninteractive`: the lock timeout makes apt wait up to ten minutes for `unattended-upgrades` to let go instead of failing; `update` only runs once per installation, `refresh` at every call (after adding a repository), and `refresh_added` removes the added repository if apt cannot read it; `fix` repairs an interrupted dpkg; `upgrade` says whether a new version was installed; a repository key is placed only if its fingerprint is one `apt::pinned(url)` names |
| `systemd` | `enable`, `enable_later`, `disable`, `start`, `stop`, `restart`, `reload`, `active(ctx, unit) -> bool`, `loaded`, `state(ctx, unit) -> ServiceState`, `write_unit(ctx, name, &content)`, `diagnose`, `recent`, `journal` | `daemon-reload` after `write_unit`; the state read from systemd, never guessed |
| `file` | `read`, `exists`, `same(ctx, path, &content) -> bool`, `same_at` (content and mode), `write_atomic(ctx, path, &content, mode)`, `append`, `ensure_line(ctx, path, line) -> Result<bool>`, `ensure_block` / `read_block` / `has_block` / `remove_block` (a named block in a file someone else owns), `chown`, `chown_all`, `owner`, `mkdir_owned`, `ensure_owned`, `list`, `remove(ctx, path) -> Result<bool>` | write to a temporary file in the same folder then rename; `same` compares the content to make the step idempotent; `ensure_line`, `ensure_block` and `remove` say whether they changed anything |
| `user` | `home(name)`, `run(ctx, name, &argv) -> Result<String>`, `run_in(ctx, name, dir, &argv)`, `run_with(ctx, name, Input { dir, stdin, env, .. }, &argv)`, `stream_in`, `environment(name)`, `exists`, `create(ctx, name, shell)`, `groups` | `run` executes as the named user with the environment of `user::environment`, argv only, and returns the standard output; the command and its output are logged, secrets masked; what goes through `Input.stdin` never reaches the journal |
| `env` | `get(ctx, key) -> Result<Option<String>>`, `keys(ctx)`, `set(ctx, key, value) -> Result<bool>`, `unset(ctx, key) -> Result<bool>` | `/etc/pupitre/env` in 0600 root, values never logged; `set` and `unset` say whether the file changed |
| `net` | `listening(ctx) -> Ports`, `Ports::has(port)` | the listening TCP ports: what a preflight sets against an already taken port (`modules::port_taken(ctx, "port")`) |
| `lock` | `acquire(path) -> Result<Option<Held>>`, `hold(path, wait) -> Result<Held>` | an exclusive file lock; `acquire` does not wait, `hold` waits until the deadline. Takes no context: the engine, the migrations, the keys, the backups and the update hold it, never a module |

Read the helper's file before using a function this table only names: its signature is there, and so is the neighbour that already calls it.

## Reading the delivered modules

The modules in the category crates are the reference: order of steps, apt pitfalls, files written and their paths, idempotence markers. Before writing, read the one that already does the closest thing:

| What is being written | Module to read |
| --- | --- |
| the machine's base: repaired dpkg, packages, swap, system limits, time zone, `dev` user, shell configuration, the agent's units | `core-modules/src/system` |
| what touches SSH or the firewall: ufw, fail2ban, the `sshd` fragment, root closed **only if** a key opens `dev`, restricted sudo | `core-modules/src/hardening` |
| a runtime installed through mise | `runtime/src/python`, `runtime/src/node`, with `runtime/src/mise` |
| a local database: `127.0.0.1` binding, accounts, chosen port, a `Preflighter` | `db/src/postgres`, `db/src/redis`; the dump import in `db/src/dumps` |
| a tool that talks to an API or keeps a token | `tool/src/neon`, `tool/src/github`; the projects' `.env.local` files in `tool/src/onepassword/env.rs` |
| an exposure: tunnel, routes, DNS | `exposure/src/cloudflare`, `exposure/src/routes` |
| an AI agent and its skills | `ai/src/claude`, `ai/src/codex`, `ai/src/agents` (the skills, sub-agent and preferences embedded from `ai/assets/agents/`) |

A module reads its values from the manifest and writes under `/etc/pupitre/` and `/var/lib/pupitre/`, plus the configuration of what it installs, nothing else.

## Example: `db.redis`, as it is written

Excerpts from `crates/db/src/redis/` — open the files for the rest. The module installs Ubuntu's `redis-server`, writes a configuration included from `/etc/redis/redis.conf`, stores the password in `/etc/pupitre/env`, enables the unit.

`manifest.rs`:

```rust
pub const ID: &str = "db.redis";

pub(super) fn manifest() -> Manifest {
    Manifest {
        id: ID.into(),
        category: "database".into(),
        name: "Redis".into(),
        summary: t!("module.db.redis.summary"),
        requires: vec!["core.system".into()],
        conflicts: vec![],
        resources: Resources { ram_mb: 128, disk_mb: 256 },
        arch: vec!["amd64".into(), "arm64".into()],
        fields: vec![
            Field {
                key: "password".into(),
                kind: FIELD_SECRET.into(),
                label: t!("module.db.redis.password.label"),
                required: true,
                generate: true,
                ..Field::default()
            },
            Field {
                key: "port".into(),
                kind: FIELD_NUMBER.into(),
                label: t!("module.db.redis.port.label"),
                help: t!("module.db.redis.port.help"),
                format: FORMAT_PORT.into(),
                required: true,
                default: Some(Value::from(DEFAULT_PORT)),
                min: 1024,
                max: 65535,
                ..Field::default()
            },
            // persistence, maxmemory_mb, maxmemory_policy…
        ],
        runs: true,
        mandatory: false,
        since: "0.3.0".into(),
        ..Manifest::default()
    }
}
```

`module.rs`:

```rust
pub struct Module;

impl modules::Module for Module {
    fn manifest(&self) -> Manifest {
        manifest()
    }

    fn preflighter(&self) -> Option<&dyn Preflighter> {
        Some(self)
    }

    fn check(&self, ctx: &Context) -> Result<Status> {
        if !apt::installed(ctx, PKG) {
            return Ok(Status::default());
        }

        let version = apt::version(ctx, PKG)?;

        Ok(Status { installed: true, version, configured: file::exists(ctx, DROP_IN), ..Status::default() })
    }

    fn configure(&self, ctx: &Context) -> Result<()> {
        let running = running_config(ctx);

        let changed = write_config(ctx)?;
        let included = include_config(ctx)?;

        store_password(ctx)?;

        let applied = apply_live(ctx, &running, changed && !included)?;

        restart(ctx, (changed || included) && !applied)?;

        verify(ctx)
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        ctx.step("upgrade-package", || {
            if !apt::upgrade(ctx, PKG)? {
                return Ok(Outcome::Skipped);
            }

            Ok(Outcome::Done)
        })?;

        self.configure(ctx)
    }

    fn status(&self, ctx: &Context) -> Result<Status> {
        let status = self.check(ctx)?;

        Ok(Status {
            state: systemd::state(ctx, UNIT),
            port: port(ctx),
            unit: UNIT.to_string(),
            credentials: [(t!("module.db.redis.password.label"), PASSWORD_KEY.to_string())].into(),
            ..status
        })
    }

    // install, uninstall…
}

impl Preflighter for Module {
    fn preflight(&self, ctx: &Context) -> Vec<FieldProblem> {
        problems([port_taken(ctx, "port")])
    }
}

fn write_config(ctx: &Context) -> Result<bool> {
    let content = render_config(port(ctx), &ctx.secret("password"), ctx.bool("persistence"), ctx.int("maxmemory_mb"), &policy(ctx));
    let mut changed = false;

    ctx.step("write-config", || {
        if file::same(ctx, DROP_IN, content.as_bytes()) {
            return Ok(Outcome::Skipped);
        }

        file::write_atomic(ctx, DROP_IN, content.as_bytes(), 0o640)?;

        changed = true;
        file::chown(ctx, DROP_IN, "root", "redis")?;

        Ok(Outcome::Done)
    })?;

    Ok(changed)
}

fn store_password(ctx: &Context) -> Result<()> {
    ctx.step("store-password", || {
        if !env::set(ctx, PASSWORD_KEY, &ctx.secret("password"))? {
            return Ok(Outcome::Skipped);
        }

        Ok(Outcome::Done)
    })
}

/// REDISCLI_AUTH keeps the password out of an argv ps shows.
fn verify(ctx: &Context) -> Result<()> {
    ctx.step("verify-auth", || {
        let input = Input { env: vec![format!("REDISCLI_AUTH={}", ctx.secret("password"))], ..Input::default() };

        let answer = user::run_with(ctx, "root", input, &["redis-cli", "-p", &port(ctx).to_string(), "--no-auth-warning", "ping"]);
        if answer.map_or(true, |out| out.trim() != "PONG") {
            return Err(t!("module.db.redis.auth.refused", UNIT).into());
        }

        Ok(Outcome::Skipped)
    })
}
```

What the example shows: `verify-auth` hands the password to `redis-cli` through its environment, never its argv; `store-password` relies on what `env::set` returns to be `skip` on replay; `write-config` compares before writing, and tells `configure` whether a restart is owed; `uninstall` does not touch `/var/lib/redis`, which belongs to the customer; `status` cites the environment key, never the value; a chosen value that could reach a configuration line unchecked (`policy`) falls back to the default.

`tests.rs`:

```rust
const PASSWORD: &str = "s3cret-de-test";

fn context(fake: &FakeSys, chosen: Value) -> Context {
    fake.lock().replies.insert("redis-cli".into(), "PONG\n".into());

    new_context(
        fake,
        Options {
            manifest: manifest(),
            values: modtest::values(chosen),
            secrets: secrets(&[("password", PASSWORD)]),
            ..Options::default()
        },
    )
}

#[test]
fn replay_on_an_installed_machine_changes_nothing() {
    let fake = FakeSys::new();
    run(&context(&fake, values()));
    let before = restarts(&fake);

    let ctx = context(&fake, values());
    run(&ctx);

    for (step, status) in statuses(&ctx) {
        assert_eq!(status, StepStatus::Skip, "replay: {step}");
    }

    assert_eq!(restarts(&fake), before, "redis restarted on an installed machine");
}

#[test]
fn secret_never_leaves() {
    let fake = FakeSys::new();
    let ctx = context(&fake, values());

    run(&ctx);

    for line in ctx.output() {
        assert!(!line.contains(PASSWORD), "secret in output: {line}");
    }

    assert_eq!(fake.lock().env_value(PASSWORD_KEY), PASSWORD, "the password must be stored in /etc/pupitre/env");
}

#[test]
fn failed_step_reports_its_replay_command() {
    let fake = FakeSys::new();
    fake.lock().fail_package(PKG, "E: Unable to locate package redis-server");
    let ctx = context(&fake, values());

    Module.install(&ctx).expect_err("expected install to fail");

    let last = ctx.events().pop().unwrap();
    assert_eq!((last.status, last.replay.as_str()), (StepStatus::Fail, "sudo pupitred install --only=db.redis"));
}
```

`modtest::new_context(&fake, Options { … })` takes the manifest (`manifest`, or `module` for a bare identifier), the values (`values`, written as JSON through `modtest::values`), the secrets (`secrets`), what `ctx.held(key)` answers (`held`), an optional `emit` and a `now` clock; without `now`, the clock advances 10 ms per read. `FakeSys` is a machine in memory: `fake.lock()` gives its `FakeState`, which a test seeds and reads back — the files (`files`, `modes`, `owners`), the packages (`packages`, `upgrades`, `fail_package`), the units (`units`, `restarts`), the replies per program (`replies`, `answer`, `fail_program`, `fail_line`, `fail_once`), the commands asked (`calls`, `commands()`), what a command was fed (`fed_to`), and `/etc/pupitre/env` through `env_value`. It never touches the machine running `cargo test`. `ctx.events()` returns the step events, `ctx.output()` the journal lines, secrets already masked. Three tests minimum per module: a replay on an installed machine that only skips, no secret in the output, a failing step with its replay command. A manifest's result is held to the schema with `contract::validate_value("ServiceStatusResult", &status.service(&manifest()))`.

## Recorded transcripts

`crates/<category>/src/tests.rs` builds the category's registry and runs `modtest::run_transcripts("internal/modules/<category>/testdata", …)`: each `.jsonl` under `testdata/internal/modules/<category>/testdata/` is a conversation — `> ` a request, `$ ` a secrets line, `< ` the expected output, `@key value` a directive, `#` a comment — replayed against the real handlers, every `ok` response and every event validated against its definition. They were recorded by the agent 2.7.0 and hold every later agent to the same bytes.

A new module adds its line to that registry. An existing transcript changes only with the behaviour it records, on purpose. Nothing in this workspace records one: a new transcript — a module's refusal or partial failure worth holding — is a file in the same format, next to the others.

## On a real system

Unit tests do not prove an `apt` line. A module is tried on the throwaway server of `test/vps` (`README.md` there), never on one of the owner's machines:

```bash
bun --cwd=apps/agent-rs run build:dev        # dist/dev/, the development licence: no token, no platform
cd apps/agent-rs/test/vps && docker compose up -d --build
```

The module is installed the way a customer installs it: from the app — a development run pushes the agent it finds under `PUPITRE_AGENT_DIST`, here `apps/agent-rs/dist/dev`, onto the server added at `127.0.0.1:2222` — with the values and secrets its form gives. Then, on the machine: `sudo pupitred install --only=<category>.<name>`, the replay, which only skips; `sudo pupitred report`; and what the module promises checked by hand (the port bound to `127.0.0.1`, the password required, nothing of the secret in `/var/log/pupitre.log` or the report). There is no automated integration suite against a server: the one the Go agent had left with it. Say in the hand-back what was run there and what it answered.

## Before handing back

1. The manifest matches `docs/contracts/service-catalog.md` line by line: id, category, fields, `requires`, `conflicts`, `provides`; its sentences are in `crates/i18n`, French and English.
2. Each step has a name, checks before acting, and `install` replayed only emits `skip`s.
3. No `sh -c`, no script written to disk, no secret in an argv, in `ctx.output()`, the report or an error.
4. `uninstall` only removes what the module installed.
5. Three unit tests on `modtest` at least; the module is in its crate's `register` and in the test registry of `crates/<category>/src/tests.rs`.
6. `bun --cwd=apps/agent-rs run lint` (`cargo fmt --check`, clippy with and without `pupitred/dev`) and `bun --cwd=apps/agent-rs run test` green; while iterating, the category's crate alone, `cargo test --locked -p pupitre-db` (`pupitre-core-modules` for `core.*`).
7. The module was installed, then replayed, on the test container, and the hand-back says so — or says that it was not, and why.
8. The module follows the shape of its neighbours: same helpers, same step names for the same gestures.
