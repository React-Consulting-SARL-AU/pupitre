# Pupitre Monorepo

Product: [`docs/product/PRODUCT.md`](./docs/product/PRODUCT.md) · design: [`docs/product/DESIGN.md`](./docs/product/DESIGN.md).

Pupitre is source-available: the code is public, under the Apache 2.0 licence with the Commons Clause ([`LICENSE`](./LICENSE), licensor React Consulting SARL AU). It is not open source in the OSI sense: anyone can read, modify and self-host the code, and no one can sell Pupitre or a service that derives its main value from it. The hosted platform is free up to `FREE_SERVERS` servers per organization; beyond that, a licence is required, currently granted by a platform admin (see [decision 0018](./docs/decisions/0018-source-available-and-free.md)). Everything committed is public: no secrets, no customer data, no internal notes. All the code is produced by agents; the project owner specifies, reviews and validates.

## Rules

- The rules that do not move (see [`docs/architecture.md`](./docs/architecture.md)): the customer's server is the source of truth for what concerns it; no private key outside the customer's laptop; no inbound connection to the customer's server; nothing readable left on the server, only a binary and configuration files; the app stays usable for seven days without the platform.
- An update reinstalls nothing. Any change to the shape of a configuration file (`/etc/pupitre` on the VPS, the app's files on the laptop) comes with a numbered migration in the matching registry, never a "the code will read both shapes". Procedure: [`docs/contracts/config-migrations.md`](./docs/contracts/config-migrations.md) and the `config-migrations` skill.
- Contract first. Everything that crosses a boundary (app ↔ agent, app ↔ platform, console ↔ API) is typed in `packages/shared` before being implemented on both sides. An agent does not change a contract on the fly: it stops and flags it to the owner.
- Design: monochrome, semantic tokens only, colour only for state.
- No new shared package on the fly: one is created when two workspaces really share a stable contract.
- Comments are in English.
- Outside `components/ui`, one React component per file; sub-components in sibling files.
- Generated artifacts stay out of Git, except `apps/web/src/routeTree.gen.ts` and the Prisma client under `packages/db/src/generated/`: the Cloudflare Builds pipeline needs them before installation.
- Secrets live in `.env.local` at the root (ignored) and in Wrangler secrets in production.
- Commit and push only on explicit request: apply the changes, then stop for review.
- `main` is production and is not touched locally. Work goes on `staging` or on a branch that starts from it; `main` only changes through the `staging` → `main` pull request, always merged with a merge commit (the one a release opens and merges, or one by hand when neither the app nor the agent changes). There is no online staging: everything is tried locally. See [`docs/monorepo.md`](./docs/monorepo.md#branches).
- Tests that express the expected behaviour come first, then the code.
- Stay in the requested workspace: a need discovered elsewhere is flagged to the owner.

## External Configs

Cloudflare Builds, D1, Stripe and the signing certificates live in dashboards, outside the repository: keep [`docs/monorepo.md`](./docs/monorepo.md) in sync with them.
