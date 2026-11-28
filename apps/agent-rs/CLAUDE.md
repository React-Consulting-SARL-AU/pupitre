# apps/agent-rs — Guidelines

`pupitred`, the agent installed on the customer's VPS. Monorepo → [`../../CLAUDE.md`](../../CLAUDE.md) · protocol → [`docs/contracts/agent-protocol.md`](../../docs/contracts/agent-protocol.md) · catalogue → [`docs/contracts/service-catalog.md`](../../docs/contracts/service-catalog.md) · migrations → [`docs/contracts/config-migrations.md`](../../docs/contracts/config-migrations.md) · security → [`docs/security.md`](../../docs/security.md) · writing a module → `agent-modules` skill.

It replaced the Go agent of 2.x in 3.0.0, byte for byte ([decision 0024](../../docs/decisions/0024-agent-in-rust.md)); that agent is in the history, under the tag `v2.7.0`.

## Stack

Rust 2024 on the toolchain of `rust-toolchain.toml`, one crate per subject under `crates/` (`crates/pupitred` is the binary). Static musl binaries for `x86_64-unknown-linux-musl` and `aarch64-unknown-linux-musl`, linked by the toolchain's `rust-lld` (`.cargo/config.toml`), so the same command builds both on a Mac and on either Linux runner. The release build is stripped and not obfuscated: the source code is public. No framework, no ORM, no shell-out where a system call is enough.

**Banned**: any script dropped on the customer's disk, a command line built as a string from a protocol input (always an argv, through `crates/sys`), logging a secret.

## Principles

- **Nothing readable on the server.** The binary, `/etc/pupitre/` in 0600 root, generated systemd units, configuration files.
- **Idempotence.** Every step checks before acting. `install` replayed on an installed machine changes nothing and finishes in under 30 seconds.
- **The configuration is validated before the first step.** The engine applies the manifest's constraints — `format`, `pattern`, bounds, options, required — and refuses with `invalid_config` without touching anything. A module no longer checks its own fields. What only the machine knows — a listening port, an occupied folder — is added through a module's `Preflighter`, which `install.check` calls.
- **The same rules on both sides.** `crates/contract/src/fields.rs` and `packages/shared/src/catalog/validate.ts` are checked against `contract/fields.fixtures.json`, exported by `contracts:export`. A rule changed on one side only breaks this test.
- **A failure does not stop the others.** It is noted with its replay command; the report says everything at once.
- **A binary never reads a configuration it has not migrated.** Changing the shape of a file in `/etc/pupitre` — a renamed `install.json` field, a split module identifier, a column of the projects registry — costs one entry in `crates/migrate/src/migrations.rs`: idempotent, with no effect on an absent file, reading raw JSON and never today's type, with an identifier fixed forever. The engine backs up before the batch and restores everything if a migration refuses. A file a module owns is carried in that module's `upgrade`, not here.
- **Root closes last**, and only if a key opens `dev`. Never the reverse.
- **No inbound connection.** The only command channel is `pupitred serve` on the customer's SSH session. Towards the platform: outbound HTTPS, server token, nothing else.
- **Two sessions, and sudo decides** (decision 0015). `pupitred serve` is the line that sudo runs for `dev` without a password: the limited session, which refuses with `privilege_required` everything that the contract's `LimitedCommands` does not name. `pupitred serve --privileged` answers everything, and sudo only runs it on the password. The sudoers rule only names exact lines (`crates/sudo`): a subcommand that runs without a password loosens nothing according to its arguments, and what it reads comes from standard input.
- **Root does not follow a link from `dev`.** Under `/home/dev`, read and write through the primitives of `crates/sys/src/trusted.rs`, never through a hand-resolved path.
- **The licence governs.** Pupitre is free up to three servers per organization, a licence is required beyond that; the platform decides, the agent only reads the state it returns (`license` of `/agent/state`, cached in `/var/lib/pupitre/license.json`). Without a valid token or grace period, modules and control commands refuse with `license_required`. The `pupitred/dev` feature embeds a development licence.
- **The contract comes from `packages/shared`**: `crates/contract` includes `contract/schema.json` and its fixtures, written by `bun run contracts:export`. A protocol type is not redeclared by hand, and a file of `contract/` is never edited by hand.
- **What a server already holds does not move.** An answer, a step name, a file written on the server, an error code: an agent 2.x and this one produce the same bytes, and an update between any two versions reinstalls nothing. The recorded transcripts under `testdata/` hold the agent to it; a difference is a bug unless a decision names it — today the two of 0024, about detached processes.

## Architecture

```
contract/                schema.json and *.fixtures.json, written by contracts:export
testdata/internal/…      the recorded transcripts and fixtures (protocol, modules, probe, registry, state), in the layout the Go tree had
test/vps/                the fake VPS: Ubuntu container under systemd, on the Mac
crates/pupitred/         the binary: version · serve [--privileged] · daemon · enroll · install · migrate · report · resume · probe · dev · mcp · gate · env · backup open · binary install · keys reset · uninstall; one cli_*.rs per subcommand
crates/protocol/         envelope, dispatch, sessions, events, secret stream
crates/contract/         the types of schema.json, error codes, field rules, compatibility sheet
crates/modules/          Module trait, engine, validation, preflight, journal, lock, registry
crates/core-modules/     core.*: system, hardening, backup
crates/runtime/ db/ ai/ editor/ exposure/ tool/   one crate per catalogue category, one folder per module
crates/modtest/          a module's test context on the fake system, the Passing and Failing modules, the transcript runner
crates/sys/              apt, systemd, files, network, users, environment, locks; sys::real and the fake
crates/migrate/          the configuration migrations registry: revision, backups, replay, restoration; migrations.rs is the list
crates/daemon/           pupitred daemon: reading /agent/state, keys, heartbeat, enrolment
crates/platform/         the platform's HTTPS client, server token
crates/license/          licence, cache, restricted mode; the dev feature's licence
crates/keys/             marked authorized_keys block; signers (/etc/pupitre/signers.json) and SSHSIG approvals of decision 0014; keys reset
crates/sudo/             dev's sudoers rule (decision 0015), written through visudo
crates/state/            snapshot, services, projects and their processes, files, git, detection, sessions, doctor
crates/registry/         projects and their processes, projects.local.json, the repository's projects.conf
crates/tmux/             session, one <project>/<process> window per process, logs
crates/devcli/           pupitred dev: the terminal's verbs over the protocol handlers, through sudo when the state is sealed
crates/mcp/              pupitred mcp: the stdio MCP server for AI agents on the VPS; see docs/contracts/mcp.md
crates/gate/             pupitre-gate, the access gate in front of every public name (decision 0017)
crates/backup/ s3/       encrypted backups and restores; the S3 client (SigV4, multipart), s3::fake an in-memory bucket
crates/selfupdate/       agent.upgrade: download, checksum and signature, version floor, replacement, rollback; binary install
crates/release/          release keygen | public-key | sign, for the release chain only: never linked into pupitred
crates/probe/            assets/probe.sh (POSIX sh, embedded), its parsing and the verdict
crates/login/            how a module asks a vendor CLI whether dev is signed in
crates/i18n/             all the agent's sentences, in French and English, one catalogue per domain
crates/gocompat/         the Go standard library's observable behaviour the bytes depend on: JSON encoding, fmt verbs, lossy UTF-8
crates/golden/           reads testdata/ and contract/ for the tests
```

A module = a folder `crates/<category>/src/<name>/` with `mod.rs`, `manifest.rs`, `module.rs`, `tests.rs`, registered in its crate's `register`. Steps are short, named closures; the engine chains them and emits the events.

## Commands

```bash
bun --cwd=apps/agent-rs run lint        # cargo fmt --check, clippy -D warnings, with and without pupitred/dev
bun --cwd=apps/agent-rs run lint:fix    # cargo fmt --all
bun --cwd=apps/agent-rs run check:types # cargo check, all targets
bun --cwd=apps/agent-rs run test        # cargo test --workspace, with and without pupitred/dev
bun run build:agent                     # dist/pupitred-linux-{amd64,arm64}, version from git describe
bun --cwd=apps/agent-rs run build:dev   # dist/dev/, with the development licence: no token and no platform
```

The release runs `bun run release` here: `PUPITRE_VERSION` and `PUPITRE_RELEASE_PUBLIC_KEY` at build time — the key derived from `PUPITRE_RELEASE_PRIVATE_KEY` by `crates/release` —, then `release sign` writes `dist/release/{publications,release}.json`. A build without `PUPITRE_VERSION` says `dev`.

## Tests

- Unit tests sit beside the code and run on `sys::fake`; `modtest::run_transcripts` replays the recorded transcripts of `testdata/internal/…/testdata` against the real handlers. A transcript is a contract with every server already installed: it changes only with the behaviour it records, on purpose.
- CI runs lint and tests on Ubuntu amd64 — then builds both binaries and runs the amd64 one — and on macOS.
- On a real system: the container of `test/vps` ([README](./test/vps/README.md)), never one of the owner's machines. Push `dist/dev` there, install, harden, and read the report and `dev status --json` before announcing that a change works. There is no automated integration suite against a server: the Go one left with the Go tree.
