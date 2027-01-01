# Monorepo

Same tooling as React-Box, same versions when they are compatible: what was verified there does not have to be verified twice.

## Tooling

| Tool | Role | Note |
| --- | --- | --- |
| Bun 1.3 | package manager, script runtime, `bun test` | Bun only, never npm or pnpm. `packageManager` pinned in `package.json` |
| Turbo 2 | task graph, cache, `--affected` | strict `envMode`: a variable not declared in `globalPassThroughEnv` reaches no task |
| Biome via Ultracite | lint and format | the root `biome.jsonc` extends `ultracite/biome/core`, `semicolons: "asNeeded"`. Same pin as React-Box (`7.8.3`) until the upgrade has been done there |
| tsgo | typecheck | `@typescript/native-preview`, TypeScript 6 |
| Husky + commitlint | hooks | pre-commit: `ultracite fix` per workspace on the staged files, and only a fully staged file is re-staged after the pass — a partially staged file is formatted on disk without its left-aside pieces entering the commit; pre-push: lint, `check:types`, affected `test`, which `SKIP_PREPUSH=1` skips when you know what you are doing; conventional commits |
| Prisma 7 | schema and migrations | generated client committed, fingerprint `packages/db/src/generated/.prisma-inputs.sha256` verified at lint by `scripts/check-prisma-client-freshness.ts`; `db:migrate production`, `db:reset production` and `db:seed production` require `PUPITRE_ALLOW_MIGRATE_ON=production` on the command line |
| Wrangler 4 | Workers, R2, secrets | `secrets.required` declared in `wrangler.jsonc`, verified before deployment |
| Rust 1.99 (`rust-toolchain.toml` of each workspace) | the app and the agent | `apps/desktop-rs` and `apps/agent-rs`, two Cargo workspaces with their own lockfile and toolchain, installed by `rustup` on first use; `lint` is `cargo fmt --check` then `cargo clippy -D warnings`, `check:types` is `cargo check`, `test` is `cargo test --workspace` — the agent's lint and tests a second time with the `pupitred/dev` feature, so the development build's code compiles too —, all run by turbo like the others. The agent links its two musl targets with the `rust-lld` the toolchain ships (`apps/agent-rs/.cargo/config.toml`), so the same command builds them on a Mac and on either Linux runner; its release profile strips the binary and obfuscates nothing — the code is public. The Go agent and the Electron app of 2.x are no longer in the tree: their sources are under the tag `v2.7.0` |

## Local development

```bash
bun install
bun dev              # site on :4321, web on :3000, agent tunnel
bun run dev:desktop  # the app in demo mode: recorded servers answer from inside the app
```

`dev:desktop` is `cargo run -p pupitre-desktop -- --demo` in `apps/desktop-rs`: no server, no account, nothing written anywhere. It is where a screen is looked at.

Without `--demo`, a development run (`cargo run -p pupitre-desktop` from `apps/desktop-rs`) is the real app, with three differences a debug build makes and a release build never does: it talks to the local console — `http://localhost:3000`, the one `bun run dev:web` serves — unless `PUPITRE_PLATFORM_URL` names another platform; it grants itself the right to install while that platform is on this computer; and it carries the agent it pushes onto a bare server from `apps/agent-rs/dist`, or from the folder `PUPITRE_AGENT_DIST` names. Nothing builds that agent for it: run `bun run build:agent` first, a stale `dist` is pushed as it stands, and a screen can then wait for a contract the pushed agent does not speak. Directed at a hosted platform, a development run behaves as production — the account's licence, nothing granted by the build.

Its data folder is the bundle identifier's: with nothing set, a debug build takes `dev.pupitre.app.debug` and a release build `dev.pupitre.app`, the installed app's. The keychain service, the instance lock and the MCP socket follow it, so a debug run never reads the installed app's secrets — the keychain trusts a binary by its hash, and each rebuild would ask for its password — and never claims `pupitre://`. `PUPITRE_BUNDLE_ID` names another identity: `dev.pupitre.app.trial` for a packaged bundle tried beside the installed app, `dev.pupitre.app` only to open the installed app's own folder on purpose.

`bun run dev:web` launches Vite and TanStack Start under the Cloudflare plugin, with the local bindings — D1 included, a SQLite file that miniflare keeps under `apps/web/.wrangler/state` and that `dev:prepare` migrates. The agent is tried on the throwaway server of `apps/agent-rs/test/vps`, a container, never on the owner's machine ([getting started](./getting-started.md#the-agent-and-the-test-server)).

### Running a workflow by hand

The six workflows start from Cron Triggers, which fire only on a deployed Worker: locally, nothing ever calls them. A revoked row is therefore never decommissioned there, and everything that depends on a deadline stays untestable.

```bash
bun run workflows:run decommission-server
```

The script hits the internal trigger with the secret that `dev:prepare` wrote, and returns the instance identifier. The names are those of `apps/web/src/workflows/registry.ts`, which remains the only list; an unknown name is refused by the Worker.

### Posting an email into the mailbox, locally

Email Routing exists only on the online zone: locally, nothing ever arrives in the platform's mailbox. `POST /internal/email` opens the same path as the Worker's `email` handler, behind the internal triggers' secret.

```bash
curl -X POST http://localhost:3000/internal/email \
  -H "x-pupitre-internal-secret: $INTERNAL_WORKFLOW_SECRET" \
  -H "x-pupitre-envelope-from: camille@exemple.fr" \
  -H "x-pupitre-envelope-to: support@pupitre.studio" \
  -H "content-type: message/rfc822" \
  --data-binary @message.eml
```

The thread is then read in the console, under `/dashboard/admin`. What becomes of the message is in [`contracts/platform-mail.md`](./contracts/platform-mail.md).

### The mailbox's real time, locally

The `InboxRealtime` class is a Durable Object exported by `apps/web/src/worker.ts`, like the workflows; its logic is in `src/realtime/inbox-realtime.ts`. The Cloudflare Vite plugin carries Durable Objects in development: `bun run dev:web` is enough, the instance is unique (`idFromName("platform")`) and miniflare keeps it under `apps/web/.wrangler/state`.

The console opens `GET /api/v1/admin/inbox/events` as a WebSocket; the Worker intercepts this path **before** Elysia — an Elysia router cannot return a `101` — resolves the session, requires membership in the Pupitre organization, then passes the request to the stub. The object keeps nothing: it accepts the socket in hibernation and broadcasts what a write pushes to it on its internal `/publish` path, behind `INTERNAL_WORKFLOW_SECRET`.

Without a socket, the console stays correct: `INBOX_POLL_INTERVAL_MS` (60 s) catches up for a dead socket, and the e2e harness, which has no Worker, works this way.

### The tunnel that makes the local console reachable

A VPS cannot reach `localhost:3000`: that is its own loopback. `bun dev` therefore launches `scripts/dev-tunnel.ts`, a **named** Cloudflare tunnel — the address does not change from one launch to the next, unlike a throwaway tunnel.

The tunnel is managed from the dashboard and runs from its token: the script only does `cloudflared tunnel run`, the token in `TUNNEL_TOKEN`. A token designates a tunnel and nothing else, where `cloudflared tunnel login` tied the whole workstation to a single account — untenable with several projects on several tunnels.

| What exists | Where |
| --- | --- |
| Tunnel `ppt-dev` | Zero Trust → Networks → Tunnels, on the zone's account |
| Public hostname `dev.pupitre.studio`, path `^/api/v1/agent/`, service `http://localhost:3000` | the tunnel's configuration, in this dashboard; the CNAME record is set with it, and every other path answers 404 |
| Tunnel token | `PUPITRE_TUNNEL_TOKEN`, in the workstation's 1Password note, injected by `dev:prepare` |

`apps/web/vite.config.ts` declares this name in `server.allowedHosts`: Vite by default refuses any host it does not know, and without this line the tunnel reaches the console only to be returned a 403. To target another tunnel, `PUPITRE_TUNNEL_TOKEN` and `PUPITRE_TUNNEL_HOSTNAME` are enough.

Without a token the script says so and stops without failing `bun dev` — the tunnel serves only to install an agent on a remote server.

The desktop app follows by itself: `PlatformAddress::agent_platform_url` (`apps/desktop-rs/crates/platform/src/address.rs`) replaces a console on this computer with this name before giving it to the agent, the console and the device flow continuing to go through `localhost:3000`. `PUPITRE_AGENT_PLATFORM_URL` designates another platform for the agent alone.

## Checks

```bash
bun run lint          # boundaries, contract freshness, ultracite, cargo fmt --check and clippy in the two Rust workspaces
bun run check:types   # tsgo per workspace, the root scripts, cargo check in the two Rust workspaces
bun run test
bun run build
```

`ci.yml` runs in two ways: on a **pull request** to `staging` or `main`, and **called by `release.yml`** (`workflow_call`) on the tagged commit, before any build. A push to `staging` triggers nothing — the pre-push hook has already passed lint, typecheck and affected tests, and the release verifies the commit going to `main` anyway. The workflows run on **GitHub's standard hosted runners** (`ubuntu-24.04`, `ubuntu-24.04-arm`, `ubuntu-22.04` for the app's glibc, `macos-15`, `windows-2025`), free and unlimited since the repository is public; a larger runner would be billed, so none is used. The Rust workspaces have their own jobs, on the systems they ship on; each one installs its workspace's pinned toolchain and keeps its Cargo registry and `target/` in the Actions cache, keyed by its `Cargo.lock` (`.github/actions/rust`).

| Job | When | What it does |
| --- | --- | --- |
| `quality` | PR to `staging` or `main`; the `ci` job of `release.yml` on the tag | gitleaks on the new commits (the PR's, or `origin/main..HEAD` for a release) with `.gitleaks.toml`, migrations applied to an empty database, then lint, typecheck, tests and build of the TypeScript workspaces; the two Rust workspaces are filtered out of turbo here and have the jobs below. No job installs Go |
| `changes` | same | `scripts/ci-scope.ts` reads the files the pull request changes and tells the four Rust jobs below whether to run; a release gives it no range, so everything runs |
| `agent-rs` | a release, or a PR that touches `apps/agent-rs` or the pipeline | `apps/agent-rs` on Ubuntu amd64: fmt and clippy, with and without `pupitred/dev`, the whole test suite twice, then the two static binaries, the amd64 one run for `version` and `hello` |
| `agent-rs-macos` | as `agent-rs` | the same lint and tests on macOS, where the agent is written |
| `app-rs-macos` | a release, or a PR that touches `apps/desktop-rs`, `apps/agent-rs/contract`, `packages/design/src` or the pipeline | `apps/desktop-rs`: fmt, clippy and tests on macOS |
| `app-rs` | as `app-rs-macos` | `apps/desktop-rs` built and tested on Ubuntu 22.04 and Windows Server 2025, the only place its Linux and Windows code compiles before a release |

The pipeline is `ci.yml`, `.github/actions`, the root `package.json` and `scripts/ci-scope.ts`. A path the app starts reading outside its folder is added to the script; its test fails until then. `quality` always runs: the merge into `main` waits for it.

**What is really enforced, and by whom.** `main` has **no protection on GitHub's side**: as long as the repository is private, the organization on the free plan sees branch protection and rulesets alike answer 403. The code now being public under Apache 2.0 + Commons Clause, these protections become available the day the repository goes public, and are then set on `main`. No check is "required" in GitHub's sense, and nothing prevents a human with write rights from merging a red pull request. What holds:

- **A release publishes nothing without a green CI.** In `release.yml`, the `ci` job calls `ci.yml` on the tagged commit; `agent` depends on it, and everything else — signing, buckets, `stable` declaration, merge — depends on `agent`. A red lint, typecheck, test or gitleaks stops the release before the first signature.
- **The merge into `main` requires the check.** `bun scripts/release/index.ts merge` reads the head commit of the `staging` → `main` pull request, waits up to five minutes for the `Quality` check run (or `CI / Quality`, its name when `release.yml` calls it) on this commit, and refuses to merge if it failed, if it is still running at the deadline, or if it does not exist — which happens when `staging` has moved forward after the tag: those commits have been verified by no one. The merge is done with `--match-head-commit`, so a push that arrived in the meantime makes it fail instead of entering unverified.
- **The release's pull request does not verify itself.** It is opened by `GITHUB_TOKEN`; the `pull_request` run it triggers waits for an approval no one gives, and expires at the merge — a one-second red cross, "workflow file issue" according to `gh run view`, "required approval but was not approved before it expired" in the annotation. It is not a CI failure: the check that counts is the release's `ci` job, on the same commit.
- **A hand-opened pull request** (to `staging`, or `staging` → `main` without a release) runs `ci.yml` normally, but nothing blocks its merge on the server side: it is up to the owner to merge only when green.

What the CI does not do, and is done elsewhere: the console's Playwright suite (`bun --cwd=apps/web run test:e2e`) is run on the owner's machine before a pull request; the agent is tried on the container of `apps/agent-rs/test/vps`, by hand — the Go agent's staging suite left with it and has no successor; the app's own end-to-end story against that container (`apps/desktop-rs/crates/app/src/e2e`, ignored tests behind `PUPITRE_E2E=1`) and its screenshots are run by hand too; no coverage is measured.

The app's packaging — signing, notarization, the AppImage, the Inno Setup installer — runs only at release time, in `release.yml`. Windows is not proven anyway: the app's SSH model — a multiplexed master session per server, keys and sockets in 0600 — has no equivalent on OpenSSH for Windows; it becomes a task the day Windows is one.

The workflows' actions are pinned by SHA, the version in a comment beside it; they move forward by hand, when decided. There is no Dependabot: its pull requests were followed by no one.

Two workspaces pass `--timeout=60000` to `bun test`: `apps/web` and `packages/api`. Their tests first build the harness's database, a SQLite file onto which all the migrations of `packages/db/migrations` are replayed before the first case: the five seconds that `bun test` grants by default leave no margin for a cold runner.

## Workspace boundaries

`scripts/assert-package-boundaries.ts` refuses: an import between two `apps/*`; an import of `@pupitre/api/lib/*` outside `packages/api`; an import of the Prisma Node entries in `packages/api/src`, `apps/web/src`; an import of a TypeScript package, or a relative path into `packages/`, from `apps/agent-rs`, which consumes the exported JSON Schema instead.

## Secrets

- Never in the repository. The pre-commit hook (`scripts/assert-no-secrets.ts`) refuses any string resembling an API key, a token or a private key, on the machine where it is installed; gitleaks, a binary pinned by fingerprint, rereads the new commits in CI with `.gitleaks.toml`, which also serves to reread the whole history by hand (`gitleaks git --redact .`). GitHub's *push protection* is not there to catch an oversight: on a private repository, it requires GitHub Secret Protection, which the current plan does not have; on a public repository, it is free and is enabled. A public repository makes every commit readable by all, history included: a secret that has entered it is a secret to rotate, not to erase.
- Local: `bun run dev:prepare` prepares `.env.local` and the links each tool expects. The three development commands call it first, so there is nothing to launch by hand. It never replaces a value already written: a filled-in `.env.local` stays as it is.
- **What is derived is not stored.** The database has no address: it is a binding. `BETTER_AUTH_SECRET` and `INTERNAL_WORKFLOW_SECRET` are drawn at random per workstation, since they need not be shared.
- **What is drawn is not typed.** The secrets one makes oneself — those for each online environment, and the `PUPITRE_PUBLISH_TOKEN` common to the environments' notes and the release's — are drawn and deposited in the 1Password notes by `bun run secrets:draw` (`scripts/draw-secrets.ts`), never by `openssl` and a copy-paste. A field already filled stays as it is; you empty it in 1Password to have it redrawn. A new secret of this family is added to the script's list, not to an instruction.
- **What is not derived comes from 1Password.** `.env.1password.tpl` is the committed template, with `op://` references and no value; the vault and the note of each environment are in `environments.json` — the workstation reads `local`'s — overridable by `OP_VAULT` and `OP_ITEM`. `op inject` fails as a whole if a field is missing, so a key stays **commented out** as long as its field does not exist in the note.
- **Nothing is blocking.** `op` absent, session closed or field missing: the script says so and falls back on what `.env.local` already carries.
- **`secrets.required` in `wrangler.jsonc` does two things at once**, and it is a trap: Cloudflare loads into the local Worker **only** the keys listed there — everything else `.dev.vars` carries is silently ignored — and `wrangler deploy` refuses to go if one of them is missing. There is no "optional" list. A variable that only local development must see is declared **in the root list only**: the `env.production` block carries its own complete list and overrides it entirely. The social sign-in identifiers appear in both lists: the product does without them on screen, but the online console offers them. A secret that appears nowhere never reaches the Worker, whatever is in `.env.local` — the symptom is a feature that believes itself unconfigured while the value is there.
- `STRIPE_WEBHOOK_SECRET` **is derived** locally, like the database: `dev:prepare` reads it through `stripe listen --print-secret`, that is, the secret of the endpoint the CLI holds for this account, and with which `bun run dev:stripe` signs. It differs from the dashboard's and so has no business in 1Password. Without the CLI, or without `stripe login`, the script says so and blocks nothing. In production, it would be required only in `BILLING_MODE=stripe`; in `off`, the webhook refuses everything without verifying anything.
- The development's **non-secret** values (`BETTER_AUTH_URL`, `VITE_APP_URL`, `EMAIL_FROM`, `PUPITRE_DOWNLOADS_URL`, `BILLING_MODE`) are neither in 1Password nor written by hand: they live in `vars` of `apps/web/wrangler.jsonc`, and `dev:prepare` copies them into `.env.local` when they are empty there. Without this copy, `.dev.vars` would mask `vars` key by key and the local Worker would start with an empty `BETTER_AUTH_URL`.
- `.env.local` is written in 0600 and linked as `apps/web/.dev.vars` (which the Worker reads) and `apps/web/.env.local` (which Vite reads): a single value to keep up to date. `.env.example` remains the reference list of names.
- Deployed: Wrangler secrets, one set per environment. `apps/web/wrangler.jsonc` declares `env.<environment>.secrets.required`; `scripts/check-worker-secrets.ts <environment>` compares this list — plus the four `STRIPE_*` when the environment carries `BILLING_MODE=stripe` — with what is bound to the Worker and refuses the deployment, naming what is missing. It also refuses a required secret declared in clear in `vars`.
- The script reads the bound secrets through `wrangler secret list`. `PUPITRE_WORKER_SECRETS` (list of names) or `--bound-from <file|->` replace this read, for tests and for a CI that already has the list.
- Signing: the Developer ID certificate and the notarization key in the release's 1Password note, copied into the repository's secrets by `release secrets` for the runners — never in a repository file nor on a disk.

## Branches

Two long-lived branches, and nothing else that lives longer than a pull request.

| Branch | What it is | What it deploys |
| --- | --- | --- |
| `staging` | the working branch: everything arrives there, directly or through a pull request. It deploys nothing: everything is tried locally, end to end | nothing |
| `main` | production, and nothing else: it changes only through the `staging` → `main` pull request, the one a release opens and merges, or one opened by hand when neither the app nor the agent changes | `app.pupitre.studio`, `pupitre.studio` |

- **`main` is neither committed to nor pushed to locally.** `.husky/pre-commit` and `.husky/pre-push` call `scripts/assert-branch-writable.ts`, which refuses both and says what to do instead. `PUPITRE_ALLOW_MAIN=1` opens the exception, once, knowingly. A local hook protects only whoever installed it, and there is no other safeguard on GitHub's side: on the free plan, `main` has neither branch protection nor a ruleset (see [Checks](#checks)). The only verification enforced by the server is the release's.
- **`main` moves forward by release, or by a pull request when neither the app nor the agent changes.** `release.yml`'s last job opens the `staging` → `main` pull request and merges it, once the version is downloadable and the CI is green on its head commit. A change that touches only the console, the site or the mails does not need a number: `gh pr create --base main --head staging`, `gh pr checks --watch` until green, then `gh pr merge --merge`, and Cloudflare Builds rebuilds both Workers. Nothing prevents merging before green on the server side: it is a discipline, not a rule. A fix to the app or the agent goes out with the next version.
- **The `staging` → `main` pull request is merged by a merge commit.** Neither squash nor rebase: they rewrite commits, and a version's tagged commit would leave `main`'s history — `git describe` would no longer see it, and `next` would count from the wrong tag. The repository allows only `merge` in *Settings* → *General* → *Pull Requests*, and `gh pr merge --merge` asks for it explicitly.
- **Tags belong to no branch.** `git push origin vX.Y.Z` makes them visible everywhere, immediately: a pull request has nothing to "bring back". The only question that matters is whether the tagged commit is reachable from `main`, which the merge commit guarantees and which squash breaks.

## Platform deployment

### The Cloudflare resource prefix

**Every resource created on the Cloudflare account carries the `ppt-` prefix**: Workers, Workflows, R2 buckets, KV, queues. The account hosts several products, each with its own short prefix; without it, a Pupitre resource is distinguished from another project's only by the memory of whoever reads it. The domain name, for its part, does not change: `pupitre.studio` stays what it is.

### The exact names

| What is created | production |
| --- | --- |
| Worker | `ppt-web-prod` |
| Domain | `app.pupitre.studio` |
| Wrangler environment | `production` |
| D1 database | `ppt-db-enam` |
| Emails R2 bucket | `ppt-mail`, bound as `MAIL`, private, default jurisdiction; CORS rule from `apps/web/r2-mail-cors.json` (`wrangler r2 bucket cors set`) so that the console reads and deposits attachments through a signed address; the Worker's `R2_*` token reads and writes there |
| Email Routing | catch-all rule on the `pupitre.studio` zone → *Send to a Worker*, `ppt-web-prod` |
| Workflows | `ppt-expire-enrollments`, `ppt-decommission-server`, `ppt-reconcile-seats`, `ppt-evaluate-alerts`, `ppt-suspend-expired-grace`, `ppt-purge-deletions` |
| Durable Object | `INBOX_REALTIME`, class `InboxRealtime` (migration `v1`, `new_sqlite_classes`); a single instance, `idFromName("platform")`, which stores nothing and broadcasts the mailbox's real time |
| Durable Object | `RATE_LIMIT`, class `RateLimit` (migration `v2`, `new_sqlite_classes`); eight instances, `idFromName` of the key's hash, which carry the budgets of the API and the authentication routes — without it, each isolate would count alone |
| Trigger | Cloudflare Builds on a push to `main` |
| Stripe | live mode |

A single online environment. There is no staging at Cloudflare: everything is tried locally, end to end — `bun dev` holds the console on a miniflare D1, the development desktop app talks to it through the `dev.pupitre.studio` tunnel, and the agent is tried on a throwaway VPS. Wrangler is in *legacy* environments: `env.production` names its Worker itself (`ppt-web-prod`, `ppt-site-prod`), otherwise Wrangler would suffix the root name with the environment's full name. The two Cron Triggers, the domain, the bindings — D1 included — and the list of required secrets all come from `apps/web/wrangler.jsonc`: the dashboard declares none of them.

### The order of creation

The steps, in the order in which they hold, are in [`deploy.md`](./deploy.md): zone, D1 databases, buckets, Email Sending, Stripe, first deployment by hand, secrets, Workers Builds projects. The tables above give the names; that document gives the steps.

### What each deployment does

`build:production` migrates the production D1 then builds with `CLOUDFLARE_ENV`, which freezes the environment in `apps/web/dist/server/wrangler.json`: the deployment no longer takes `--env`. `deploy:production` verifies the secrets, then `wrangler deploy --keep-vars`, which attaches the environment's custom domain, Cron Triggers and Workflows.

A rollback is done on the Worker's versions (`bun x wrangler rollback --config apps/web/dist/server/wrangler.json`, or the list of deployments in the dashboard). A Prisma migration, for its part, is not replayed backwards: a migration that breaks is fixed by a following migration.

### Observability

`observability` is enabled (invocation logs, 100% sampling) and `upload_source_maps` is true, so that stacks are readable. It is the platform's only observability: an uncaught exception goes up to the Cloudflare dashboard and to `wrangler tail`, nothing is sent to a third-party service.

## Cloudflare Builds

| Service | Branch | Build command | Deploy command |
| --- | --- | --- | --- |
| web | `main` | `bun install --frozen-lockfile && bun --cwd=apps/web run build:production` | `bun --cwd=apps/web run deploy:production` |
| site | `main` | `bun install --frozen-lockfile && bun --cwd=apps/site run build:production` | `bun --cwd=apps/site run deploy:production` |

Both Workers are connected to the GitHub repository: each push to `main` — that is, each release — rebuilds and deploys them, with no gesture on the workstation. The development desktop app talks to the local console.

### The site, a Worker with static assets

`apps/site/wrangler.jsonc`: `ppt-site-prod` on `pupitre.studio` and `www.pupitre.studio`. The asset layer serves `dist/` and reads `_headers` and `_redirects`; `worker/index.ts` only redirects `www` to the apex, which this layer refuses to write (relative URLs only), and relays the pages' error reports to Sentry (`POST /api/telemetry/errors`, production only).

- Security and cache headers in `apps/site/public/_headers`: `HSTS`, `CSP`, `X-Content-Type-Options`, `Referrer-Policy`, `Permissions-Policy`, and one year of immutable on `/_astro/*` and `/og/*`.
- Audience measurement: Cloudflare Web Analytics, cookieless, so no consent banner. `build:production` sets `PUBLIC_CF_WEB_ANALYTICS_TOKEN` — the site token of `pupitre.studio` from the Cloudflare dashboard (*Analytics & Logs* → *Web Analytics* → the site → *Manage site*, manual JS snippet), public since it ends up in the HTML — and only then does the page load `https://static.cloudflareinsights.com/beacon.min.js`, deferred. `bun dev`, `bun run build` and the tests load nothing. The CSP in `_headers` allows that script and the `https://cloudflareinsights.com` report endpoint. The Web Analytics site stays on manual setup: automatic injection would add a second beacon, and would also reach `app.pupitre.studio`.
- The legal guard (`apps/site/scripts/legal.ts`) fails the production build — `PUPITRE_ENV=production`, set by `build:production` — and `check:content` when a page in `src/content/legal/` carries a `TODO`, a `draft: true` or a bracketed passage to complete. See [`legal.md`](./legal.md).
- The app's release list is read at build time from `PUBLIC_RELEASES_URL`, set by `build:production` on the console — a public route, with no session: these are public files. An unreachable API does not fail the build: the download page goes out with `apps/site/src/content/site/releases.ts` and a build warning. Locally and in tests, the variable is not set, so the build never goes out on the network.

## Stripe

A single account, Managed Payments enabled and terms accepted on [Managed Payments](https://dashboard.stripe.com/settings/managed-payments): Stripe is the seller, it calculates and remits the tax, handles fraud, disputes, receipts and transactional support. See [`decisions/0007`](./decisions/0007-stripe-managed-payments.md).

One product and two prices, created identically in sandbox and in live:

| | |
| --- | --- |
| Product | a licence seat beyond the free servers, tax code `txcd_10103001` (SaaS, business use) |
| Monthly price | to be decided, `tax_behavior` `exclusive` → `STRIPE_PRICE_SERVER_MONTH` |
| Annual price | to be decided → `STRIPE_PRICE_SERVER_YEAR` |

**Stripe is dormant.** The Worker runs with `BILLING_MODE=off`, a `vars` entry in `apps/web/wrangler.jsonc` ([decision 0018](./decisions/0018-source-available-and-free.md)): Pupitre is free up to `FREE_SERVERS` servers per organization, licences beyond are granted from the admin console (`granted` product), no call to Stripe goes out, and the four `STRIPE_*` secrets are not required — `check:secrets` requires them only of an environment in `stripe`. Switching to `stripe` means creating the account, the prices and the webhook above, setting the four secrets, then changing the variable. Nothing of this dashboard exists today on the live side.

Dashboard settings: support email up to date in [Business details](https://dashboard.stripe.com/settings/business-details) (Stripe escalates there, and without an answer within 48 h it refunds); logo, terms and privacy in [Checkout settings](https://dashboard.stripe.com/settings/checkout); customer portal limited to the payment method, invoices and cancellation, never to the quantity: seats are changed from the console through `POST /orgs/:id/seats`, and `ReconcileSeats` only reports the gap with the number of servers.

Webhook `https://app.pupitre.studio/api/v1/webhooks/stripe`, one endpoint and one secret per mode, on the five events of `HANDLED_EVENT_TYPES`: `checkout.session.completed`, `customer.subscription.created`, `customer.subscription.updated`, `customer.subscription.deleted`, `invoice.payment_failed`. Locally, `stripe listen --forward-to localhost:3000/api/v1/webhooks/stripe`.

## Desktop app distribution

### The exact names

The app is built from `apps/desktop-rs` ([decision 0023](./decisions/0023-desktop-app-in-rust-on-gpui.md)) and the agent from `apps/agent-rs` ([decision 0024](./decisions/0024-agent-in-rust.md)), both since 3.0.0. The Electron apps of 2.x already installed keep reading their own feeds, which no 3.x release touches: they stay on 2.7.0 until their user installs 3.x.

| What is created | Where | Exact name |
| --- | --- | --- |
| App identifier | `apps/desktop-rs/packaging/macos/Info.plist` (`PUPITRE_BUNDLE_ID`) | `dev.pupitre.app`, unchanged since 2.x |
| App version | `apps/desktop-rs/Cargo.toml`, `[workspace.package]` | written by `next`, read by every crate as `CARGO_PKG_VERSION` |
| Trigger | `scripts/release.sh`, on the owner's Mac | the next version and its notes, then a `v*` tag set on `staging`, which `.github/workflows/release.yml` builds, publishes and merges into `main` |
| Public bucket | Cloudflare R2 | `ppt-downloads`, public domain `dl.pupitre.studio` |
| Private bucket | Cloudflare R2 | `ppt-agent`, the agent's binaries, never public |
| Agent binaries | `ppt-agent/agent/<version>/` | `pupitred-linux-amd64`, `pupitred-linux-arm64`, `release.json`, `publications.json` — the same names since the Go agent of 2.x, which the platform and every installed agent know |
| macOS artifacts | `dl.pupitre.studio/app/<version>/` | `Pupitre-<version>-universal.dmg`, Apple Silicon and Intel in one bundle; alongside, `Pupitre-<version>-universal.app.tar.gz`, what the installed app updates from — never an `AppRelease` row |
| Windows artifacts | `dl.pupitre.studio/app/<version>/` | `Pupitre-<version>-x64.exe`, the Inno Setup installer, for a person and for the update alike |
| Linux artifacts | `dl.pupitre.studio/app/<version>/` | `Pupitre-<version>-x64.AppImage`, which also serves the update, and `Pupitre-<version>-amd64.deb` |
| Update feed | `dl.pupitre.studio/app/<channel>/` and `app/<version>/` | `release.json` |
| Electron feeds, 2.x | `dl.pupitre.studio/app/<channel>/` | `latest.yml`, `latest-mac.yml`, `latest-linux.yml`, frozen at the last 2.x |
| macOS certificate | Apple Developer | `Developer ID Application: <Moroccan company> (<Team ID>)` |
| Notarization key | App Store Connect | API key, *Developer* role, file `AuthKey_<KeyID>.p8` |
| Workflow runners | GitHub Actions | standard hosted runners, free for a public repository: Ubuntu 24.04 x64 and arm64, Ubuntu 22.04 x64 for the app's Linux build, macOS 15 on Apple Silicon, Windows Server 2025 |
| AppImage tool | repository variable `APPIMAGETOOL_SHA256` | the SHA-256 of AppImageKit 13's `obsolete-appimagetool-x86_64.AppImage`, which the Linux job checks before running it |
| Windows signing | Azure Trusted Signing | account `ppt-signing`, certificate profile `ppt-app` — see [`tasks/windows-signing.md`](./tasks/windows-signing.md) |

Each artifact goes up with a `.sig` file beside it: the Ed25519 signature of the release key, the same as the agent's, over `pupitre-app\n<version>\n<system>\n<architecture>\n<sha256>\n`. Installers are also recorded in the `AppRelease` table, with the file's sum and size. On macOS and Windows, it is the system's signature that protects the installation; on Linux, this one is the only one, and it is verified by hand.

`release.json` is what the installed app reads, typed by `AppUpdateManifestSchema` in `packages/shared/src/releases` and exported to `apps/desktop-rs/contract/app.json`: the version, its notes, and one build per system and chip — the update archive's absolute address, its size, its sha256 and its signature. `app publish` writes it under `app/<version>/`, then under `app/<channel>/`; `promote` copies the version's one under the channel it is named. A Mac of either chip takes the universal build.

### The public bucket

An R2 bucket `ppt-downloads`, **public access enabled** through the custom domain `dl.pupitre.studio`, TLS 1.2 minimum. It contains only app artifacts, their `.sig`, the 2.x `.blockmap` files and the update feeds. The agent's binary never enters it: it stays in the private bucket, served by a five-minute signed URL to a server that presents its token (see [`security.md`](./security.md)).

### The release secrets

They live in **a 1Password note**, `pupitre-GitHub` in the shared vault, one field per name; `scripts/release/release.env.tpl` references them, and `bun scripts/release/index.ts secrets` reads each reference through `op read` and sets it as a repository secret through `gh secret set` — to rerun when a value rotates in the note. The workflow hands each secret to the step that needs it, and reads the clear values from the same template. Nothing is ever written to a disk.

| Field | What it is | How to obtain it |
| --- | --- | --- |
| `PUPITRE_RELEASE_PRIVATE_KEY` | the private half of the Ed25519 key that signs the agent and the app's artifacts; its public half is `AGENT_RELEASE_PUBLIC_KEY` in `packages/shared/src/releases`, and `agent build` refuses a private key that does not match it | made once, outside any agent session, by `bun --cwd=apps/agent-rs run release:keygen` — or, for the pair in use, by its Go predecessor, in the same format |
| `PUPITRE_PUBLISH_TOKEN` | the publication token, prefixed `pupitre_pub_`: it opens only the four version routes, does not expire and belongs to no one | drawn once, set on the console's Worker and here — see [`deploy.md`](./deploy.md) |
| `R2_ACCESS_KEY_ID`, `R2_SECRET_ACCESS_KEY` | the chain's R2 access, over S3, limited to the two buckets — a Cloudflare API token would open all the account's | Cloudflare → *R2* → *Manage API tokens*, *Object Read & Write* on `ppt-agent` and `ppt-downloads` |
| `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD` | the Developer ID certificate as `.p12`, base 64, and its password; the runner imports it into a throwaway keychain for the duration of the build | Keychain Access → export the certificate and its private key as `.p12`, then `base64 -i certificate.p12 \| pbcopy` |
| `APPLE_API_KEY_CONTENT` | the `.p8` of the notarization key, in base 64 | `base64 -i AuthKey_<KeyID>.p8 \| pbcopy` |
| `APPLE_API_KEY_ID` | the key's identifier | the *Key ID* column in App Store Connect |
| `APPLE_API_ISSUER` | the issuer's identifier | at the top of App Store Connect's *Keys* page |

The values that are not secrets — the two platforms, the buckets' address and name, the R2 account identifier — are written in clear in the same template. A `stable` release refuses to build Windows as long as the three `AZURE_SIGNING_*` variables — the endpoint, the account, the profile — and the three `AZURE_*` secrets of Azure Trusted Signing are not set, unless `PUPITRE_ALLOW_UNSIGNED_WINDOWS` says otherwise — [`tasks/windows-signing.md`](./tasks/windows-signing.md). The Rust app checks no Authenticode publisher, so `AZURE_SIGNING_PUBLISHER` is no longer read.

No token enters the app's binary: the artifacts are public, and the app has nothing to present in order to update. What the build does put in it: `PUPITRE_DOWNLOADS_URL`, `PUPITRE_UPDATE_CHANNEL` and `PUPITRE_RELEASE_PUBLIC_KEY`, read by `crates/updater` at compile time.

### The order of creation

The release key, the buckets, the Apple account, the notarization key, the 1Password note: [`deploy.md`](./deploy.md), steps 3 and 8.

### What each release does

Each step is a command of **`scripts/release`** — `bun scripts/release/index.ts <step>`, idempotent, driven by its environment, tryable with `--dry-run`. `scripts/release.sh` chains the first ones on the owner's Mac, with no secret at all, and pushes the tag; `.github/workflows/release.yml` chains the others on its runners, one job per system. The private bucket is the only place where a step passes something to the next: a job that fails is rerun alone, and any machine that holds the key resumes any step — the day the runners are our own, the workflow changes host and nothing else.

| Step | What it does |
| --- | --- |
| `next` | the next version from the last tag (`--patch` by default, `--minor`, `--major`, or `--version=`), written to `apps/desktop-rs/Cargo.toml`, then `cargo update --workspace --offline` so the lockfile names it too |
| `resolve` | the version from this manifest, the channel — `stable` unless asked otherwise — and the refusal to start from anywhere but `staging` |
| `notes` | the changelog entry in both languages, drafted by `claude -p` from the commits since the last tag; **the script stops there so that it is read**, and resumes when rerun |
| `check` | the changelog in each language and the version the app declares |
| `ship` | commit `chore(release): vX.Y.Z` of the version and the notes, tag, push of `staging` and the tag; it is this push that launches `release.yml` |
| `agent build` | `pupitred` for `linux/amd64` and `linux/arm64` from `apps/agent-rs` (`bun run release`: `cargo build --release --locked` for both musl targets with `PUPITRE_VERSION` and `PUPITRE_RELEASE_PUBLIC_KEY`, then `release sign`), refused first if the private key's public half is not the one the apps trust; then tested — public key embedded, `version` and `hello` on the machine of each architecture — amd64 on the building runner, arm64 on the `agent-arm64` job, which runs the binaries it is handed with no toolchain and no private key, never under emulation — or **taken from the bucket** if it is already there: the platform holds the fingerprints of the first declaration |
| `agent publish` | `agent/<version>/` of the **private** bucket — binaries, `release.json`, `publications.json` — then `POST /api/v1/admin/releases` to production |
| `desktop` | the app for the runner's system, by `apps/desktop-rs/packaging/` — macOS universal, signed and notarized, Windows signed by Azure Trusted Signing, Linux on Ubuntu 22.04; in `stable`, a missing signing value stops the build; built with the channel, the bucket's address and the release public key; installers and update archives handed to `app publish` as the run artifact `app-<version>-<system>`, kept a day — never through a bucket |
| `app publish` | signs with the release key each installer and each update archive, deposits files and `.sig` on the **public** bucket, declares each installer through `POST /api/v1/admin/app-releases`, writes `release.json` under the version then under the channel, and keeps the declared rows in `app/<version>/publications.json` of the private bucket |
| `verify` | from the outside, what a customer meets: the platform describes the version, the public bucket serves each file whole, the channel's `release.json` names the version, offers an update to each system, holds a signature the release key vouches for on each build, and each file it names is served whole with its `.sig` — the report becomes the run's summary |
| `github-release` | the GitHub release of the tag, after `verify`: the changelog entry's title and English body, then a table linking each installer on `dl.pupitre.studio`; no file is attached, the agent neither — the app installs it. `stable` is marked latest, any other channel a pre-release; run again, it edits the release |
| `merge` | everything the version names is downloadable: the `staging` → `main` pull request is opened — the body is the English changelog entry — and merged by a merge commit; a pull request left open is taken over, a `main` that already holds the tag has nothing to do. The `main` push rebuilds the site and the console |
| `promote` | the rollback: `gh workflow run promote.yml -f version=X.Y.Z` puts a published version back in the channel, agent side and app side, and points the channel's feeds at its files — `release.json` for a 3.x version, the three `latest*.yml` for a 2.x one; `-f only=agent` or `-f only=app` rolls back one half |

A version therefore goes out **`stable`, in one go**, declared to production; nothing is rebuilt or re-signed — a second build would give other binaries, other signatures and other checksums for the same version number. Going back is promoting the previous version.

A build with no signing identity does not stop: the packaging scripts leave the app unsigned when they receive no certificate — which is what makes `bun --cwd=apps/desktop-rs run package:macos` usable on the owner's machine, and what a `beta` build does. A `stable` build stops: `desktop` refuses to start without the five Apple values or the six Azure values. On a runner, `package.sh` imports the note's certificate into a throwaway keychain, signs with the hardened runtime, notarizes the bundle then the `.dmg` with `notarytool --wait`, and staples both.

A rollback is done by promoting the previous version: neither app goes down a version, but the channel's feed points at the old one again, and an already-updated app waits for the next. Since 3.0.0 the two halves roll back apart:

- **The agent alone back to Go 2.7** (`-f version=2.7.0 -f only=agent`): the platform serves Go 2.7 to new installs and to agents still on 2.x, and steps 3.x down to `beta`. A server already on the Rust agent keeps it until a newer version or an explicit downgrade, `agent.upgrade` with `allow_downgrade`. The Rust app drives a Go 2.7 agent as it drives its own: same protocol, same generation of the compatibility sheet.
- **The app alone back to 2.7** (`-f version=2.7.0 -f only=app`): the download page offers the Electron installers again. A Rust app already installed stays on 3.x — `app/stable/release.json` is left as it was, since 2.7.0 has none; an Electron app installed again follows its own feeds.

Only a version still in both buckets can be promoted: older versions are deleted by hand to free space, which also breaks the download links of their GitHub releases.

### The changelog

`apps/site/src/content/changelog/<language>/<version>.mdx` is the **only** source. One entry per version and per language, the file name being the version with dashes — `0-2-0.mdx`. The site does not render it: since 14 September 2026 there is no changelog page, the download page shows the published version and that is all.

| Who reads it | What it does with it |
| --- | --- |
| The release chain | `notes` drafts it through `claude -p` for the owner to review, `check` refuses to build if it is missing in either language, `app publish` passes the English entry's body as release notes |
| The platform | records it in `AppRelease.notes`, from where the console and the desktop app pull it through `GET /api/v1/releases/app/:version` |

`scripts/release-notes.ts` does both: `--check` verifies that a version is covered everywhere, with no argument it writes the entry's body. The stored notes are English because `AppRelease.notes` is a single string and English is the language the site serves without a prefix.

### What is built where

Each system signs its own build: notarization needs macOS and Trusted Signing needs Windows, which is the reason for the matrix `macos-15`, `windows-2025`, `ubuntu-22.04` in `release.yml` — and the reason the release is not done from a Mac. Linux builds on 22.04 because the binary links the glibc of the machine it is built on, and the download page promises Ubuntu 22.04.

| System | What comes out | What signs it |
| --- | --- | --- |
| macOS | one universal `.dmg` and its `.app.tar.gz` for the update, `lipo` of the `aarch64` and `x86_64` builds | Developer ID certificate, hardened runtime, notarization of the bundle and the `.dmg`, then the release key |
| Windows | the Inno Setup installer, x64, `/VERYSILENT` for the update | Azure Trusted Signing — mandatory in `stable` once configured — then the release key |
| Linux | AppImage and `.deb`, x64 | the release key alone: Linux has no authority to answer to |

The `.deb` is called `pupitre` like the 2.x one, so apt replaces it; the Linux executable is called `pupitre`, and `pupitre.desktop` aligns with it so that the desktop environment links the window to its launcher.

### The compatibility sheet

`packages/shared/src/compat` carries the only table that says which app drives which agent: one row per generation, with its protocol, the first app version and the first agent version of that generation. It goes into `apps/agent-rs/contract/schema.json` through `bun run contracts:export`, a file both the agent and the app compile into themselves.

3.0 opens no row: the protocol stays 3, and the Rust app and agent are versions of the 2.0 generation. A 2.x Electron app drives a 3.x agent and a 3.x app drives a 2.x agent, as the tests of `packages/shared/src/compat` hold.

Between two rows, all app versions drive all agent versions. A row is added the day one can no longer drive the other: the protocol removes or renames a field, in the same pass as the `PROTOCOL_VERSION` change, or a gesture changes path without the protocol changing. This is the case of 1.0: `{ protocol: 2, app: "1.0.0", agent: "1.0.0" }`, because a 1.0 agent reserves privileged commands for `pupitred serve --privileged` (decision 0015), which a 0.x app never opens. An agent's `hello` then refuses the app under its floor, even on the same protocol, with the version to reach; the app reads the same sheet and sends an agent under its own to reinstallation, which pushes the binary (`binary install`, or `sh -c` under the earlier `NOPASSWD:ALL` rule) then launches `agent.migrate`. `agent.upgrade` does not fit there: the earlier agent verifies its successor through a `hello` that carries its own version, which the successor refuses, and it rolls back. The 1.0 agent announces itself to its successor under the version it installs, so that a floor raised later no longer undoes an update.

### What the update does not cover

The `.deb` is installed by apt and updated by apt: the app does not touch it, and says so. The AppImage, the macOS app and the Windows installer replace themselves. A development build looks for no update; a packaged build follows the channel `PUPITRE_UPDATE_CHANNEL` gave it, `stable` by default, on the bucket `PUPITRE_DOWNLOADS_URL` gave it, and trusts the key `PUPITRE_RELEASE_PUBLIC_KEY` gave it; a build missing the address or the key does not update at all.

Nothing installs without the release key (`apps/desktop-rs/crates/updater`): the app reads `app/<channel>/release.json` at start then every four hours, takes the build of its system and chip — or the universal one —, downloads it, and refuses it unless its size, its sha256 and its signature hold. On macOS the verified archive replaces the bundle; on Linux the AppImage is renamed over the running one; on Windows the installer runs silently once the app has quit. On macOS and Linux, a version that does not open its window is rolled back at the next launch.

**No update from 2.x.** An Electron app never installs 3.x: its feeds keep naming the last 2.x, and nothing points them at a Rust build. The user downloads 3.x; at first launch it offers to import the Electron app's data ([decision 0023](./decisions/0023-desktop-app-in-rust-on-gpui.md)).

## The database

Cloudflare **D1**, one online database: `ppt-db-enam` (`89b05eda-2e19-4643-a383-935836b4bbd8`), in North America (`enam`) like the three R2 buckets, bound as `DB` in `apps/web/wrangler.jsonc` and named in `environments.json`; locally, the D1 that miniflare keeps under `apps/web/.wrangler/state`. It replaced on 20 September 2026 `ppt-db` (`8c4cd3b5-7375-4a69-8b84-b3b78c734cf5`), created in Western Europe — a D1 region cannot be changed, you recreate and import — and is to be deleted once `main` is deployed on it. The Worker uses *smart placement*: it runs next to the database, not at the edge closest to the caller. There is no address, no secret, no compute to wake: the whole platform is at Cloudflare, and a database with no traffic costs nothing.

**Prisma 7 on the D1 adapter** (`@prisma/adapter-d1`), the schema in `provider = "sqlite"`. The Worker opens a client on its binding at each request and each workflow run (`withPrismaClient` in `src/worker.ts`); everything below reads it through `@pupitre/db/scope`, never seeing a binding — and a test gives it its own, a SQLite file built from the same migrations that D1 applies (`@pupitre/api/testing`). SQLite settles two things: no interactive transaction (none is written), and a case comparison is done in code, not in the query.

**Migrations are SQL files**, `packages/db/migrations/NNNN_<name>.sql`, in D1's registry (`d1_migrations`) and applied by wrangler: `bun run db:migrate <local|production>`, production with `PUPITRE_ALLOW_MIGRATE_ON=production` on the command line. `bun run db:migrate:new <name>` writes the next one: the migrations replayed on a throwaway SQLite, the schema diffed against it. `bun run db:reset <target>` drops all tables then replays everything. The build (`build:production`) migrates before building; the CI applies the migrations on an empty local database, and the tests replay them. Locally, `dev:prepare` migrates miniflare's D1: the console starts on a database that exists.

**Pupitre's organization and its administrator are set by a seed**, `bun run db:seed <local|production> <address>`, production with `PUPITRE_ALLOW_MIGRATE_ON=production` on the command line, like a migration. It creates the `pupitre` organization under the identifier `org_pupitre`, gives the account of this address the identifier `usr_pupitre_admin` and the `platform_admin` role, and enrols it as owner of this organization under `mem_pupitre_admin` — the five identifiers are those of `@pupitre/shared/platform`, and they no longer move. Better Auth created this account with a randomly drawn identifier: the seed renames it, and the `ON UPDATE CASCADE` foreign keys carry along everything that referred to it; `ServerRevokedDevice.revokedByUserId` and `AffiliateLink.createdById`, which have none, are taken over by hand in the same pass. D1 opens no transaction: each statement is idempotent on its own, and replaying the seed changes nothing. It refuses rather than overwrite — another organization on the `pupitre` slug, another account on `usr_pupitre_admin` — and says in one line what it did with each of the three rows.

## Dependencies

The root `package.json`'s `overrides` are the single source of truth for the install tree; Bun ignores per-workspace overrides. Each pin has a reason written here; none is added without a passing `bun audit` and `bun run build`.

| Pins | Why |
| --- | --- |
| `css-what`, `domutils` | `css-select` 6 (Astro, svgo) and `htmlparser2` 8 (React Email) ask for ranges without the fix |
| `glob`, `minimatch` | ultracite and Sentry's bundler plugins ask for ranges without the fix |
| `effect`, `mysql2` | Prisma's CLI pins exact versions without the fix; neither runs in the Worker |
| `fflate` | `@shuding/opentype.js` and satori stay on 0.7 |
| `ws` | raised for every tool at once: wrangler, vitest, happy-dom, libsql |

A pin is removed once its dependents ask for a fixed version by themselves.

A dependency that several workspaces share takes its version from the root `package.json`'s `catalog`, and each workspace declares it `catalog:`: it is raised in a single place. What a single workspace uses stays hard-coded — `vite` and `@vitejs/plugin-react`, which only `apps/web` uses — and so does the Prisma family, because the versions declared in `packages/db/package.json` enter the generated client's fingerprint.

Node (`engines`) and Bun (`packageManager`) are declared only at the root: no workspace installs alone.

Pins inherited from React-Box, to recheck at the first upgrade: `typescript ^6` (TS 7 still breaks tools), `ultracite 7.8.3` (the next version reformats the whole repository), `better-auth` exact (minors have already broken `customSession`).

**The development `workerd`'s heap.** The `workerd` that miniflare launches under `bun run dev:web` runs with the default V8 heap, about 1.4 GB, whereas the console's Worker stabilizes closer to 1.8 GB after a long HMR session. Miniflare 5 reads `MINIFLARE_WORKERD_V8_FLAGS` and passes it to the workerd configuration's `v8Flags` field: `apps/web`'s `dev` script sets it to `--max-old-space-size=4096`. No patch is needed, and miniflare 5 itself relaunches a `workerd` that dies.

## External dashboards

Cloudflare Builds, Cloudflare Email Sending, Cloudflare Email Routing (the `pupitre.studio` catch-all rule), D1 (both databases), R2 (the three buckets: `ppt-downloads` and its public domain, `ppt-agent`, `ppt-mail`), Stripe, Apple Developer, Azure Trusted Signing. This document is what describes them; nothing in the repository can verify what they run. When a table above changes, the dashboard changes in the same pass.
