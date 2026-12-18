---
name: config-migrations
description: "Carry a configuration from one version to the next without reinstalling — the agent's numbered registry in `apps/agent-rs/crates/migrate/src/migrations.rs` and the app files' registries in `apps/desktop-rs/crates/data/src/migrations.rs`, `touches`, raw JSON rather than today's type, idempotence, backup and restoration, `agent.migrate`, `pupitred migrate`, `migration_required` refusal. Use whenever a field is renamed, a module is split, a default value is changed, or the shape of a file that the agent or the app rereads is touched."
---

# Configuration migrations

An update reinstalls nothing: the files the agent and the app read stay where they are, and a binary never reads a configuration it has not migrated. Contract: [`docs/contracts/config-migrations.md`](../../../docs/contracts/config-migrations.md), which also holds the table of every registry entry: a new entry adds its row.

## When it applies

Whenever the shape of what is already written on a machine or laptop changes:

- a manifest field renamed, removed, or whose type changes (the values are in `install.json`);
- a module identifier that moves, a module split or merged;
- a key of `/etc/pupitre/env` renamed;
- a field added, removed or moved in `projects.local.json`;
- a field of `servers.json`, `account.json`, `transfers.json`, `forwards.json`, `preferences.json`, `connections/<provider>.json`, `access/<server>.json` or `memory.json` on the app side.

Not here:

| Case | Where it is settled |
| --- | --- |
| A default that changes value (applied on read, not migrated) | the code |
| A file a module writes (Caddy, systemd unit, a service's conf) | that module's `upgrade`, which rewrites it from its values |
| The platform database schema | SQL migrations of `packages/db/migrations`, `bun run db:migrate` |
| A field added to a protocol result | nothing: the contract allows it, the app reads it as optional |
| A field removed or renamed in the protocol | the compatibility sheet (`packages/shared/src/compat`) and the `protocol` integer |

Renaming a field in both the manifest and the protocol is two gestures in two registries.

## Governed files

| File | Role |
| --- | --- |
| `apps/agent-rs/crates/migrate/src/migrations.rs` | the agent's migrations, in order, and their functions |
| `apps/agent-rs/crates/migrate/src/{lib,ledger,backup,context,paths}.rs` | the engine (revision, lock, batch, restoration), what a migration is handed, the `Target`s |
| `apps/agent-rs/crates/migrate/tests/migrate/` | `engine.rs`, `registry.rs` (a file of its own for a migration with many cases, like `license_cache.rs`), helpers in `support.rs` |
| `apps/agent-rs/crates/i18n/src/catalog/migrate.rs` | the migration's sentences, FR and EN |
| `apps/desktop-rs/crates/data/src/files.rs` | the app-side engine: `VersionedFile`, `StoreMigration`, `migrate` |
| `apps/desktop-rs/crates/data/src/migrations.rs` | one registry and one baseline per file; a new file adds its own |
| `apps/desktop-rs/crates/data/tests/migrations.rs` | one test per app migration |
| `packages/shared/src/agent-protocol/migrate.ts` | `ConfigRevision`, `AgentMigrateResult` |

## Rules

1. Idempotent: replayed on an already migrated machine, it changes nothing (this is what makes a resume after an interruption safe).
2. No effect on an absent file: `ctx.json(&target)?` returns `None`, return `Ok(())`.
3. Raw JSON (`Map<String, Value>` on the agent side, `JsonObject` on the app side), never today's type: deserializing into the current struct drops any field it no longer names, which is what the migration exists to carry. A test checks it.
4. The identifier is fixed forever: none removed, reordered or renumbered; the next number in `all()`, no gap. `since` is documentation only.
5. It only touches what it declares: `touches` is what is backed up before the batch, hence what can be restored.

## Agent migration

```rust
// migrations.rs
migration(10, "processes-port-span", "2.2.0", &[Target::PROJECTS], processes_port_span),
```

`browser_without_gallery` and `processes_port_span` in the same file are the models: read the document, change it in place, write it back only if something changed.

Targets: `Target::{INSTALL, ENV, PROJECTS, PROJECTS_CONF, SIGNERS, LICENSE, ENTITLEMENT}`; `PROJECTS_CONF` and `ENTITLEMENT` are old shapes that only migrations 1 and 8 read. `Target::named("…")` resolves under `/etc/pupitre`, only for a marker that truly belongs to the registry and not to a module. `Context` helpers: `json`/`set_json`, `lines`/`set_lines`, `read`/`write`, `exists`, `remove`, `log`.

The test goes in `crates/migrate/tests/migrate/registry.rs` on the fake system of `support.rs`, with three assertions at least: the value is carried over, a field today's code no longer names is still there, a second pass changes nothing (the one that breaks first when a migration is written with a single machine in mind). `license_cache.rs` is a complete example.

Every visible sentence goes through `crates/i18n/src/catalog/migrate.rs`; a refusal must name the file and what was not in it.

## App migration

`apply` is a plain `fn(JsonObject) -> JsonObject`, with no access to anything else:

```rust
// apps/desktop-rs/crates/data/src/migrations.rs
pub static SERVERS_MIGRATIONS: &[StoreMigration] = &[StoreMigration {
    id: 4,
    slug: "ssh-name-from-name",
    apply: ssh_name_from_name,
}];
```

- `migrate()` stamps the document at the expected revision; `VersionedFile` keeps the previous file under `<file>.r<revision>`; a file written by a newer app version is never rewritten.
- A new file gets its registry and baseline in `migrations.rs` (`MEMORY_MIGRATIONS` and `MEMORY_BASELINE` are the latest) and opens only through `VersionedFile::new(path, REGISTRY, BASELINE)`.
- The test: `migrate(held(), REGISTRY)`, then `applied`, the carried value, an unknown field still there, and a second `migrate` that applies nothing.
- The import from Pupitre 2 (`crates/data/src/import.rs`) is not a migration: it copies a 2.x folder, whose files then go through these registries. A number below the baseline is never reused, and a file's entries keep the numbers the 2.x app wrote.

## What the engine does

- The agent migrates by itself at the start of `serve` and `daemon`, before serving the first command.
- The batch is a transaction: backup of targets and registry before, full restoration if a migration refuses; the registry is written after each migration.
- A machine never configured is stamped at the current revision without anything running.
- A lagging server refuses everything that reads or writes a configuration with `migration_required`, and leaves the machine's view and the exits open (`MIGRATION_COMMANDS`).
- App side, `run_agent_upgrade` (`apps/desktop-rs/crates/platform/src/agent_update.rs`) goes `agent.upgrade` → channel closing (the answering `serve` still holds the old binary, replaced by a `rename`) → `agent.migrate` → `upgrade` on the modules: do not reorder or drop the closing.

## Verifying

```bash
bun run contracts:export
cd apps/agent-rs && cargo test --locked -p pupitre-migrate
cd apps/desktop-rs && cargo test --locked -p pupitre-data
```

Then `bun --cwd=apps/agent-rs run test` and `bun --cwd=apps/desktop-rs run test`. On the fake VPS (`apps/agent-rs/test/vps`), `sudo pupitred migrate --status` must say the revision, what is applied, what is due and the backups kept, and exit 0 when up to date.

## Out of scope

- Code that reads "both shapes": a deferred migration that never gets done.
- Migrating from the app by writing files on the VPS: the agent carries its migrations, the app triggers them.
- Restoring a backup automatically, except when `agent.upgrade` puts the old binary back because the new one does not answer `hello`: the batch the new one had just backed up is then put back, revision included. Any other restoration (`pupitred migrate --restore`) is the owner's gesture, and what was configured since goes with it.
