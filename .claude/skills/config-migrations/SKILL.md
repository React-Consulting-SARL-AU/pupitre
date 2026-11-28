---
name: config-migrations
description: "Carry a configuration from one version to the next without reinstalling — the agent's numbered registry in `apps/agent-rs/crates/migrate/src/migrations.rs` and the app files' registries in `apps/desktop-rs/crates/data/src/migrations.rs`, `touches`, raw JSON rather than today's type, idempotence, backup and restoration, `agent.migrate`, `pupitred migrate`, `migration_required` refusal. Use whenever a field is renamed, a module is split, a default value is changed, or the shape of a file that the agent or the app rereads is touched."
---

# Configuration migrations

An update reinstalls nothing. The agent's binary is replaced, the app updates itself, and the files they read stay where they are. **A binary never reads a configuration it has not migrated** — that is the rule, and this skill says what it costs to keep it.

Reference contract: [`docs/contracts/config-migrations.md`](../../../docs/contracts/config-migrations.md). Read it before writing.

## When this skill applies

Whenever a change touches the **shape** of what is already written on a machine or a laptop:

- a manifest field renamed, removed, or whose type changes — the values are in `install.json`;
- a module identifier that moves, a module split in two, two modules merged;
- a default value that changes meaning (not that changes value: a default is applied on read, it is not migrated);
- a key of `/etc/pupitre/env` renamed;
- a field added, removed or moved in `projects.local.json`;
- a field of `servers.json`, `account.json`, `transfers.json`, `forwards.json`, `preferences.json`, `connections/<provider>.json`, `access/<server>.json` or `memory.json` on the app side.

This skill does **not** apply to:

| Case | Where it is settled |
| --- | --- |
| A file a module writes (Caddy, systemd unit, a service's conf) | that module's `upgrade`, which rewrites it from its values |
| The platform database schema | SQL migrations of `packages/db/migrations`, `bun run db:migrate` |
| A field **added** to a protocol result | nothing: the contract allows it, the app reads it as optional |
| A field removed or renamed **in the protocol** | the compatibility sheet (`packages/shared/src/compat`) and the `protocol` integer |

A change can call for both: renaming a field in the manifest **and** in the protocol. These are two distinct gestures, in two distinct registries.

## Governed files

| File | Role |
| --- | --- |
| `apps/agent-rs/crates/migrate/src/migrations.rs` | the agent's list of migrations, in order, and their functions |
| `apps/agent-rs/crates/migrate/src/lib.rs`, `ledger.rs`, `backup.rs` | the engine: revision, lock, batch, restoration |
| `apps/agent-rs/crates/migrate/src/context.rs` | what a migration is handed: raw JSON, lines, bytes |
| `apps/agent-rs/crates/migrate/src/paths.rs` | the `Target`s and their resolution |
| `apps/agent-rs/crates/migrate/tests/migrate/` | the engine's tests (`engine.rs`), the registry's (`registry.rs`, and a file of its own for a migration with many cases), the helpers in `support.rs` |
| `apps/agent-rs/crates/i18n/src/catalog/migrate.rs` | all the migration's sentences, FR and EN |
| `apps/desktop-rs/crates/data/src/files.rs` | the engine on the app side: `VersionedFile`, `StoreMigration`, `migrate` |
| `apps/desktop-rs/crates/data/src/migrations.rs` | the lists, one registry and one baseline per file; a new file adds its own here |
| `apps/desktop-rs/crates/data/tests/migrations.rs` | one test per app migration |
| `packages/shared/src/agent-protocol/migrate.ts` | `ConfigRevision`, `AgentMigrateResult` |
| `docs/contracts/config-migrations.md` | the contract, and the table of every registry entry: a new entry adds its row |

## The five rules

They are not negotiable.

1. **Idempotent.** Replayed on an already migrated machine, it changes nothing. This is what makes a resume after an interruption safe.
2. **No effect on an absent file.** `ctx.json(&target)?` returns `None`: return `Ok(())` and stop.
3. **Raw JSON, never today's type.** A `Map<String, Value>` on the agent side, a `JsonObject` on the app side. Deserializing into the current struct would drop on the way any field it no longer names — precisely what the migration exists to carry. A test checks it.
4. **The identifier is fixed forever.** It is what the machine remembers. None is removed, none is reordered, none is renumbered: they are added.
5. **It only touches what it declares.** `touches` is what is backed up before the batch, hence what can be restored. A file written without being declared does not come back.

## Writing an agent migration

### 1. The number

The next one in `all()`. Never a gap, never a reused number. `since` carries the agent version that publishes it — documentation only, nothing depends on it.

### 2. The file

```rust
// apps/agent-rs/crates/migrate/src/migrations.rs
pub fn all() -> Vec<Migration> {
    vec![
        // …
        migration(10, "processes-port-span", "2.2.0", &[Target::PROJECTS], processes_port_span),
        migration(11, "rename-timezone", "3.1.0", &[Target::INSTALL], rename_timezone),
    ]
}

/// core.system calls the field what the form calls it.
fn rename_timezone(ctx: &Context) -> Result<(), Refusal> {
    let Some(mut document) = ctx.json(&Target::INSTALL)? else {
        return Ok(());
    };

    let held = match document.get_mut("config").and_then(|config| config.get_mut("core.system")) {
        Some(Value::Object(values)) => match values.remove("tz") {
            Some(held) => {
                values.insert("timezone".to_string(), held);
                true
            }
            None => false,
        },
        _ => false,
    };

    if !held {
        return Ok(());
    }

    ctx.set_json(&Target::INSTALL, &document)
}
```

`browser_without_gallery` and `processes_port_span`, in the same file, are the nearest models: read the document, change it in place, write it back only if something changed.

The targets: `Target::INSTALL` (`install.json`), `Target::ENV` (`env`), `Target::PROJECTS` (`projects.local.json`), `Target::PROJECTS_CONF` (`projects.local.conf`, the shape from before revision 1, which only migration 1 reads), `Target::SIGNERS` (`signers.json`), `Target::LICENSE` (`/var/lib/pupitre/license.json`, the licence cache) and `Target::ENTITLEMENT` (`entitlement.json` next to it, its shape from before 2.0.0, which only migration 8 reads). `Target::named("…")` resolves under `/etc/pupitre` by its name — useful for a marker, to be used only if the file truly belongs to the registry and not to a module.

The `Context` helpers: `json`/`set_json` for a document, `lines`/`set_lines` for a file in lines, `read`/`write` for bytes, `exists`, `remove`, `log`.

### 3. The test

In `crates/migrate/tests/migrate/registry.rs`, on the fake system of `support.rs`. Three assertions at least:

```rust
#[test]
fn rename_timezone_carries_the_value_over() {
    let fake = new_sys();
    put(&fake, LEDGER, r#"{"revision":10,"applied":[]}"#);
    put(&fake, INSTALL, r#"{"config":{"core.system":{"tz":"UTC"}},"legacy":1}"#);

    let outcome = runner(&fake, migrate::all()).run().unwrap();
    assert!(outcome.failure.is_none() && outcome.applied[0].id == 11, "{outcome:?}");

    // the value is carried over…
    // …the field that today's code no longer names is still there…
    // …and a second pass changes nothing.
}
```

`license_cache.rs` in the same folder is a complete example, second pass included. The third point is not decorative: it is idempotence, and it is what breaks first when a migration is written with a single machine in mind.

### 4. The sentences

Every visible sentence goes through `crates/i18n/src/catalog/migrate.rs`, FR and EN, neither empty. A migration normally has nothing to say: its refusal, if there is one, must name the file and what was not in it.

## Writing an app migration

```rust
// apps/desktop-rs/crates/data/src/migrations.rs
pub static SERVERS_MIGRATIONS: &[StoreMigration] = &[
    StoreMigration {
        id: 4,
        slug: "ssh-name-from-name",
        apply: ssh_name_from_name,
    },
    StoreMigration {
        id: 5,
        slug: "port-per-server",
        apply: kept_their_own_port,
    },
];

fn kept_their_own_port(mut document: JsonObject) -> JsonObject {
    if let Some(Value::Array(servers)) = document.get_mut("servers") {
        for server in servers {
            if let Value::Object(fields) = server
                && !fields.contains_key("port")
            {
                fields.insert("port".to_owned(), Value::from(22));
            }
        }
    }

    document
}
```

Same rules. `apply` is a plain `fn(JsonObject) -> JsonObject`, with no access to anything else. `migrate()` stamps the document at the expected revision, `VersionedFile` keeps the previous file under `<file>.r<revision>`, and a file written by a newer version of the app is **never** rewritten — replaying would not repair it and would deprive the reader of the version that does read it.

A new file gets its registry and its baseline in `migrations.rs` (`MEMORY_MIGRATIONS` and `MEMORY_BASELINE` are the latest), and opens through `VersionedFile::new(path, REGISTRY, BASELINE)`; it is never read or written another way.

The test goes in `crates/data/tests/migrations.rs`: `migrate(held(), SERVERS_MIGRATIONS)`, then `applied`, the carried value, an unknown field still there, and a second `migrate` that applies nothing.

**The import from Pupitre 2 is not a migration.** `crates/data/src/import.rs` copies a 2.x folder as it stands, and the copied files then go through these registries. A number below the baseline is therefore never reused, and a file's entries keep the numbers the 2.x app wrote.

## What the engine does around it

To know, so as not to redo it by hand:

- **The agent migrates by itself** at the start of `serve` and `daemon`, before serving the first command. The fast path takes no lock.
- **The batch is a transaction**: backup of the targets and the registry before, full restoration if a migration refuses.
- **The registry is written after each migration**, not after the batch: a power cut leaves a machine consistent with itself.
- **A machine never configured is stamped at the current revision** without anything running.
- **A lagging server refuses** everything that reads or writes a configuration, with `migration_required`, and leaves the machine's view and the exits open (`MIGRATION_COMMANDS`).

## The order of an update, app side

`run_agent_upgrade` (`apps/desktop-rs/crates/platform/src/agent_update.rs`) does, in this order: `agent.upgrade` → **channel closing** (the `serve` that answers still holds the old binary, replaced by a `rename`) → `agent.migrate` → `upgrade` on the modules. Do not reorder, do not remove the closing.

## Verifying

```bash
bun run contracts:export
```

```bash
cd apps/agent-rs && cargo test --locked -p pupitre-migrate && bun run lint
```

```bash
cd apps/desktop-rs && cargo test --locked -p pupitre-data && bun run lint
```

Before handing back, the whole suites: `bun --cwd=apps/agent-rs run test` and `bun --cwd=apps/desktop-rs run test`.

On the fake VPS (`apps/agent-rs/test/vps`), the verification that counts:

```bash
sudo pupitred migrate --status
```

It must say the revision, what has been applied, what is still due and the backups kept, and exit 0 when the machine is up to date.

## What is not done

- Writing code that reads "both shapes". It is a deferred migration, and it never gets done.
- Renumbering, reordering or removing an existing entry.
- Deserializing `install.json` into the engine's own request type inside a migration.
- Migrating from the app by writing files on the VPS: the agent carries its migrations, the app triggers them.
- Restoring a backup automatically, outside the contract's one exception: when `agent.upgrade` puts the old binary back because the new one does not answer `hello`, the batch that the new one had just backed up before migrating is put back, revision included — it is a few seconds old, nothing has been configured since. Any other restoration (`pupitred migrate --restore`) is the owner's gesture, and what has been configured since goes with it.
