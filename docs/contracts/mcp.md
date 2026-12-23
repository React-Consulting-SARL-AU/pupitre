# The MCP server on the VPS

An AI agent that works on the customer's server — Claude Code, Codex — drives the projects and services through Pupitre instead of the shell. `pupitred mcp` is that door: a [Model Context Protocol](https://modelcontextprotocol.io) server over stdio, launched by the AI agent itself, as `dev`.

It is a subcommand of the signed binary, not a script, and it opens no port: the AI agent writes JSON-RPC on its standard input and reads the answers on its standard output, one message per line. Nothing on the server listens for it.

## What it reaches, and what it does not

`pupitred mcp` asks the agent exactly as `dev` does from a terminal (`pupitred dev`): through `sudo -n pupitred serve`, the **limited session** of [decision 0015](../decisions/0015-sudo-by-password.md). Every tool maps to a command of `LimitedCommands`; a test fails if one ever reaches a command that `requiresPrivilege` designates. The privileged session would ask the sudo password on a terminal this process does not have, and an AI agent running unattended as `dev` is precisely what that password keeps out. Installing, configuring, revealing a secret, opening a project to the web, dumping, importing or deleting a database stay the owner's gestures, in the app; querying one is not, unless the owner turned it off.

A machine the agent cannot be reached on — no sudo, a licence refused — still starts the server: each tool then answers with the agent's refusal and its `fix`, where the model reads it.

## The tools

The names, the arguments and the descriptions are the contract the model reads; they are in English, like the protocol. Arguments are closed: an unknown key is refused.

| Tool | Arguments | Commands | Result |
| --- | --- | --- | --- |
| `status` | — | `status` | the agent's answer, as JSON text |
| `project_list` | — | `project.list` | the agent's answer, as JSON text |
| `project_start` | `project`, `process?`, `wait_seconds?` | `project.up`, then `project.list` once a second | `{ project, state, processes[{ id, state, port?, url? }], logs? }` |
| `project_restart` | `project`, `process?`, `wait_seconds?` | `project.restart`, then the same | the same |
| `project_stop` | `project`, `process?` | `project.down` | the agent's answer |
| `project_logs` | `project`, `process?`, `lines?` | `project.list`, `project.logs` per process | each process's lines under a `── project/process · state` header |
| `project_pull` | `project`, `restart?`, `wait_seconds?` | `project.list`, `project.pull`, `project.git_status`, then `project.restart` per process that was not stopped and the wait of `project_start` | `{ pulled, branch?, commit?, dirty?, restarted[], project, state, processes[…], logs? }` |
| `project_git_status` | `project` | `project.git_status` | the agent's answer |
| `service_start`, `service_stop`, `service_restart` | `service` | `service.start`, `service.stop`, `service.restart` | the agent's answer |
| `service_logs` | `service`, `lines?` | `service.logs` | the journal's lines |
| `port_list` | — | `status` | every reserved port, by number: `{ ports: [{ port, last_port?, project?, process?, route?, service?, name?, state, addresses?, held_by?, shares_with? }], next_free?: { port, last_port } }` |
| `db_list` | `engine` | `db.list` | the agent's answer, as JSON text; refused while the engine's `ai_access` is off |
| `db_query` | `engine`, `database?`, `query` | `db.query` | what the engine's client printed; `isError` when it refused the statement |
| `doctor` | — | `doctor` | the agent's answer |

- **Waiting.** A start or a restart waits until no targeted process is `starting` any more, at most `wait_seconds` — 45 by default, under the 60 seconds Codex gives a tool call, 300 at most, 0 to return at once. A process that ends `failed` comes back with the last 40 lines of its log. A process still `starting` at the limit — a JVM, a Gradle build — comes back with a `note` that tells the model to call `project_start` again, which never restarts a process starting or online: it only waits once more. `project: "all"` starts every project and returns at once.
- **Pulling.** `project_pull` is the step after a push from a clone on another computer: `git pull --rebase --autostash` in the project's folder, through the agent's `project.pull` and under its install lock, then a restart of the processes that were not `stopped` — a `failed` one included, since a fix is what was just pulled — and the same wait. `restart: false` only pulls. A refused pull restarts nothing.
- **Logs.** 200 lines per process by default, 2000 at most. A process under tmux believes it writes to a terminal, so Gradle, npm or cargo redraw their progress in place and the log holds every frame. Every line the model reads — `project_logs`, the tail of a failed process — is the last frame a screen would show: colours and titles dropped, cursor moves and erasures applied (`internal/mcp/screen.go`), blank runs read as one empty line.
- **Instructions.** `initialize` answers with the fixed text, followed by the machine's projects read once at the session's start: name, folder, repository, branch, and each process's host, port, public address and whether that address asks for the access key. A model working in a clone on the laptop learns that its code runs there, and that a mobile app cannot reach an address behind the gate. No state is written there — it would be stale by the first call. Past 30 projects the rest is a count; an agent that does not answer leaves the fixed text.
- **Databases.** `db_query` is what spares the owner a password pasted for an agent: SQL on `postgres` and `mysql` (MySQL or MariaDB), a mongosh script on `mongodb` — signed in by a first `--eval`, so the script's errors name its own lines —, commands one per line on `redis`, whose `database` is an index from 0 to 15, played by the engine's own client as `dev` with the application account (Redis's default user), on the loopback. The answer is the client's text as a terminal would show it, the statements in order up to the first error — Redis answers each command, and one `(error)` reply fails the query —, a line saying so when nothing printed, cut at 64 kB with a line telling the model to narrow the query; a statement still running after 45 seconds is cancelled by PostgreSQL itself, and every client is killed five seconds later. Each database module carries `ai_access`, on by default since the server's databases are development ones: turned off in the app, the agent refuses with `access_refused` and a `fix` that names the setting. It is a choice of the owner, not a wall: the client runs as `dev`, whose processes already reach these databases with the same account.
- **Pages.** `pupitred mcp` shows none: since 2.2.1 the `screenshot` tool is gone ([decision 0021](../decisions/0021-browser-mcp.md)), and the instructions send the model to the `playwright` server below.
- **Errors.** A refusal of the agent is the tool's result, with `isError` and the text `message` then `fix`. Only a call that is not JSON-RPC, names no known method or names no known tool is a protocol error.

## The session

- Protocol versions: `2025-11-25`, `2025-06-18`, `2025-03-26`, `2024-11-05`. A client asking for one of them gets it back; any other gets the newest.
- Methods: `initialize`, `ping`, `tools/list`, `tools/call`. Notifications are read and never answered. The server declares `tools` without `listChanged`: the list is fixed for the life of the binary.
- A message never exceeds four mebibytes, the agent protocol's own ceiling.
- The language is the shell's (`LANG`), as for `pupitred dev`: the agent's refusals come back in French or English; the tools' descriptions stay in English.

## Who declares it

The AI agent modules do, with the client's own CLI, so the client's file stays the client's and its format moves with its releases:

| Module | Command, run as `dev` | File the CLI writes |
| --- | --- | --- |
| `ai.claude` | `claude mcp add --scope user pupitre -- /usr/local/bin/pupitred mcp` | `~/.claude.json`, `mcpServers.pupitre` |
| `ai.codex` | `codex mcp add pupitre -- /usr/local/bin/pupitred mcp` | `~/.codex/config.toml`, `[mcp_servers.pupitre]` |

For Claude Code, the step `allow-mcp-tools` then adds the rule `mcp__pupitre` to `permissions.allow` of `~/.claude/settings.json`, so the tools run without a prompt: they only reach the limited session, which already refuses what needs the owner. Every other key of that file is written back as read, a file that does not parse is refused rather than replaced, and the uninstall takes only that rule out (`disallow-mcp-tools`). Codex keeps no such list.

The step `register-mcp` reads the file first and does nothing when `pupitre` already runs `/usr/local/bin/pupitred mcp`; an entry under that name that runs anything else is removed, then added again. The module reads as configured only once the server is declared. Its uninstall removes the entry before the CLI; the rest of the file is the client's.

## The browser: Playwright MCP

([Decision 0021](../decisions/0021-browser-mcp.md).) When a browser is on the machine — the one `ai.browser` installs —, the same clients are given a second server, **`playwright`**: Microsoft's Playwright MCP, which the AI agent drives itself to open a page, sign in, click, fill, read the console and take a screenshot.

- **Install** (`install-browser-mcp`): mise's npm backend, `npm:@playwright/mcp` at the agent's pinned `PLAYWRIGHT_VERSION` (0.0.83), behind the `~/.local/share/mise/shims/playwright-mcp` shim. Nothing else is downloaded: the browser is the machine's.
- **Declare** (`register-browser-mcp`), with the client's CLI as above: `<shim> --headless --isolated --no-sandbox --executable-path <browser> --output-dir ~/.cache/playwright-mcp`. `<browser>` is the first of Google Chrome, Chrome for Testing's headless shell (arm64) and Chromium found on the machine. The profile stays in memory; a screenshot without a name lands in the output folder, never in the project's repository.
- **Allow** (`allow-browser-tools`): Claude Code's `permissions.allow` gains `mcp__playwright`, so the browser runs without a prompt; `disallow-browser-tools` takes it out.
- **Follow the browser.** `ai.browser`'s Configure lays the server into every installed client; its Uninstall removes the browser, takes `playwright` out of every client (`unregister-browser-mcp`) and removes the tool (`remove-browser-mcp`). A client configured while a browser is present lays it too, and its uninstall takes it out with `pupitre`. A client reads as configured only when its `playwright` entry matches the machine — present with the pinned version and the browser found, absent without a browser —, and `ai.browser` only when every installed client agrees: the daemon's refresh below settles a server left halfway.

## Carrying an installed server forward

The server reaches a machine already installed without a reinstallation:

1. The app updates the agent, then migrates its configuration ([the order of an update](./config-migrations.md#the-order-of-an-update)).
2. When the configuration is current, it runs `upgrade` on the installed `ai.*` modules by itself. Their `Upgrade` replays `Configure`: the machine context and the skills are rewritten to today's text, the retired skills are removed (`retire-skills`), and the MCP server is declared (`register-mcp`).
3. On `ai.browser`, the same `upgrade` retires what the screenshot gallery left before 2.1.0 — its `pupitre-shots` service, `/etc/pupitre/shots.env` and the exposure's route with it, the `shot` link — and keeps `~/shots`, which holds the customer's captures. Migration 9 of the agent's registry drops the `subdomain` field from `install.json`.

**The daemon catches up whatever the route.** An agent replaced by an app older than this step, by `binary install`, or an app whose snapshot was not ready, leaves the modules behind, and the snapshot still reads them `configured`: that flag only says no question waits. So `pupitred daemon`, at each start and once its configuration is current, runs `Configure` — never the CLI's upgrade — on the installed modules that only lay what the binary ships (`modules.Refreshed`: `ai.claude`, `ai.codex`, `ai.copilot`, `ai.cursor`, `ai.gemini`, `ai.opencode`, `ai.browser`) and whose `Check` finds them behind, deferred ones excepted. A current machine runs nothing and keeps its last report; a refusal (lock held, licence, migration owed) goes to the journal, and the next start tries again. `ai.hermes` and `ai.openclaw` are left out: their `Configure` writes the providers and drives a service, which only a gesture of the owner replays.

## On the laptop

([Decision 0022](../decisions/0022-local-agents-through-mcp.md).) The switch Réglages › Agents IA declares two kinds of servers to the AI agents installed on the owner's computer. The names, the arguments and the texts are typed in `packages/shared/src/desktop-mcp`.

| Entry | Command | Reaches |
| --- | --- | --- |
| `pupitre-<ssh name>`, one per machine | `ssh -F ~/.pupitre/<folder>/ssh/config -o BatchMode=yes <alias> /usr/local/bin/pupitred mcp` (a host of the user's own `~/.ssh/config`: no `-F`) | this page's server, on that machine, app closed or not |
| `pupitre` | `nc -U <socket>`, the socket `mcp.sock` in the shorter of `~/.pupitre/<folder>` and the data folder | the app, while it is open and the switch is on |

The machine name is the server's SSH name prefixed by `pupitre-` (an alias `pupitre-<id>` stays as it is); any character a client refuses becomes `-`.

**The app's tools.** Same session as above (versions, methods, one message per line, closed arguments, a refusal is the tool's result). Every tool but `servers` and `forward_list` takes `server`, the id `servers` lists.

| Tool | Arguments | Runs |
| --- | --- | --- |
| `servers` | — | the app's server list: `{ id, name, entry }`, `entry` the machine's server above |
| `catalog` | `server` | `catalog`, each installed module carrying its `values` from `module.config`, secrets left out |
| `project_list` | `server` | `project.list` |
| `project_detect` | `server`, `repo` + `branch?` or `dir` | `project.detect` |
| `module_install` | `server`, `modules`, `config?`: a field left out of an installed module keeps its current value | `install.check`, then — allowed — the app's install flow |
| `module_uninstall` | `server`, `modules` | — allowed — `uninstall` |
| `project_add` | `server`, `project` (the params of `project.add`; `processes: []` declares a project that starts nothing) | — allowed — `project.add` |
| `project_update` | `server`, `name`, `patch` (`processes: []` leaves a project that starts nothing) | — allowed — `project.update` |
| `project_remove` | `server`, `name` | — allowed — `project.remove` |
| `port_list` | `server` | `status`, in the shape of the server's own `port_list` |
| `db_list` | `server`, `engine` | `db.list` |
| `db_export` | `server`, `engine`, `name` | `db.list` — allowed — `db.dump`: `{ path, size_bytes }`, the file on the server |
| `db_drop` | `server`, `engine`, `name` | `db.list` — allowed — `db.drop`: `{ dropped }` |
| `server_reboot` | `server` | — allowed — `reboot`. Answers once the server accepted, its text saying the server comes back by itself; the app shows its [restarting screen](../desktop.md#a-restart-we-asked-for) meanwhile |
| `forward_list` | — | the forwards this computer holds: `{ address, local_port, remote_port, server, server_name, label, kept, reconnecting? }` |
| `forward_open` | `server`, `port`, `local_port?`, `keep?` | the app's `ssh -L`, then a wait until the local port answers: `{ address, local_port, remote_port, server, kept }` |
| `forward_close` | `server`, `port` | closes every forward to that port of that server, kept ones included |

- **Databases.** `db_export` and `db_drop` read `db.list` before the owner is asked: a name the engine does not hold is refused at once, and the dialog names the database, its engine, the server, its size and its tables. All three follow the engine's `ai_access`: off, they are refused, without a dialog. The server's own tools only list and query, since a deletion goes through the privileged session. An agent that does not answer `db.list` is refused with the update to make.
- **Ports.** `port_list` answers what the app's Ports page shows (`contract::ports`): the spans the projects and services reserve, and the first free one from 3000 on. A project's process whose port another one listens on carries `held_by`; two reservations that overlap name each other in `shares_with`.
- **Forwards.** A server's ports stay on its loopback; `forward_open` brings one to this computer for an app, a simulator or a browser that calls `localhost:<port>`. Without `local_port` it takes the server's own number when it is free here, otherwise the one it took last time or a free one; an imposed `local_port` that something holds here is refused. `keep` writes it among the kept forwards ([desktop](../desktop.md#what-remains-when-the-app-closes)): it comes back with every window and after every drop. The forward is named after the project process that listens on that port. A forward that does not listen within 8 s is closed — unless kept, which keeps trying — and the refusal sends the model to the machine's own `status`. These three tools change only this computer and open nothing to the internet: they run at once, without the owner's dialog (`LOCAL_TOOLS`).
- **Allowed** means the app's own dialog, drawn over whatever page shows — a window brought back from the tray when there is none —, answered *Autoriser*: its title names the gesture, its object and the machine (« Modifier le projet shop sur atelier ? »), its body what the change does — for `project_update`, only what differs from the project as `project.list` reads it (a folder that moves and the restart it brings, another repository, a command that changes and its restart, an address added or gone, a prefix or suffix and every address it renames, addresses opened to anyone, an install command dropped from the patch), for `module_install` the catalogue's names and the values sent. *Refuser*, five minutes without an answer, or the test harness return a refusal that tells the model to ask the owner.
- **Unattended.** Réglages › Agents IA › *Appliquer leurs modifications sans me demander* (`preferences.json` `localAgentsUnattended`, off by default) runs the changes without the dialog. Secrets, the usage guard and the closed arguments still apply.
- **Secrets.** A `config` that names a field the catalogue marks `secret` is refused before anything is asked, the field named, never its value. The app's vault fills secrets.
- **Refusals.** An agent's refusal comes back as `code: message` then its `fix`; the app's own refusals are worded from its English dictionary.
- **Usage right.** Changes pass the account's usage guard, as the screens do; reads do not.

**Declaring.** Claude Code: `claude mcp add --scope user <name> -- <command> <args>` and `claude mcp remove --scope user <name>`, the current entries read from `~/.claude.json` `mcpServers`. Codex: `codex mcp add` / `remove`, the current entries read from `codex mcp list --json`. Claude Desktop: `claude_desktop_config.json`, only `mcpServers.pupitre*` written, every other key kept, a file that does not parse refused. An entry whose command or arguments changed is removed then added. The clients are looked for in `~/.local/bin`, `~/.claude/local`, `~/.bun/bin`, `~/.npm-global/bin`, `/opt/homebrew/bin`, `/usr/local/bin` then `PATH`; one not found is skipped and reported. Nothing is added to a client's permissions. The settings page reads every client back rather than trusting what it asked: each shows the `pupitre*` entries it holds. Windows, and a system without `nc`, are not offered the switch.
