---
name: release
description: "Ship a Pupitre version — `scripts/release.sh` on the owner's Mac: next version, changelog entry drafted by `claude -p` and reviewed, commit and `vX.Y.Z` tag; then `release.yml` on GitHub: agent and app built on the three systems, macOS notarization, Ed25519 signature of all artifacts, publication to the R2 buckets, declaration to the platform as `stable`, verification from the outside, then the `staging` → `main` pull request opened and merged by the same run — which deploys the site and the console; `promote.yml` to roll back, app ↔ agent compatibility sheet. Use when the owner asks for a release, a fix to publish, or when the release pipeline is touched. Says clearly what does not exist yet."
---

# Shipping a version

A release delivers the desktop app (macOS, Windows, Linux) and the `pupitred` agent (`linux/amd64`, `linux/arm64`) on the same tag `vX.Y.Z`, because the protocol ties them together and the compatibility sheet is read with their two numbers.

The owner's Mac writes the version and notes and places the tag through `scripts/release.sh`, with no secret. The tag makes `.github/workflows/release.yml` build, publish and verify, then open and merge the `staging` → `main` pull request. The release is made from `staging` and ships straight to `stable` on production (`app.pupitre.studio`): there is no online staging. The push to `main` deploys the site and the console. See [`docs/monorepo.md`](../../../docs/monorepo.md#branches).

## Files

| File | Role |
| --- | --- |
| `scripts/release.sh` | the Mac's part: `next`, `resolve`, `notes` (stops so the notes are read), then `check` and `ship` when run again |
| `scripts/release/` | the pipeline: each step is `bun scripts/release/index.ts <step>` (`next`, `resolve`, `notes`, `check`, `ship`, `agent build\|publish\|smoke`, `desktop`, `app publish`, `verify`, `github-release`, `merge`, `promote`, `secrets`), idempotent, driven by the environment, with `--dry-run`; R2 over S3 is the only bus, with a key limited to the two buckets |
| `scripts/release/release.env.tpl` | 1Password references and public values; `release secrets` turns it into the repository's secrets |
| `.github/workflows/{release,promote,ci}.yml` · `.github/actions/rust` | the runners' part on the tag; the rollback; the CI `release.yml` calls first |
| `apps/desktop-rs/Cargo.toml` | the app's version, `[workspace.package]`, which `next` writes (and `Cargo.lock` through `cargo update --workspace --offline`) |
| `apps/desktop-rs/packaging/` | `macos/package.sh`, `linux/package.sh`, `windows/package.ps1` + `pupitre.iss`; `PUPITRE_PACKAGE_DIR` and `CARGO_TARGET_DIR` say where |
| `packages/shared/src/releases` | `release.json`'s schema, `AGENT_RELEASE_PUBLIC_KEY`, the signed message, `artefacts.ts` (artifact files and their bucket keys); exported to `apps/desktop-rs/contract/app.json` |
| `apps/agent-rs/package.json` · `crates/release` | `release` script (both musl targets, `PUPITRE_VERSION`, public key derived from the private one, signature); `keygen`, `public-key`, `sign`, never linked into `pupitred` |
| `packages/shared/src/compat` | the app ↔ agent compatibility sheet |
| `packages/api/src/lib/releases/publish-token.ts` | the token the pipeline presents, and its two-value rotation |
| `apps/site/src/content/changelog/{en,fr}/` | one entry per version and language: the only source of the release notes |
| `scripts/release-notes.ts` | `--check` that a version is covered everywhere, otherwise writes the English body |
| `docs/deploy.md` · `docs/contracts/platform-api.md` | end-to-end deployment and the Worker's secrets; `/admin/releases`, `/admin/app-releases`, `/releases/app` |

## What is still missing

- Windows signing: the Azure Trusted Signing account does not exist. While the three `AZURE_SIGNING_*` variables and three `AZURE_*` secrets are missing, a `stable` release would refuse to build Windows; `release.yml`'s `desktop` job sets `PUPITRE_ALLOW_UNSIGNED_WINDOWS: "1"` so Windows ships unsigned (SmartScreen warns), macOS stays enforced. See `docs/tasks/windows-signing.md`.
- `main`'s branch protection: refused by GitHub Free while the organization repository is private, to be set the day it becomes public. What holds instead: the local hooks, `release.yml`'s `ci` job on which every build depends, and `merge` which refuses without a green CI on the head commit. A pull request merged by hand is held by nothing.

## Versioning

- Semver `vX.Y.Z`: `Z` a fix, `Y` a feature, `X` when the protocol removes or renames a field. The version is that of `apps/desktop-rs/Cargo.toml`; `check` refuses if the changelog does not cover it in both languages; the agent gets it at build time through `PUPITRE_VERSION`.
- The contract's `protocol` integer is independent of the version and changes only when a field is removed or renamed, or when a version can no longer drive the other. Then add a line to `packages/shared/src/compat` (protocol, first app version, first agent version) and run `bun run contracts:export`, committed before the second pass. The release shipping it is tagged `--major`, otherwise the sheet designates a version that does not exist.
- A version that changes the shape of a file placed on a machine carries its migration in the matching registry before the tag (`config-migrations` skill). The configuration revision has its own counter, independent of the version and `protocol`.
- The tag is annotated, placed by `ship` last, never rewritten; a fix ships on a new tag. The release notes are the changelog entry (read by `app publish`, stored in `AppRelease`, used as the pull request body), not the tag annotation. A release counts as out when its tag is on `origin`; one stopped before (e.g. `ship`'s push refused) is resumed by rerunning `scripts/release.sh`: `next` keeps the version tagged on `HEAD`, `ship` only pushes.

## Procedure

```bash
scripts/release.sh   # a fix; --minor for a feature, --major for the protocol, --version=X.Y.Z to name it
```

Run it twice. Before: `staging` up to date and clean, `bun run lint`, `check:types`, `test`, `build` green, the candidate tried locally by the owner (dev app on the dev console, agent on their VPS), `claude` in the PATH, repository secrets up to date (`bun scripts/release/index.ts secrets` after a rotation). What the tag pushes is what lands on `main`: nothing unfinished on `staging`.

- The shell must reach GitHub over SSH (`ssh -T git@github.com`): `ship` pushes `staging` then the tag, and without a usable key the pre-push hook runs its whole suite and the push fails after it. Nothing is lost, a rerun only pushes.
- A `bun test` invocation that can see a Rust workspace carries `--path-ignore-patterns='**/target/**'`, as the root script does.
- What only a packaged app meets (bundle identifier, data folder, keychain service, the first-launch import) is tried before the tag from an installed bundle: `bun --cwd=apps/desktop-rs run package:macos`, under `PUPITRE_BUNDLE_ID=dev.pupitre.app.trial` (own folder, keychain service, lock and socket, no `pupitre://` registration).

First pass: `next`, `resolve`, then `notes`: `claude -p` reads the commits since the last tag, opens the diff when a message does not say the customer effect, writes `apps/site/src/content/changelog/{en,fr}/X-Y-Z.mdx`, and the script stops. The owner reads for:

- what changes for the customer, in their words: `refactor(api): extract the serializer` yields no line, `fix(desktop): the installation no longer loses its terminal` yields one;
- one heading per surface when enough (app, agent, platform), then known limitations;
- the same content in both languages (French not a literal translation, but saying nothing the English omits);
- nothing invented.

The English body is the release note stored in `AppRelease.notes`, shown on the console's download page and in the app. `notes --again` rewrites it.

Second pass, without a flag: `check` then `ship` (commit `chore(release): vX.Y.Z`, annotated tag, push of `staging` and the tag). `next` refuses a `--version=` not above the last tag. The tag starts `release.yml`; follow it with `gh run watch`. Jobs:

| Step | Does |
| --- | --- |
| `ci` | `ci.yml` on the tagged commit; red, nothing else leaves |
| `agent build` | refuses a private key whose public half is not `AGENT_RELEASE_PUBLIC_KEY`; builds and signs; tests the binary (`version`, `hello`) on each architecture, arm64 on an arm64 runner, never under emulation; resumed from the bucket if the version is already there, because the platform holds the checksums of the first declaration |
| `agent publish` | `agent/<version>/` of the private bucket, then `POST /admin/releases` |
| `desktop` | per system on `macos-15`, `windows-2025`, `ubuntu-22.04`; in `stable` a missing signing value stops the job before the build; installers and update archives passed as the run artifact `app-<version>-<system>`, kept a day |
| `app publish` | each file signed with the release key, files and `.sig` on the public bucket, `POST /admin/app-releases` per installer (sending its bucket key, never an address), `release.json` under `app/<version>/` then `app/<channel>/` |
| `verify` | from the outside: the platform describes the version, every file is served whole, the channel's `release.json` names the version and offers each system an update the release key vouches for |
| `github-release` | after `verify`: titled by the changelog entry, English body plus a table linking installers on `dl.pupitre.studio`, no file attached; `--latest` in `stable`, `--prerelease` otherwise; an existing release is edited |
| `merge` | the `staging` → `main` pull request (body = English entry); waits up to five minutes for `CI / Quality` (or `Quality`) on its head commit and refuses if it failed, is late or missing (which happens if `staging` moved after the tag); merges with a merge commit (`gh pr merge --merge --match-head-commit`). Done with `GITHUB_TOKEN`, so it starts no workflow, and the pull request's own run expires as a red cross without a job: it is not the CI |

Rerunning: *Re-run failed jobs* is safe (what is in the bucket is rewritten identically, what is declared answers 200). After a day the app artifacts are gone, so rerunning `publish` needs the `desktop` jobs rerun with it. A `merge` that refuses for lack of a check means commits arrived after the tag: the version is published but `main` waits; check the open pull request by hand (approve its pending run, or open a new one from the owner's account) and merge with a merge commit once green. Republish without a new tag: `gh workflow run release.yml --ref vX.Y.Z`. The `merge` job requires the repository to allow GitHub Actions to open pull requests (`docs/deploy.md`, step 8).

## The release key

One Ed25519 pair signs the agent and the app's artifacts, stable over time. The public half is `AGENT_RELEASE_PUBLIC_KEY` in `packages/shared/src/releases`, exported to `apps/desktop-rs/contract/app.json` (the app reads it as `contract::schema::RELEASE_PUBLIC_KEY` for the agent it delivers; its updater takes `PUPITRE_RELEASE_PUBLIC_KEY` at build time). The binaries do not hard-code it: `apps/agent-rs/package.json` derives it from the private half, and `desktop` passes the contract's value.

The owner creates the pair outside any agent session, so the private half crosses no transcript or file: `bun --cwd=apps/agent-rs run release:keygen` prints `public <base64>` and `private <base64>` to standard output only. The private half goes to the release's 1Password note, field `PUPITRE_RELEASE_PRIVATE_KEY` (`release secrets` copies it as a repository secret), never to a file; the public half goes into `AGENT_RELEASE_PUBLIC_KEY`, then `bun run contracts:export`. Changing the pair repudiates everything published before and makes every update refuse without a useful message; if it must change, the app must know the old and the new one while the fleet updates.

## Verifying a release

- macOS: `spctl --assess --type open --context context:primary-signature <the downloaded .dmg>` on the file. Never mount a release `.dmg` on the owner's Mac: LaunchServices registers the mounted app for `pupitre://` and links then open it instead of the installed one. Opening the `.dmg` and launching without a Gatekeeper warning is a blank-Mac check.
- Windows: SmartScreen does not block the signed installer (it warns while Windows ships unsigned).
- Agent: `GET /api/v1/releases/agent/X.Y.Z` answers 401 without a token, a signed redirect with one.
- App: `GET /api/v1/releases/app/latest` names the four installers; `GET /api/v1/releases/app/X.Y.Z/macos/arm64` redirects to the universal `.dmg`; `curl -s https://dl.pupitre.studio/app/stable/release.json` names the version.
- On a reinstalled VPS the app installs the version's agent and `hello` returns `agent_version: "X.Y.Z"`; the previous app offers and installs the new one; `main` carries the `release: vX.Y.Z` merge commit and `pupitre.studio` lists the version.

## Rolling back

```bash
gh workflow run promote.yml -f version=X.Y.Z -f channel=stable   # -f only=agent|app for one half
```

`promote` changes the agent's channel (`POST /admin/releases/:version/promote`) and the app's (`POST /admin/app-releases/:version/promote`), then copies the version's feeds under `app/stable/` (`release.json` for 3.x, the three `latest*.yml` for 2.x). Nothing is rebuilt or re-signed.

- Agents already updated stay on the new version until a more recent one is published; the agent does not downgrade without an explicit owner gesture. `-f version=2.7.0 -f only=agent` gives new installs the Go agent, which the Rust app drives.
- No app goes back down: an updated app waits for the fixed version.
- Only a version still in both buckets can be promoted; deleting old ones by hand breaks the download links of their GitHub releases.

## What a release does not do

- A squash or rebase on the `staging` → `main` pull request: the version's tag would leave the history.
- A release for a change touching neither the app nor the agent: the console, site and mails go through a `staging` → `main` pull request merged with a merge commit, and Cloudflare Builds rebuilds the Workers.
- A second build of the same number.
- A publication of the agent anywhere other than the private bucket, through the platform's API.
- A release build on a Mac: notarization and Trusted Signing each need their own system.
- A change to `docs/monorepo.md` without the matching dashboard change in the same pass, or the reverse.
