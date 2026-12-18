# apps/agent-rs

`pupitred`, the agent installed on the customer's VPS. Protocol → [`docs/contracts/agent-protocol.md`](../../docs/contracts/agent-protocol.md) · catalogue → [`docs/contracts/service-catalog.md`](../../docs/contracts/service-catalog.md) · migrations → [`docs/contracts/config-migrations.md`](../../docs/contracts/config-migrations.md) · security → [`docs/security.md`](../../docs/security.md) · writing a module → `agent-modules` skill.

It replaced the Go agent of 2.x in 3.0.0, byte for byte ([decision 0024](../../docs/decisions/0024-agent-in-rust.md)); the Go agent is in the history under the tag `v2.7.0`.

The release build is stripped and not obfuscated: the source code is public. No framework, no ORM, no shell-out where a system call is enough.

Banned: any script dropped on the customer's disk, a command line built as a string from a protocol input (always an argv, through `crates/sys`), logging a secret.

## Principles

- Nothing readable on the server: the binary, `/etc/pupitre/` in 0600 root, generated systemd units, configuration files.
- Idempotence: every step checks before acting. `install` replayed on an installed machine changes nothing and finishes in under 30 seconds.
- The configuration is validated before the first step: the engine applies the manifest's constraints and refuses with `invalid_config` without touching anything. A module does not check its own fields; what only the machine knows (a listening port, an occupied folder) goes through the module's `Preflighter`, which `install.check` calls.
- Same field rules on both sides: `crates/contract/src/fields.rs` and `packages/shared/src/catalog/validate.ts` are checked against `contract/fields.fixtures.json`, exported by `contracts:export`.
- A failure does not stop the others: it is noted with its replay command, and the report says everything at once.
- A binary never reads a configuration it has not migrated. Changing the shape of a file in `/etc/pupitre` costs one entry in `crates/migrate/src/migrations.rs`: idempotent, no effect on an absent file, reading raw JSON and never today's type, with an identifier fixed forever. A file a module owns is carried in that module's `upgrade`, not here.
- Root closes last, and only if a key opens `dev`. Never the reverse.
- No inbound connection: the only command channel is `pupitred serve` on the customer's SSH session. Towards the platform: outbound HTTPS with the server token, nothing else.
- Two sessions, and sudo decides (decision 0015). `pupitred serve` is the line sudo runs for `dev` without a password: the limited session, which refuses with `privilege_required` everything the contract's `LimitedCommands` does not name. `pupitred serve --privileged` answers everything and sudo only runs it on the password. The sudoers rule only names exact lines (`crates/sudo`), so what a subcommand reads comes from standard input, never from its arguments.
- Root does not follow a link from `dev`: under `/home/dev`, read and write through the primitives of `crates/sys/src/trusted.rs`, never through a hand-resolved path.
- The licence governs: the platform decides, the agent only reads the state it returns (`license` of `/agent/state`, cached in `/var/lib/pupitre/license.json`). Without a valid token or grace period, modules and control commands refuse with `license_required`. The `pupitred/dev` feature embeds a development licence.
- The contract comes from `packages/shared`: `crates/contract` includes `contract/schema.json` and its fixtures, written by `bun run contracts:export`. A protocol type is not redeclared by hand and a file of `contract/` is never edited by hand.
- What a server already holds does not move: an answer, a step name, a file written on the server, an error code. An agent 2.x and this one produce the same bytes, and an update between any two versions reinstalls nothing. The recorded transcripts under `testdata/` hold the agent to it; a difference is a bug unless a decision names it (today the two of 0024, about detached processes).

## Tests

- A transcript replayed by `modtest::run_transcripts` is a contract with every server already installed: it changes only with the behaviour it records, on purpose.
- On a real system, use the container of `test/vps` ([README](./test/vps/README.md)), never one of the owner's machines. Push `dist/dev` there, install, harden, and read the report and `dev status --json` before announcing that a change works. There is no automated integration suite against a server.
