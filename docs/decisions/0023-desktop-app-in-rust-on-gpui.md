# 0023 — The desktop app in Rust, on GPUI

Date: 2026-11-27 · Status: accepted · Replaces the Electron app of `apps/desktop` from 3.0.0 · `apps/desktop` left the repository after 3.0.2, as the last consequence below announced: its source is under the tags `v2.7.0` and `v3.0.2`, and what the Rust workspaces still read from it now lives in them

**The problem.** The app is Electron 44 and React 19: a Chromium per window, a second Node runtime in the main process, an installer of more than a hundred megabytes, and a background mode that still costs about 65 MB of memory. Everything the app does that matters — the system `ssh`, tmux in control mode, the agent's JSON protocol, the keychain — goes through the main process anyway; the renderer only draws.

**The decision.** From 3.0.0 the app is `apps/desktop-rs`, a native Rust program, with the same screens, the same words, the same files and the same protocol as the Electron app it replaces.

- **Drawing.** Raw GPUI from the `gpui-pre` snapshot (`=0.3.14`), the framework Zed's editor is drawn with, published apart from Zed. `gpui-base` (`=0.11.0`) brings the behaviours and nothing else: focus, keyboard, text input, menus, scroll, unstyled. Every styled primitive is ours, in `crates/ui`, on the `packages/design` tokens its `build.rs` reads, so no colour or size is copied by hand.
- **The rest is ours too.** `crates/contract` generates the protocol's types from the agent's `schema.json`; `crates/agent-client` holds the five channels; `crates/terminal` speaks to tmux in control mode; `crates/data` keeps the app's files in the Electron shapes and revisions; `crates/updater` updates the app; `crates/system` and `crates/integration` hold the tray, the menus, notifications, login item and single instance.
- **Its own update.** A signed feed, `app/<channel>/release.json` on the public bucket, typed in `packages/shared/src/releases`: one build per system and chip, each with its address, size, sha256 and the release key's Ed25519 signature over `pupitre-app\n<version>\n<system>\n<chip>\n<sha256>\n`. The app replaces itself with a `.app.tar.gz` on macOS (one universal bundle), the AppImage on Linux and the Inno Setup installer on Windows; a `.deb` belongs to apt and never updates itself. Nothing installs without the signature; on macOS and Linux, a version that fails to start is rolled back at the next launch.
- **Same identity.** The bundle id stays `dev.pupitre.app` and the URL scheme `pupitre://`.

**No automatic update from Electron.** A Pupitre 2 app never updates itself to Pupitre 3: the 3.0 release writes no `latest*.yml`, and the Electron feeds keep naming the last 2.x. The user downloads Pupitre 3 and installs it. At its first launch, the app finds the Electron data folder beside its own, lists what it can take — servers, preferences, forwards, transfers, connections, access keys, SSH keys and host pins, the window's remembered state — and takes it only on the user's yes, after the system's keychain prompt for Electron's `safeStorage` key; declining is remembered. The Electron folder is read, never written. The secrets Electron kept sealed in files become one keychain item each.

Why: an Electron update would have had to install another program, with another updater, another installer on Windows and another data folder, in one unattended step with nothing to go back to. Reinstalling is one gesture the user sees, and the import makes it cheap.

**The October attempt.** A first Rust app was written in October 2026 on GPUI Kit 0.8, a styled component kit for GPUI, about 200,000 lines. It was abandoned on 2026-11-10: its design did not hold on GPUI, and fighting the kit's styles cost more than it gave. It was never committed and nothing of it is reused. This one starts from raw GPUI and unstyled behaviours, with the styled layer written for this product, and is judged on scrolling and interaction in the running app, not on tests alone.

**Rejected.**
- *Keeping Electron*: the reasons above do not go away with time.
- *A web view (Tauri, Wry)*: it keeps a renderer, a bridge and the React code, for a system web view that differs on each system.
- *GPUI Kit again*: the October attempt.
- *Velopack or Sparkle for the update*: a second signing and feed format beside the release key every artefact already carries, and one more tool on each runner.

**Consequences.**
- The app's version is its Cargo workspace's, `apps/desktop-rs/Cargo.toml`; `scripts/release` writes it there. `apps/desktop/package.json` stays at the last 2.x.
- The release builds the app from `apps/desktop-rs/packaging/` on the three runners, Linux on Ubuntu 22.04 for the glibc the download page promises.
- The CI compiles and tests the app on macOS, Linux and Windows.
- Electron users stay on 2.x until they reinstall; the download page tells them so.
- `apps/desktop` leaves the repository once nothing in the Rust workspaces reads from it any more: its probe script, icons, test transcripts and i18n catalogue are still sources today.
