# Decisions

One decision per file, numbered, never rewritten: a decision that changes is replaced by a new one that cites it. An agent that wants to "improve" a decision reads it first, then flags it to the owner if it thinks it is wrong.

| No. | Decision |
| --- | --- |
| [0001](./0001-closed-source.md) | Closed product — replaced by 0018 |
| [0002](./0002-byo-server-first.md) | The "bring your own server" offer first |
| [0003](./0003-compiled-go-agent.md) | A compiled Go agent rather than scripts — replaced by 0024 |
| [0004](./0004-elysia-better-auth-prisma-neon.md) | Elysia, Better Auth, Prisma 7, Neon |
| [0005](./0005-tanstack-start-single-worker.md) | TanStack Start on Cloudflare Workers, a single deployment |
| [0006](./0006-astro-marketing-site.md) | Astro for the site |
| [0007](./0007-stripe-managed-payments.md) | Stripe Managed Payments as Merchant of Record — dormant since 0018 |
| [0008](./0008-monochrome-design.md) | Monochrome design, light and dark |
| [0009](./0009-entitlement-bound-to-server.md) | Right of use bound to the server, seven-day grace period — became the licence through 0018 |
| [0010](./0010-code-generated-by-agents.md) | All the code is produced by agents |
| [0011](./0011-cloudflare-d1.md) | Cloudflare D1 rather than Neon: the whole platform at Cloudflare |
| [0012](./0012-ssh-config-include.md) | A single `Include` line in `~/.ssh/config`, on request |
| [0013](./0013-encrypted-s3-backups.md) | Encrypted backups in the customer's S3 bucket |
| [0014](./0014-keys-approved-by-a-device.md) | Access to the server is granted only by an already authorized device |
| [0015](./0015-sudo-by-password.md) | `dev` uses a password for sudo, except for `pupitred` |
| [0016](./0016-removal-of-server.md) | The original bash stack leaves the repository |
| [0017](./0017-access-gate.md) | Published addresses go through a gate, a project is protected by default |
| [0018](./0018-source-available-and-free.md) | Source available under Apache 2.0 + Commons Clause, free up to three servers, licence beyond |
| [0020](./0020-port-spans.md) | A process reserves a span of ports, from its main one on |
| [0021](./0021-browser-mcp.md) | AI agents drive the server's browser themselves, through Playwright MCP |
| [0022](./0022-local-agents-through-mcp.md) | An AI agent on the laptop reaches Pupitre through MCP, every change allowed in the app |
| [0023](./0023-desktop-app-in-rust-on-gpui.md) | The desktop app in Rust on GPUI, reinstalled rather than updated from Electron |
| [0024](./0024-agent-in-rust.md) | The agent in Rust, a byte-for-byte drop-in for the Go one |
