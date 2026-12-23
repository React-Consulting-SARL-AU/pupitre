# 0024 — The agent in Rust

Date: 2026-11-27 · Status: accepted · Replaces [0003](./0003-compiled-go-agent.md) from 3.0.0 · `apps/agent` left the repository after 3.0.2, as the last consequence below announced: its source is under the tags `v2.7.0` and `v3.0.2`, and its contract folder, recorded test data and probe script now live in `apps/agent-rs`

**The decision.** From 3.0.0 `pupitred` is built from `apps/agent-rs`, a Rust workspace, instead of `apps/agent` in Go. What 0003 decided holds: one static binary per architecture, `linux/amd64` and `linux/arm64`, nothing readable left on the server, a JSON protocol over SSH, tmux as the session manager. Only the language changes.

**A drop-in, byte for byte.** The Rust binary is a replacement, not a new agent:

- The same protocol, `protocol: 3`, answer for answer: `version`, `version --json`, `help`, `hello` and every command, valid or refused, compared byte for byte with Go 2.7.0 on the same machine; only timestamps differ.
- The same files on disk: after the same install and `harden`, the whole root file system of a Go server and a Rust server is identical apart from random values (gate secret, certificates, lock files).
- The same configuration registry: the ten migrations under the same numbers, none added. An update from Go reinstalls nothing and migrates nothing.
- The same release chain: `release keygen | public-key | sign` with the same key, the same `publications.json` and `release.json`, the same names `pupitred-linux-<arch>`. A Go 2.7 agent updates to the Rust binary through an ordinary `agent.upgrade`, checks it with its `hello`, and rolls itself back if that fails; a Rust agent goes back to Go 2.7 the same way with `allow_downgrade`.
- Built with musl and linked by `rust-lld`, statically: 9.4 MB on amd64 and 7.9 MB on arm64, against 14.2 and 13.1 for Go.

**Two divergences, on purpose.** Both concern processes a project starts and that leave its tmux window: a Gradle daemon and the JVM it forks, which Go counted nowhere.

1. **Detached processes are attributed.** A process of the projects user whose ancestry reaches no pane is attributed by the `PUPITRE_PROJECT` and `PUPITRE_PROCESS` it inherited, read from `/proc/<pid>/environ`, nearest marked ancestor first, at most 32 reads per table, cached by pid and start time. One that carries `_PUPITRE_ENV_KEYS` was started by hand from a terminal and is never adopted. Its memory counts in `ram_mb`, its ports in the port checks and `held_by`, and it is listed in `processes.list`. Nothing is added to the contract: these fields already existed.
2. **Stopping a project also ends them.** `project.down`, the stop half of `project.restart`, and a process removed by `project.update` or `project.remove` capture the window's detached processes before and after closing it, send them SIGTERM, wait two seconds if anything was signalled, then SIGKILL what remains. Each signal is re-checked against a fresh `ps` — same pid, same user, same start time — goes through a pidfd, and never reaches PID 1, tmux, sshd, a shell, `pupitred` or an ancestor of the agent. The journal names each signal. (Extended since: the window's own tree is waited for in the same way, and a detached shell of the project is stopped too, since one that restarts its server in a loop kept the port — [a stop frees the ports](../contracts/agent-protocol.md#a-stop-frees-the-ports).)

**Known differences.** Error texts that come from a library (JSON, gzip, HTTP) are worded differently; HTTP is 1.1 only; the gate's listen backlog is 128 where Go's was the system's; the gate no longer adds a sniffed `Content-Type` the upstream did not send.

**Why.** One language for the app and the agent since [0023](./0023-desktop-app-in-rust-on-gpui.md), a binary a third smaller, and memory and ports counted for what a project really runs.

**Consequences.**
- `bun run build:agent` builds the Rust binaries; the release builds, signs and publishes them under the names Go used, and the platform serves them unchanged.
- An Electron 2.x app drives a Rust agent, and the Rust app a Go 2.x agent: the protocol and the compatibility sheet do not move, and no new generation is opened.
- Rolling back the agent alone is `promote.yml` with `only: agent`: servers that already updated keep the Rust binary until a newer version or an explicit downgrade, new installs get Go 2.7.
- `apps/agent` leaves the repository once nothing reads from it: its contract folder, test data and probe script are still sources for the Rust workspaces today.
