---
name: release
description: "Ship a Pupitre version — `scripts/release.sh` on the owner's Mac: next version, changelog entry drafted by `claude -p` and reviewed, commit and `vX.Y.Z` tag; then `release.yml` on GitHub: agent and app built on the three systems, macOS notarization, Ed25519 signature of all artifacts, publication to the R2 buckets, declaration to the platform as `stable`, verification from the outside, then the `staging` → `main` pull request opened and merged by the same run — which deploys the site and the console; `promote.yml` to roll back, app ↔ agent compatibility sheet. Use when the owner asks for a release, a fix to publish, or when the release pipeline is touched. Says clearly what does not exist yet."
---

# Shipping a version

A release delivers two artifacts: the desktop app (macOS, Windows, Linux) and the `pupitred` agent (`linux/amd64`, `linux/arm64`). Both ship on the **same tag** `vX.Y.Z`, because the protocol ties them together and the compatibility sheet is read with their two numbers.

The owner's Mac writes the version and the notes and places the tag, through `scripts/release.sh`, without any secret; the tag makes `.github/workflows/release.yml` build, publish and verify the version, one runner per system, then the same run opens the `staging` → `main` pull request and merges it. The release is made from **`staging`** and ships straight to `stable` on production, `app.pupitre.studio`: there is no online staging, everything is tried locally beforehand. The push to `main` is what deploys the site and the console. See [`docs/monorepo.md`](../../../docs/monorepo.md#branches).

## Governed files

| File | Role | Exists? |
| --- | --- | --- |
| `scripts/release.sh` | the Mac's part: `next`, `resolve`, `notes` — stops there so the notes are read — then `check` and `ship` when run again | yes |
| `.github/workflows/release.yml` | the runners' part, on the tag: `ci.yml` first, then `agent build`, `agent publish`, then `desktop` on GitHub's hosted runners `macos-15`, `windows-2025`, `ubuntu-22.04`, then `app publish`, `verify`, `github-release` and `merge` | yes |
| `.github/workflows/promote.yml` | by hand, `gh workflow run promote.yml -f version=X.Y.Z [-f only=agent\|app]`: puts a published version back into a channel — the rollback | yes |
| `.github/actions/rust` | a Rust workspace's pinned toolchain, its Cargo cache, the window libraries on Linux | yes |
| `scripts/release/release.env.tpl` | the 1Password references and the public values — no secret in it; `release secrets` turns it into the repository's secrets, the workflow reads the plain values there | yes |
| `scripts/release/` | **the pipeline itself**: `next`, `resolve`, `notes`, `check`, `ship`, `agent build`, `agent publish`, `desktop`, `app publish`, `verify`, `github-release`, `merge`, `promote`, `secrets` — each step is a `bun scripts/release/index.ts <step>` command, idempotent, driven by the environment, with `--dry-run`; R2 over S3 as the only bus, with a key limited to the two buckets | yes |
| `apps/desktop-rs/Cargo.toml` | the app's version, `[workspace.package]`, which `next` writes and `cargo update --workspace --offline` carries into `Cargo.lock` | yes |
| `apps/desktop-rs/packaging/` | `macos/package.sh` (universal bundle, signing, notarization, `.app.tar.gz`, `.dmg`), `linux/package.sh` (AppImage, `.deb`), `windows/package.ps1` and `pupitre.iss` (Inno Setup, Trusted Signing); `PUPITRE_PACKAGE_DIR` and `CARGO_TARGET_DIR` say where | yes |
| `packages/shared/src/releases` | `release.json`'s schema (`AppUpdateManifestSchema`), `AGENT_RELEASE_PUBLIC_KEY`, the message the release key signs; `artefacts.ts`: what an artifact file is, installer or update archive, and its key in the bucket. Exported to `apps/desktop-rs/contract/app.json` with fixtures the Rust updater can be held to | yes |
| `apps/agent-rs/package.json` | `release` (`cargo build --release --locked` for both musl targets, `PUPITRE_VERSION`, public key derived from the private one, signature) | yes |
| `apps/agent-rs/crates/release` | `keygen`, `public-key`, `sign` — the agent's cryptography, nothing else; never linked into `pupitred` | yes |
| `packages/shared/src/compat` | the app ↔ agent compatibility sheet | yes |
| `packages/api/src/lib/releases/publish-token.ts` | the token the pipeline presents, and its two-value rotation | yes |
| `apps/site/src/content/changelog/` | one entry per version and per language — the only source of the release notes | yes |
| `scripts/release-notes.ts` | `--check` that a version is covered everywhere, otherwise writes the English entry's body | yes |
| `scripts/assert-branch-writable.ts` | the refusal to commit and push on `main` | yes |
| `docs/monorepo.md` | the branches, and the external dashboards: Apple Developer, Azure Trusted Signing, R2, Cloudflare | yes |
| `docs/deploy.md` | the end-to-end deployment, and the Worker's eleven secrets (plus the four `STRIPE_*` under `BILLING_MODE=stripe`) | yes |
| `docs/contracts/platform-api.md` | `/admin/releases`, `/admin/app-releases`, `/releases/app`, `Release` and `AppRelease` tables | yes |
| `git log <last tag>..staging` | what goes into the version | yes |

## What is still missing

| Piece | State |
| --- | --- |
| Windows signing | the Azure Trusted Signing account does not exist yet: as long as its three `AZURE_SIGNING_*` variables and three `AZURE_*` secrets are missing, a `stable` release would refuse to build Windows; meanwhile, `release.yml`'s `desktop` job sets `PUPITRE_ALLOW_UNSIGNED_WINDOWS: "1"` and Windows ships unsigned (SmartScreen warns on first launch), macOS stays enforced. See `docs/tasks/windows-signing.md` |
| `main`'s branch protection | refused by GitHub Free as long as the organization repository is private; a public repository is entitled to it, and it remains to be set the day it becomes one. The barriers are the local hooks, `release.yml`'s `ci` job on which every build depends, and `merge` which refuses to merge without a green CI on the head commit; a pull request merged by hand is held by nothing |

## Versioning

- A `vX.Y.Z` tag, semver. `Z` for a fix, `Y` for a feature, `X` when the app ↔ agent protocol removes or renames a field.
- The version is that of `apps/desktop-rs/Cargo.toml`, which `next` writes with its lockfile; `check` refuses to continue if the changelog does not cover it in both languages, and the agent receives it at build time through `PUPITRE_VERSION`. 3.0.0 is the first version built this way: the Electron app and the Go agent stopped at 2.7.0 and left the repository; their sources are under the tag `v2.7.0`, and their published files stay in the buckets for a rollback.
- The contract's `protocol` integer is independent of the version: it only changes when a field is removed or renamed. On that day — or the day a version can no longer drive the other without the protocol changing, like 1.0 and its privileged session —, a line is added to `packages/shared/src/compat` — the protocol, the first app version and the first agent version of the generation — and `bun run contracts:export` carries it to the agent. The 1.0 line is `{ protocol: 2, app: "1.0.0", agent: "1.0.0" }`; the 2.0 one, `{ protocol: 3, app: "2.0.0", agent: "2.0.0" }`, carries the `entitlement` → `license` renaming: the release that ships it is tagged `--major`, as `2.0.0`, otherwise the sheet designates a version that does not exist.
- **A version that changes the shape of a file placed on a machine carries its migration.** A renamed `install.json` field, a moved `/etc/pupitre/env` key, a `servers.json` field that moves: the entry is in the matching registry before the tag is placed, otherwise the update leaves an agent that misreads what it finds. See the `config-migrations` skill and [`docs/contracts/config-migrations.md`](../../../docs/contracts/config-migrations.md). The configuration revision has its own counter: it follows neither the version nor the `protocol` integer.
- The tag is annotated, placed by `ship` last on the Mac, never rewritten. Its annotation only serves the history: **the release notes are the changelog entry**, read by `app publish`, recorded in `AppRelease`, taken as the pull request body and displayed everywhere else. A release counts as out when its tag is on `origin` — `next` only reads those; a release stopped before that, including after `ship`'s commit and tag when the push was refused, is resumed as is by rerunning `scripts/release.sh`: `next` keeps the version tagged on `HEAD`, `ship` only does the two pushes. Each step is idempotent.

## Procedure

A release is one command, run twice:

```bash
scripts/release.sh            # a fix; --minor for a feature, --major for the protocol, --version=X.Y.Z to name it
```

Before: `staging` up to date, the tree clean, `bun run lint`, `bun run check:types`, `bun run test`, `bun run build` green, and the owner has run the candidate version locally — the dev app on the dev console, the agent on their VPS. `claude` in the PATH; the repository's secrets up to date (`bun scripts/release/index.ts secrets` after any rotation in the note). What the tag pushes is what lands on `main`: nothing unfinished lingers on `staging` at that moment.

Three things the 3.0 releases cost a rerun to learn:

- **The shell that runs `scripts/release.sh` must reach GitHub over SSH.** `ship` pushes `staging` then the tag to `origin`; without a usable key the pre-push hook runs its whole suite, passes, and the push fails after it. Check `ssh -T git@github.com` first. A push refused there loses nothing: the tag is on `HEAD`, and a rerun only pushes.
- **`bun test` never walks a Cargo `target/`.** The root script passes `--path-ignore-patterns='**/target/**'`, so that Bun finds nothing to run under a Cargo `target/`. A new `bun test` invocation that can see a Rust workspace carries the same pattern.
- **The first launch is tried from an installed bundle, not from `cargo run`.** What only a packaged app meets — the bundle identifier, its data folder and keychain service, the import offered on a first launch — is tried before the tag with `bun --cwd=apps/desktop-rs run package:macos` and the resulting `.app`, under the trial identity (`PUPITRE_BUNDLE_ID=dev.pupitre.app.trial`): a trial bundle has its own folder, keychain service, lock and socket, and does not register `pupitre://`, so it never touches the installed app.

### 1. The version and the notes

The first pass does `next` — the next version in `apps/desktop-rs/Cargo.toml` and its `Cargo.lock` — then `resolve`, then `notes`: `claude -p` reads the commits since the last tag, opens the diff when a message does not say the customer effect, and writes the two files `apps/site/src/content/changelog/{en,fr}/X-Y-Z.mdx`. The script **stops** and names the two files.

What an entry says, and what the owner checks when reading it:

- **What changes for the customer**, in their words. A commit `refactor(api): extract the serializer` produces no line; a commit `fix(desktop): the installation no longer loses its terminal` produces one.
- One heading per surface when there is enough: the app, the agent, the platform. Then, if they exist, the **known limitations** — what this version does not do yet, what remains manual.
- The two languages say the same things. The French is not a literal translation, but it says nothing the English leaves out.
- Nothing invented. A commit whose customer effect cannot be told is read in its diff, or not mentioned.

The body of the English entry **is** the release note recorded in `AppRelease.notes`: it ends up on the console's download page and in the app. It is reread for that reader. `bun scripts/release/index.ts notes --again` has it written again.

### 2. Tag, then let the runners build, publish and merge

The second pass is run without a flag: `next` keeps the version the first wrote in the manifest as soon as it exceeds the last tag, and a `--version=` that is not above that tag is refused before anything is written. It verifies (`check`) then `ship`: commit `chore(release): vX.Y.Z`, annotated tag, push of `staging` and of the tag. The tag push starts `release.yml`, whose jobs chain — `gh run watch` follows it from the terminal:

| Step | Does |
| --- | --- |
| `ci` | `ci.yml` called on the tagged commit: gitleaks on `origin/main..HEAD`, migrations, lint, typecheck, tests and build of the TypeScript workspaces, and the Rust jobs — the agent tested and built on Linux amd64 and macOS, the app linted and tested on macOS, built and tested on Linux and Windows. Red, nothing else leaves: no signature, no bucket, no declaration |
| `agent build` | refuses a private key whose public half is not `AGENT_RELEASE_PUBLIC_KEY`, then `bun run release` in `apps/agent-rs` — build, signature —, then the binary test — embedded public key, `version` and `hello` on the machine of each architecture — amd64 on the building runner, arm64 on an arm64 runner (`agent smoke`, no toolchain, no private key), never under emulation; or resumed from the bucket if the version is already there, because the platform holds the checksums of the first declaration |
| `agent publish` | `agent/<version>/` of the **private** bucket — binaries, `release.json`, `publications.json` — then `POST /admin/releases` to the platform |
| `desktop` | one job per system, `apps/desktop-rs/packaging/`: macOS universal, signed and notarized, Windows signed by Azure Trusted Signing, Linux on Ubuntu 22.04 — in `stable`, a missing signing value stops the job before the build; built with `PUPITRE_DOWNLOADS_URL`, `PUPITRE_UPDATE_CHANNEL` and `PUPITRE_RELEASE_PUBLIC_KEY`; installers and update archives handed to `app publish` as the run artifact `app-<version>-<system>`, kept a day |
| `app publish` | each installer and each update archive signed with the release key, files and `.sig` on the **public** bucket, `POST /admin/app-releases` per installer — sending its **key** in the bucket, never an address —, `release.json` written under `app/<version>/` then `app/<channel>/`, and the rows kept in `app/<version>/publications.json`. No `latest*.yml`: the Electron apps stay on 2.x |
| `verify` | from the outside: the platform describes the version, each file it names is served whole by the public bucket, the channel's `release.json` names the version, offers each system an update the release key vouches for, and each file it names is served whole with its `.sig` — the report is the run's summary |
| `github-release` | once `verify` passed: the GitHub release of the tag, titled by the changelog entry, its English body followed by a table linking every installer the platform describes on `dl.pupitre.studio` — no file attached, the bucket stays the only source; `--latest` in `stable`, `--prerelease` otherwise; a release that already exists is edited, never duplicated |
| `merge` | the `staging` → `main` pull request, body = the English changelog entry; waits up to five minutes for the `CI / Quality` (or `Quality`) check on its head commit and refuses if it failed, is late or is missing — which happens if `staging` moved after the tag —, then merges it with a merge commit (`gh pr merge --merge --match-head-commit`); a pull request left open is resumed, a `main` that already holds the tag has nothing to do. The push to `main` rebuilds the site and the console through Cloudflare Builds; done with `GITHUB_TOKEN`, it starts no workflow, and the pull request's `pull_request` run, for lack of approval, expires at merge as a red cross without a job — it is not the CI |

If the protocol changed, before the second pass: one more line in `packages/shared/src/compat`, then `bun --cwd=packages/shared run contracts:export`, committed beforehand.

A failing job reruns on its own from GitHub (*Re-run failed jobs*) — what is already in the bucket is rewritten identically, what is already declared answers 200, and the merge gets to the end. After a day the app's run artifacts are gone: a `publish` rerun then needs the `desktop` jobs rerun with it. A `merge` that refuses for lack of a check on `staging`'s head means commits arrived after the tag: the version is published, but `main` waits — the pull request left open is checked by hand (approve its pending run, or open a new one from the owner's account) then merged with a merge commit once green. A version to republish without a new tag: `gh workflow run release.yml --ref vX.Y.Z`. The `merge` job requires the repository to allow GitHub Actions to open pull requests (`docs/deploy.md`, step 8).

### 3 bis. The release key, once and for all

A **single** Ed25519 pair signs all the releases, the agent as well as the app's artifacts, stable over time. Its public half is `AGENT_RELEASE_PUBLIC_KEY` in `packages/shared/src/releases`, exported to `apps/desktop-rs/contract/app.json`, where the app reads it for the agent it delivers (`contract::schema::RELEASE_PUBLIC_KEY`); its own updater takes the key from `PUPITRE_RELEASE_PUBLIC_KEY` at build time. What follows says how it was made, and what must not be redone lightly.

The owner creates it themselves, outside any agent session — the private half must cross neither a transcript nor a file of the repository:

```
bun --cwd=apps/agent-rs run release:keygen
```

The command writes `public <base64>` and `private <base64>` to standard output, and nowhere else. The existing pair was made before 3.0.0 by the Go agent's release tool, in the same format, and stays. Then, three gestures:

1. **The private half** goes into the release's 1Password note, field `PUPITRE_RELEASE_PRIVATE_KEY`, from where `release secrets` copies it as a repository secret. It is never written to a file.
2. **The public half** is written into `AGENT_RELEASE_PUBLIC_KEY` of `packages/shared/src/releases`, then `bun run contracts:export`. `agent build` refuses a private key whose public half is not that one; changing it repudiates everything published before.
3. **The binaries** do not carry it hard-coded: `apps/agent-rs/package.json` derives it from the private half for `PUPITRE_RELEASE_PUBLIC_KEY`, and `desktop` passes the contract's value to the app's build.

The two halves go together: an app that embeds one public key and an agent built with another refuse every update, without a useful message. If the pair must change one day, the app must know the old **and** the new one while the fleet updates.

### 3. Verify the release

- macOS: `spctl --assess --type open --context context:primary-signature <the downloaded .dmg>` accepts, run on the `.dmg` **file**. Never mount a release `.dmg` on the owner's Mac to check it: LaunchServices registers the mounted copy of the app for `pupitre://`, and links then open it instead of the installed one. The `.dmg` opened and the app launched without a Gatekeeper warning is a check for a blank Mac, Apple Silicon and Intel.
- Windows: SmartScreen does not block the signed installer (it warns while Windows ships unsigned).
- Agent: `GET /api/v1/releases/agent/X.Y.Z` answers 401 without a token, a signed redirect with one.
- App: `GET /api/v1/releases/app/latest` answers without a session and names the four installers; `GET /api/v1/releases/app/X.Y.Z/macos/arm64` redirects to the universal `.dmg`; `curl -s https://dl.pupitre.studio/app/stable/release.json` names the version.
- On a reinstalled VPS: the app installs the version's agent, `hello` returns `agent_version: "X.Y.Z"`.
- `main` carries the `release: vX.Y.Z` merge commit, and `pupitre.studio` lists the version.
- Update: the previous Rust app offers and installs the new one; a previous agent — Go 2.x included — is updated by the app's banner. For 3.0.0 itself, an Electron app is not updated: it is reinstalled, and the Rust app offers the import at first launch.

### 4. Rolling back

The version shipped `stable` in one go. Rolling back means putting the previous one back into the channel:

```bash
gh workflow run promote.yml -f version=X.Y.Z -f channel=stable
```

`promote` changes the agent's channel (`POST /admin/releases/:version/promote`) and the app's (`POST /admin/app-releases/:version/promote`), then copies the version's feeds under `app/stable/` — `release.json` for a 3.x version, the three `latest*.yml` for a 2.x one. Nothing is rebuilt or re-signed. `-f only=agent` or `-f only=app` rolls back one half.

- Agent: agents already updated stay on the new version until a more recent version is published (the agent does not downgrade without an explicit gesture from the owner). Rolling the agent alone back to Go 2.7 is `-f version=2.7.0 -f only=agent`: new installs get Go, the Rust app drives both.
- App: no app goes back down, an already updated app waits for the fixed version. Rolling the app back to 2.7 offers the Electron installers again on the download page and leaves `app/stable/release.json` on 3.x.
- Only a version still in both buckets can be promoted: older versions are deleted by hand to free space, which breaks the download links of their GitHub releases.
- A fix ships on a new tag `vX.Y.Z+1`, never by rewriting the tag.

## What a release does not do

- Commit or push without an explicit request; `--force`; `--no-verify`; `PUPITRE_ALLOW_MAIN=1`. `scripts/release.sh` is the request: its second pass commits, tags and pushes.
- A squash or a rebase on the `staging` → `main` pull request: the version's tag would leave the history.
- A release for a change that touches neither the app nor the agent: the console, the site and the mails go through a `staging` → `main` pull request merged with a merge commit, without a number, and Cloudflare Builds rebuilds the Workers.
- A second build of the same number: the published version is the one the channel designates, a rollback promotes the previous one.
- A secret, a certificate, a password in the repository, a log, a session transcript.
- A publication of the agent anywhere other than the private bucket, through the platform's API.
- A release build on a Mac: notarization and Trusted Signing each need their own system, and Windows and Linux are only built at home.
- A change to `docs/monorepo.md` without changing the dashboard in the same pass, or the reverse.
