# Getting started

How to install the tools, run every part of Pupitre on your machine, and test it end to end. For the rules a contribution follows, read [`CONTRIBUTING.md`](../CONTRIBUTING.md).

## What runs where

| Part | Folder | Runs on | Started by |
| --- | --- | --- | --- |
| Site and public docs | `apps/site` | `http://localhost:4321` | `bun dev` or `bun run dev:site` |
| Console, API (`/api/v1`) and auth (`/api/auth`) | `apps/web` | `http://localhost:3000` | `bun dev` or `bun run dev:web` |
| Desktop app | `apps/desktop-rs` | a native window | `bun run dev:desktop` (demo), or `cargo run -p pupitre-desktop` in its folder |
| Agent `pupitred` | `apps/agent-rs` | a Linux server (amd64 or arm64) | built with `bun run build:agent`, pushed by the desktop app |

The desktop app is the product: it inspects a server you rent, hardens it, installs the services you tick, and drives it over SSH. The console is where an account, its organizations and their servers live; the app calls it. The agent runs on the server and does the work.

## Prerequisites

- **macOS or Linux.** Windows works for the desktop app alone; the monorepo scripts assume a POSIX shell.
- **[Bun](https://bun.sh) 1.3.14** — the version pinned in `package.json` (`packageManager`). Bun is the only package manager: never `npm`, `pnpm` or `yarn`.
- **Node.js 22 or later** — the console's build tooling and Playwright need it.
- **Rust, through [rustup](https://rustup.rs)** — for the desktop app and the agent. Each of the two workspaces pins its toolchain in `rust-toolchain.toml`, and `rustup` installs it on the first `cargo` command, with the agent's two Linux musl targets. No other linker or cross-compiler is needed: the agent links with the toolchain's own `rust-lld`.
- **Git** and **OpenSSH** — the desktop app uses the system's `ssh`.
- **Docker** (OrbStack, Docker Desktop or the Docker engine) — optional, for the throwaway test server the agent is tried on.

Optional tools, never needed to run the project:

- the **Stripe CLI** — only when you work on billing with `BILLING_MODE=stripe`;
- **cloudflared** — only to let an agent on a remote server reach your local console;
- the **1Password CLI** (`op`) — maintainers only, to fill the shared development secrets.

## Install

```bash
git clone https://github.com/React-Consulting-SARL-AU/pupitre.git
cd pupitre
bun install
```

`bun install` also installs the Git hooks (Husky): lint and secret checks before a commit, lint, typecheck and affected tests before a push, and a refusal to commit or push on `main`.

## Start the site and the console

```bash
bun dev
```

The first step, `bun run dev:prepare`, writes `.env.local` at the root from [`.env.example`](../.env.example) and links it into `apps/web/`. It:

- generates the per-machine secrets (such as `BETTER_AUTH_SECRET`);
- copies the non-secret defaults from `apps/web/wrangler.jsonc` (`BILLING_MODE=off`, …);
- creates the local database — a Cloudflare D1 that miniflare keeps under `apps/web/.wrangler/state` — and applies every migration.

Without 1Password, the shared values stay empty, and what needs them stays off: social sign-in (GitHub, Google), outgoing mail, R2 storage, the agent tunnel. Everything else works. `.env.local` is ignored by Git; never commit it.

Then open:

- the console at <http://localhost:3000>;
- the site at <http://localhost:4321>.

To sign in to the local console, ask for a magic link with any email address: without mail configured, the console prints the message in its terminal output instead of sending it, link included — open that link. Tokens are only printed for a link to `localhost`; any other link is redacted. `bun run db:seed local <your email>` makes that account the owner of the platform's own organization and its administrator, which opens `/dashboard/admin`.

`bun run dev:site` and `bun run dev:web` start one of the two.

## Start the desktop app

To look at the app with nothing else running:

```bash
bun run dev:desktop
```

That is the **demo**: recorded servers answer from inside the app, there is no account, and nothing is written anywhere.

To run the real app against your local console, with the console running in another terminal:

```bash
cd apps/desktop-rs
PUPITRE_BUNDLE_ID=dev.pupitre.app.trial cargo run -p pupitre-desktop
```

A development build talks to the local console (`http://localhost:3000`). It does not need an account: on the sign-in screen, **Continue without an account** opens the app in development mode. `PUPITRE_PLATFORM_URL` points it at another platform, where it behaves like the installed app.

`PUPITRE_BUNDLE_ID` names the folder the app keeps its files in (servers, keys, SSH configuration), under your system's application data, and its keychain service. Leave it out and a development run uses `dev.pupitre.app`, the folder of an installed Pupitre: keep the trial name unless that is what you want.

## The agent and the test server

Never point a development build at a server you care about. The repository ships a disposable Ubuntu 24.04 machine running systemd in a container, reachable over SSH on port 2222:

```bash
cd apps/agent-rs/test/vps
docker compose up -d --build
```

Build the agent before you add the server — a development app pushes what it finds in `apps/agent-rs/dist/`, and nothing builds it for you:

```bash
bun run build:agent
```

Root opens with the password `pupitre`, like a freshly rented VPS. In the app, add a server at `127.0.0.1`, port `2222`, user `root`, then follow the onboarding: the app installs its key, pushes the agent, installs the services you tick, and hardens the machine (root is closed, the app then connects as `dev`).

`docker compose down -v && docker compose up -d --build` gives you a brand-new machine. See [`apps/agent-rs/test/vps/README.md`](../apps/agent-rs/test/vps/README.md) for the details and the pitfalls (fail2ban banning your own address after failed attempts, host keys).

`bun --cwd=apps/agent-rs run build:dev` writes, under `dist/dev/`, the agent built with the development licence, which needs neither a token nor a platform; `PUPITRE_AGENT_DIST` points the app at that folder.

## Run the checks

From the root:

```bash
bun run lint            # Biome (Ultracite), content checks, contract freshness, cargo fmt and clippy
bun run lint:fix
bun run check:types
bun run test
bun run build
```

One workspace: `bun --cwd=<workspace> run <script>`, for instance `bun --cwd=packages/api run test`.

Things worth knowing:

- **Site tests run under Vitest:** `bun --cwd=apps/site run test`. Plain `bun test` in `apps/site` fails on Astro components.
- **Agent:** `bun --cwd=apps/agent-rs run test` runs `cargo test --workspace` twice, without and with the `pupitred/dev` feature; `lint` is `cargo fmt --check` and `cargo clippy -D warnings`, twice the same way. Its tests run on a fake system and replay recorded transcripts; on a real system, the agent is tried on the test server above. See [`apps/agent-rs/CLAUDE.md`](../apps/agent-rs/CLAUDE.md).
- **Desktop app:** `bun --cwd=apps/desktop-rs run test` and `run lint`. The tests draw no window. `cargo test -p pupitre-desktop screenshots -- --ignored`, on macOS, writes each screen in both themes under `apps/desktop-rs/target/screenshots/`. See [`apps/desktop-rs/CLAUDE.md`](../apps/desktop-rs/CLAUDE.md).
- **End-to-end tests of the console:** `bun --cwd=apps/web run test:e2e`, Playwright against a local harness. Run `bunx playwright install chromium` once. If port 3000 is taken, prefix the command with `PUPITRE_E2E_PORT=3300`.
- **Contracts:** after changing a schema in `packages/shared`, run `bun run contracts:export`. It writes the JSON Schema and the fixtures that the agent and the app read (`apps/agent-rs/contract/`, `apps/desktop-rs/contract/`), and `bun run lint` fails if you forget.
- **Database:** after changing `packages/db/prisma/schema.prisma`:
  - `bun run db:migrate:new <name>` writes the next SQL migration;
  - `bun run db:generate` regenerates the clients, which are committed;
  - `bun run db:migrate local` applies the migration.

## Where to read next

- [`docs/architecture.md`](./architecture.md) — the rules that never move.
- [`docs/contracts/`](./contracts/) — the app ↔ agent protocol, the platform API, the service catalogue, config migrations, backups.
- [`docs/desktop.md`](./desktop.md) — how the desktop app works inside.
- [`docs/monorepo.md`](./monorepo.md) — tooling, branches and the release chain.
- [`docs/decisions/`](./decisions/) — why things are the way they are.
- [`docs/product/PRODUCT.md`](./product/PRODUCT.md) and [`docs/product/DESIGN.md`](./product/DESIGN.md) — the product, its voice and its design system.
