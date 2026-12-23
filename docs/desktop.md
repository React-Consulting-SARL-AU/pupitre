# The desktop app, from the inside

What `apps/desktop-rs` does and why. The one-line rules are in [`apps/desktop-rs/CLAUDE.md`](../apps/desktop-rs/CLAUDE.md); this document holds the walkthroughs they summarize. The protocol is in [`contracts/agent-protocol.md`](./contracts/agent-protocol.md), the migrations in [`contracts/config-migrations.md`](./contracts/config-migrations.md), the design in [`product/DESIGN.md`](./product/DESIGN.md).

The app is a native Rust program drawn with GPUI ([decision 0023](./decisions/0023-desktop-app-in-rust-on-gpui.md)). It replaced the Electron app of 2.x in 3.0.0, keeping its screens, its files and its protocol; that app's source is under the tag `v2.7.0`. Paths below are under `apps/desktop-rs/crates/`.

## The channels to the agent

`agent-client` holds, per server, SSH sessions that launch `pupitred serve`; requests are serialized, with an increasing `id`. Seven channels — six on the session that sudo opens without a password (`sudo -n pupitred serve`), one privileged — and `routing.rs` says which one a command rides, from the tables of `contract::commands`:

- **control**: the gestures.
- **work**: what may outlast a minute (`project.sync`, `project.pull`, `db.dump`, a service that starts), and `project.git_status`.
- **files**: what the file browser asks (`fs.*`), on up to two sessions: a second opens when a large preview holds the first, so browsing never waits behind it.
- **removal**: `fs.remove` with `recursive`, each on a session of its own, up to three. The app holds a fourth deletion in its queue and says so.
- **beat**: the reads a screen makes on a timer (`snapshot`, `processes.list`), so that a click never waits behind the dashboard's read.
- **follow**: followed logs (`project.logs`, `service.logs`), which hold their channel as long as the reader stays — a service's panel shows its log next to the form, and the `install` that applies the form must not wait for the reader to close the panel. A process's journal is written into its console's terminal ([the terminals](#the-terminals)); a service's lines go through `app/src/journal.rs`, which holds them like a terminal — carriage return, cursor moved up, line erase — instead of gluing each Gradle redraw end to end, and `ui::JournalPane` draws them: clickable addresses, the agent's `=== pupitre up|down … ===` marks rendered as rules.
- **privileged**: what the contract reserves for `pupitred serve --privileged` (`requires_privilege`: `install`, `harden`, `service.secret`, `backup.*` that write, `enroll`, `keys.trust`…), opened on demand and closed after a minute without use. As `dev`, it launches the line `launch.rs` builds and writes the sudo password on the first line of standard input, where `sudo -S` reads it — on a server still under the earlier passwordless rule the shell reads that line in its place; as root, plain `pupitred serve --privileged`. A second sudo prompt (`pupitre-sudo:`) on the error output is the password being refused: the channel cuts off and answers `privilege_required`. See [two sessions](./contracts/agent-protocol.md#two-sessions-passwordless-and-privileged).

The files and removal sessions close as soon as they rest a minute, and one that drops says nothing of the server. With every session open a server holds ten, OpenSSH's default `MaxSessions` on one connection; `ssh` opens a connection of its own past that.

**Deleting a huge folder** runs to its end before it answers, on its own session, rather than being renamed aside and emptied later. The answer then tells the truth: the space is free, or the deletion stopped on a permission or a mount point, which is named. Nothing hidden stays on the server, nothing has to sweep leftovers after a crash, and it works with an agent of any version. Cut midway, the agent goes on; the app (`views/files/removals.rs`) asks `fs.stat` once the server answers again and says what became of the folder. It never deletes a second time by itself. A server that restarts midway leaves what was not deleted yet, under its own name.

Never an `ssh` per call. A channel that drops during `install`, `upgrade` or `harden` reopens for as long as the command had time, and the agent's report — written before each step — is reread until `finished_at` (`resume.rs`); a channel that the app closed itself does not reopen. While nothing on screen waits on it — the app in the background, serving a local agent — every channel closes again after a minute idle.

A screen names a protocol command to the client; `gate.rs` lets through only those of its allow-list, to a known server and a service the last snapshot declared, and withholds the results that carry a credential from every path but the services screens' own. A command added to the contract stays refused to screens until one needs it.

**What the dashboard draws over time** is what the beat read (`app/src/stores/machine_history.rs`): the processor and the used memory of each server for the last fifteen minutes, in memory only, kept from one page and one server to the next. More than 12 seconds without a reading, or a reboot, cuts the line. The processor alerts on its average over the last whole minute, 90% and above; an agent that does not send `cpu_percent` keeps the load per core, without a processor chart.

**Behind a closed account gate nothing reaches a server** (`app/src/stores/gate.rs`): no channel opens, no snapshot is read, the laptop's agents are not served, no kept forward reopens. A gate that closes mid-session — sign-out, a right withdrawn, the offline tolerance run out — closes the channels, forgets the snapshot, ends the open forwards and detaches the terminals; tmux keeps running on the server, and a tab reattaches when visited past the gate.

### A restart we asked for

`stores/restarts.rs` holds the servers restarting on our request, from the dashboard or from `server_reboot`. While one restarts, all its pages give way to one screen; the server switch, Help and Settings stay, and another server works as usual. Its snapshot is forgotten and its beat stops, its channels close, its terminals let go, its forwards are held back: nothing reads the cut as a loss. A refused restart — no sudo password, a server in restricted mode — starts none of this and stays an error on the dashboard.

The restart ends on proof of a boot, not on an answer, since the agent still answers for a few seconds: an `uptime_s` shorter than the time since the request, or than the one read before it. The app looks every two seconds, gives a look eight seconds, and after each miss drops the shared `ssh` connection (`ssh -O exit`), which would otherwise hang on a machine that vanished. Then the forwards open on the same ports, and the terminals that were open attach again: their `tmux` sessions went with the machine, so they are new shells. Past four minutes, or a minute and a half on a server that never went down, the screen says what to check and offers to look again or to stop waiting.

A connection the app closes itself — after an agent update, the hardening, a new sudo password — is no loss either: the next read opens it again.

## The terminals

Every terminal is a tmux session on the server — a shell tab, an AI agent, a database shell, a process's console — and the app speaks to it in tmux's **control mode** (`ssh -T <host> tmux -u -C …`, `terminal/src/attach.rs`), never by attaching a tmux client to a pseudo-terminal. tmux then hands over the program's own bytes (`%output`) instead of its redrawn screen, so the scrollback, the search, the selection, links and long addresses are the app's, whole; no status line, no prefix key, no copy mode stands between the reader and the program. The bytes feed an `alacritty_terminal` screen (`screen.rs`), which `view/` paints.

`control.rs` is the protocol, pure: the stream's parser (a command's reply is a `%begin`/`%end` block closed only by its own stamp, so a pane line reading `%end` cannot end it); `commands.rs` writes what is sent — keys as bytes (`send-keys -H`, Ctrl-C included), a paste handed to tmux's buffer then `paste-buffer -p`, which brackets it only for a program that asked. A session the attach creates is born at the reader's size (`new-session -x -y`); `refresh-client -C` follows the pane afterwards.

**A slow link pauses the pane instead of queueing behind it.** `flow.rs` weighs each stream of output: below 2 MB/s it turns tmux's `pause-after` on, so a Ctrl-C is answered in about a second instead of several; at 4 MB/s and above it turns it off again, tmux's own throttling being quicker there. After a pause the client asks the pane to continue and recaptures.

**A shell tab completes without taking the line.** `completion.rs` reads the line from the OSC 133 marks (`prompt.rs`) and offers a list and a grey suggestion from the history; `key_action` decides each key. Keys are only taken while something shows; otherwise Tab and the arrows stay the shell's.

**The right click opens the terminal's menu** (`app/src/views/terminals/menu.rs`), on a tab and on a process console.

**The attach redraws what was there.** Before any live byte, the client asks for the history (as many lines as the terminal setting keeps), the screen, the screen a full-screen program hides, and the pane's modes (`display-message`: cursor, alternate screen, mouse tracking, application keys, scroll region…). It draws them as one replay, so a reattach never doubles the scrollback, and drops every `%output` received before the last answer: those bytes are already in the captures.

**A process's console** is the project's Console tab. `project.attach` hands over a session holding only the process's window; the client turns `destroy-unattached` on, so the view ends with the tab. Keys stay in the app until "Type into the process" is ticked — a stray Ctrl-C would stop a watched server. A restart closes the window and with it the view: the console reattaches 700 ms later. "Clear the logs" empties the console and the pane's tmux history (`clear-history`), so a reattach does not bring the lines back.

**The reader names and orders the tabs.** The order is that of the `terminals` list itself, so the sidebar, the tab strip and the shortcuts that open a tab by its number always agree, and a tab never leaves its group (the server or a project, shells or agents). A title given by hand replaces `title`, and the app's own waits in `automatic`: an emptied name returns to it. Nothing read from tmux ever writes a title. Switching server puts the tabs left behind, with their order and names, under `terminalsAway` in `memory.json`, and takes back those of the server arrived at, dormant.

A database's own client is a terminal too: one quoted command line, run under its own tmux session (`Terminals::open_reserved`).

**A database service lists its databases** (`app/src/views/services/databases.rs`), on an agent that answers `db.list`; an older one keeps the exports and the imports, and the page asks for its update. The gestures run one after the other, since the agent answers `busy` to a second one on the same engine, and the list is read again after each. The deletion names the database and what it holds, and offers to export it first. A name the agent does not accept in a file name is listed and deleted, never exported nor opened in a shell.

**The Ports page** (`app/src/views/ports`) is drawn from the snapshot alone, by `contract::ports::reserved_ports`: every span a process or a service reserves, by number, the conflicts, and the next free span. The local agents' `port_list` answers the same rows.

## The sidebar's order

Server pages, folders, projects and terminals are reordered by dragging, with ⌥↑ and ⌥↓ on the focused row (⇧← and ⇧→ on a tab), or from the row's right-click menu. All of it is this computer's window: nothing goes to the server.

- `ui::Reorderable` (`ui/src/reorder.rs`) is the one primitive, on GPUI's drag. A row answers what is held over it — taken, refused with a reason that reads under the pointer, or ignored, which leaves the answer to the block around it. The line is drawn over the rows, so nothing moves before the release; Escape lets go; every `ScrollArea` scrolls while a row is held near its edge.
- **Pages** (`views/shell/sidebar_pages.rs`): `PAGES` lists them with their icon and default section; adding a page is one line there. `sidebarPages` holds the two lists, the same for every server, and disappears when the default order is restored. A page it does not know comes after its default neighbour. An empty "More" shows only while a page is dragged.
- **Projects** (`views/project/arrangement.rs`): `sidebarProjectOrder` holds, by server, the order of the folders and of each folder's projects, only for the lists the reader touched; the others keep the usual order — folders by name, projects as the agent lists them. What is new comes at its usual place, what is gone is forgotten at the next gesture, and an empty snapshot changes nothing. The dashboard, the palette and the folder suggestions read the same order. A project is never dropped into another folder: that moves files on the server, and belongs to its Configuration tab.

## SSH: configuration, keys, sharing

The SSH configuration is the app's (`data/src/ssh_config.rs`): `<data folder>/ssh/config` passed with `-F`, keys in `<data folder>/keys/` in 0600, pinned host key in the app's own `known_hosts` — the system one is never consulted. Each server's block multiplexes on a master session (`ControlMaster auto`, `ControlPersist 10m`). The file names the key and the `known_hosts` through `~/.pupitre/<folder>` — a symbolic link to the data folder, set at each write (`ssh_files.rs`) — because `~/Library/Application Support` carries a space and JetBrains Gateway, which reads this file with its own parser, splits `IdentityFile` and `UserKnownHostsFile` on the space, quoted or not. A granted server arrives with its fingerprint and nothing in the `known_hosts`: `host_keys.rs` writes there the key the machine presents when it is the pin's.

The user's `~/.ssh/config` is never rewritten. On an explicit gesture — the settings' SSH page, or an "Open in" button that asks for it first —, `app/src/views/settings/ssh_share.rs` places a single `Include` line in it pointing to the app's file, and removes it the same way. Each of the app's blocks carries `pupitre-<id>` and, when no system host takes it, the server's SSH name (`slug` in `servers.json`, `ssh atelier`): a word chosen by the reader when adding and editable from the server's sheet, derived from the name when nothing is typed (servers revision 4), refused when another machine already answers to it; the editors' links name this word. An existing host of `~/.ssh/config` can be designated instead.

Servers are looked up at connect time (`Runtime::ssh_target`), so one added or moved to `dev` is reachable at once.

## The AI agents of this computer

On an explicit gesture (the settings' AI agents page, `preferences.json` `localAgents`), the app declares MCP servers to Claude Code, Claude Desktop and Codex ([decision 0022](./decisions/0022-local-agents-through-mcp.md), [contract](./contracts/mcp.md#on-the-laptop)): one `pupitre-<ssh name>` per machine, which runs `pupitred mcp` over the app's SSH config, and `pupitre`, the app's own server on the Unix socket `mcp.sock`, carried by `nc -U`.

`local-mcp` holds it: `clients.rs` lays and takes out only `pupitre*` entries, through each client's CLI (Claude Desktop: its JSON file), and reads each client back, so a client reads as connected only for the entries it actually holds; `tools.rs` and `app_tools.rs` hold the tools; `session.rs` speaks JSON-RPC, one line per message; `changes.rs` words what a change would do — for an update, only what differs from the project as the agent last read it. A change waits for the allow dialog the shell draws over every page (`app/src/views/shell/mcp_dialog.rs`), unless `localAgentsUnattended` lets it run without it; an approval waiting on the owner brings a window back from the tray, and a dialog left unanswered for five minutes is a refusal. The socket stays open in the background ([below](#what-remains-when-the-app-closes)).

A trial identity (`PUPITRE_BUNDLE_ID=dev.pupitre.app.trial`) has its own socket; when its switch replaces the installed app's entries it keeps them in `mcp-entries-before.json` and restores them.

## Placing the key on a server

The add form knocks before creating anything (`agent-client/src/knock.rs`, `reach.rs`): does the address speak SSH — an SSH server sends its banner first, reading it needs no key and writes nothing —, and what opens the account: what the computer already holds, a password, or nothing.

The password is asked for there and goes out with the draft; a refused password creates nothing and returns to the form. `key_install.rs` tries in order: the machine already opens, what the computer already holds opens it, then the remote account's password. The password reaches `ssh` through the `SSH_ASKPASS` helper — never an argument, never a file — and is forgotten; the verification that follows refuses a master session the password opened, which would pass without the key. When the app cannot place its key by itself, the knock says so and why before the server exists (`ServerAccess::Manual`); Windows OpenSSH has no `SSH_ASKPASS`, so a password alone is such a case there.

## Creating a project

`views/project_add` holds one entity per creation (`store.rs`): its form, then its run. `attempts.rs` keeps the one on screen and those left aside, per server.

- Opening the screen after a finished creation starts an empty form, with the server's projects read again and ports taken from the first free one. A draft survives a detour through the settings; "Clear the form" empties it. A failed creation is found again as it was left, unless its project was removed or started since: the form is then empty.
- Opening it while a creation runs starts another form; the first goes on, listed at the top of the screen with the way back.
- Once `project.add` has answered, the creation remembers the project it declared (`registered`). A corrected form then goes through `project.update`; a new name, or a change this agent does not take, removes the project and declares it again. The start of a second try is a `project.restart`.
- A project with no process stops after its sources: nothing to install, start or read.

A project's page, its configuration draft, its consoles and its remembered tab go with the project (`project::forget`).

## The account and the installation

The bearer token is an item of the system keychain (`data::vault`, service `dev.pupitre.app`), like the connections' tokens, the sudo passwords and the access keys: one item per secret, no file holding a sealed value. Without a keychain a secret lasts until the app quits. The account is read again every hour and on wake, so the seven days of offline tolerance run out within a session.

The server is enrolled with the platform, then the agent's binary is downloaded from it, sum and signature verified, before being pushed (`app/src/runtime/delivery`, `agent-client/src/agent_binary.rs`): written as is as root on a bare server; on a server reached as `dev`, entrusted to `sudo -n pupitred binary install`, which verifies the signature again — the version and the signature on the first line of standard input, never as arguments; an unsigned development agent goes through `binary install --privileged`, with the sudo password in front. Without an account, only a development build installs. With an account, the app reads `license`, `servers` and `license_grant` from `/me`: the organization enrols with nothing else up to `FREE_SERVERS` servers, beyond that with a licence; a suspended licence keeps the app on its gate.

Hardening ends on `dev`'s sudo password (decision 0015): `harden`, then, once the app has reconnected as `dev`, `harden.sudo` (`app/src/runtime/sudo.rs`). The password is generated and hashed as SHA-512 `crypt` on this computer (`runtime/crypt.rs`), the hash goes out on the secrets line, the password goes to the keychain as soon as the agent has set it. The server's sheet shows it masked, to reveal or copy once, never stored elsewhere. A computer that does not hold it can make no privileged gesture: the sheet has it entered, and it is kept only once a privileged channel has opened with it. The dashboard offers to secure sudo as long as `snapshot.machine.sudo` is `nopasswd_all`.

A development build — a debug build, `cargo run` — talks to the local console, `http://localhost:3000`, the one `bun run dev:web` serves; a release build talks to `app.pupitre.studio` and ignores its environment: no variable set by anything on the machine sends the token or the enrolment elsewhere. `PUPITRE_PLATFORM_URL` points a development build at another platform, `PUPITRE_AGENT_PLATFORM_URL` names another for the agent alone. The kind of build (`platform/src/address.rs`) follows the platform, not the folder: a development build directed at a hosted platform behaves as production — the account's licence, the named release's agent. A development build carries the agent it pushes from `apps/agent-rs/dist`, or from `PUPITRE_AGENT_DIST`.

## Updating the agent

Three gestures, in this order (`run_agent_upgrade`, `platform/src/agent_update.rs`): `agent.upgrade`, closing the channel — the `serve` that answers still holds the old binary, replaced by a `rename` — then `agent.migrate`, and only afterwards `upgrade` on the modules. Once the configuration comes back `current`, the app itself replays `upgrade` on the installed `ai.*` modules, read from the snapshot (`app/src/views/updates/store.rs`): the new agent's machine context, skills and MCP server reach Claude Code, Codex and the other agents that way; the other modules wait for "upgrade all". A server whose configuration is not the shape its agent reads refuses everything else itself; the banner says so and offers only the migration.

What the banner offers comes from `runtime/updates.rs`: the agent a development build carries, the platform's latest release fetched off the interface thread, and a shell probe for an agent that never answered.

## Updating the app

`updater` reads `app/<channel>/release.json` at start then every four hours ([what the update does not cover](./monorepo.md#what-the-update-does-not-cover)), takes the build of its system and chip, and refuses it unless its size, its sha256 and its Ed25519 signature hold. The swap is two renames beside the running app (`swap.rs`); the previous version stays there until `integration` has seen, at the next start, that the version being tried opened its window — `update-pending.json` says which is being tried — and puts it back otherwise. The channel, the bucket and the release key are fixed at build time (`PUPITRE_UPDATE_CHANNEL`, `PUPITRE_DOWNLOADS_URL`, `PUPITRE_RELEASE_PUBLIC_KEY`); a build without them, a development build and a `.deb` never update.

## The files the app keeps

**Its folder** is named by its bundle identifier: `~/Library/Application Support/dev.pupitre.app` on macOS, `%APPDATA%\dev.pupitre.app` on Windows, `$XDG_CONFIG_HOME/dev.pupitre.app` or `~/.config/dev.pupitre.app` on Linux. `PUPITRE_BUNDLE_ID` names another, and the keychain service, the instance lock and the MCP socket follow it. Without it a debug build takes `dev.pupitre.app.debug`: the keychain trusts a binary by its hash, and a rebuild reading the installed app's items would ask for the keychain password each time.

`servers.json`, `account.json`, `transfers.json` (what remains to be transferred), `forwards.json` (the local port each forward took last time, and the forwards kept open — `kept`, revision 2), `preferences.json`, `connections/<provider>.json` (a connection's account and settings), `access/<server>.json` (the access keys this computer generated, by the name of their keychain item) and `memory.json` (what the window remembers between runs: the navigation, the onboarding's progress, the folded sidebar and its [arrangement](#the-sidebars-order), the theme, the language) go through `VersionedFile` in `data/src/files.rs`, each with its registry in `data/src/migrations.rs`: one numbered entry per change of shape, raw JSON in and out, a `<file>.r<revision>` copy before the first change. Each write is stamped, written alongside then renamed. A file that cannot be read is copied to `<file>.corrupt` before anything overwrites it; a file written by a newer version — what a rollback leaves — is read and never rewritten: a change holds for the session, and the version that wrote it finds it whole again. The registries and their entries are listed in [configuration migrations](./contracts/config-migrations.md#the-apps-registries).

Beside them: `ssh/` and `keys/`, `logs/`, `update-pending.json` and `updates/` (an update being tried, and the downloads it verified), `imported-from-electron.json` (the import ran, or was declined).

## The import from Pupitre 2

The Electron app of 2.x kept its files in a folder named `Pupitre`, beside this one; the app reads it and never writes it. At first launch, with no `servers.json` of its own, the app lists what that folder holds — production first, then the development folders — and offers to take it (`data/src/first_launch.rs`, `import.rs`). Taking it needs the keychain's `Pupitre Safe Storage` password on macOS (the system asks once), the Secret Service on Linux, DPAPI on Windows: that is the key Electron's `safeStorage` sealed its secrets with (`safe_storage.rs`); what the Electron app kept in its `localStorage` is read out of its LevelDB (`leveldb.rs`, `local_storage.rs`) into `memory.json`. Each item is reported taken, skipped or failed; the marker is written whatever the outcome, and the settings' About page offers the import again on demand. A KWallet-only Linux session reports the sealed items as failed: KWallet is not read.

The import is a copy: the copied files then go through the registries like any file found at an older revision. `--data <folder>` opens a Pupitre 2 folder read only, without importing it.

## What remains when the app closes

The last window closed or a quit releases everything the app holds on the servers — terminals, channels, forwards — unless something still needs the app in the background.

**The background.** While the AI agents of this computer are let in (the `mcp.sock` socket listens) or a forward is kept, closing the last window sends the app to the background (`app/src/background.rs`, the decisions in `system/src/background.rs`): terminals are released, every agent channel closes after a minute idle (`Resting`, read by `ClientOptions::rests`), and the tray icon alone holds the app. That icon is there for the whole run, window or not: its menu starts with the server on screen and its processor, memory and storage, brings the window back, lists what the app holds — the agents being served, each kept forward and whether it is reconnecting — and quits for good. The socket and the forwards stay; a channel opened by an agent's call closes again after a minute idle. The snapshot beat slows from 3 seconds to 5 minutes, and reads at once when the pointer reaches the icon (macOS and Windows; Linux never says its menu opens), the open menu's lines changing in place. A figure older than a minute says when it was read, and whether the server has stopped answering. A desktop that refuses the icon is asked again only when the last window goes. A login launch (macOS's own flag, or the `--background` argument, which the Windows login item passes) with something to hold opens no window at all; with nothing to hold it opens the window as before. On waking from sleep every kept forward starts again at once rather than waiting out its retry (`system/src/power.rs`).

An `ssh -L` forward holds its own connection (`ControlMaster=no`, `ControlPath=none`, `system/src/forward.rs`): on the master session, it would live in the master and keep its local port after the process ended.

A forward **kept open** — the pin on its row in the sidebar or on a project's address, or `keep` from a local agent — is written in `forwards.json` with its local port, and comes back on that same port at the next start, past the account gate. While the app runs, a kept forward whose `ssh` ends is opened again (`system/src/supervisor.rs`), 2 s after the drop then twice as long at each failure up to a minute, back to 2 s once a connection held 30 s; its row reads *reconnecting* meanwhile. A server gone, or a close by hand, lets it go.

## When the app fails

A panic inside a GPUI handler cannot unwind and aborts the process. Before that, `app/src/runtime/crash.rs` writes its message, where it struck and the reader's last gesture to `crash.log`, under the data folder's `logs/` — or, for a run with no folder of its own (`--demo`, `--data`), under the system's temporary folder, `pupitre-logs/`. The hook is installed first thing in `main`, for every run.

The app logs through `log` and `env_logger`: nothing unless `RUST_LOG` asks. No secret is ever handed to a log line.

## The transfers

A heavy file does not go through the agent's channel. `app/src/views/transfers` launches one `rsync` per transfer on the app's SSH configuration — hence on the master session, with no second authentication — with `--partial --append-verify --info=progress2`, and `scp` when no capable `rsync` is found: macOS's own `openrsync` lacks those options, 3.1 or later is needed. Two at a time, the others wait; a network cut retries with a delay growing from one second to thirty; what remains to be done is written to `transfers.json` and resumed at launch.

## The onboarding

The order is a machine, the screens draw. `app/src/views/onboarding/machine.rs` says which step follows which event and what entering a step triggers, as `Effect`s — inspect, list the backups, send the agent, start the install, start hardening, sync the platform; the store runs them. No onboarding screen acts from a draw, and a step is reached only through an event that justifies it. The agent step precedes the catalogue: a bare machine cannot answer `catalog`.

Entering inspection also asks the platform for the organization's backups: when it has some, the flow leads to a restore step rather than to the catalogue. Going back to the choice abandons the restore (`backup.restore.abort`).

## Backups

The contract is [`contracts/backups.md`](./contracts/backups.md). The connection to the bucket — given in a server's Backups page, never in Settings — keeps the bucket's settings, the public key and the passphrase's salt in `connections/backup.json` (`data/src/backup.rs`), the S3 secret key in the keychain like any token; the passphrase is derived on this computer and kept nowhere. Before keeping anything, the app writes then erases a small object `<prefix>/.pupitre-probe-<random>` with a SigV4-signed request (`platform/src/s3.rs`): unknown bucket, missing right to write or to delete, unknown access key, wrong secret, shifted clock each have their sentence under the form. The held connection shows a short fingerprint of the public key, sixteen hexadecimal digits in four groups, the same on each of the organization's computers.

Restoring verifies the passphrase on this laptop before anything goes out, then sends the S3 key and the derived private key on the secrets line. Between the configuration and the data — installation and hardening run between the two — the app holds the private key in memory for this server, and forgets it once the data has come back or the restore is abandoned; an app relaunched in the meantime asks for the passphrase again.

The page itself — setup, state, destination, content, return to a backup — is `app/src/views/backups/`; its console calls go through the account (`views::backups::console`).

## Directory tree

```
apps/desktop-rs/
  Cargo.toml              the workspace, and the app's version ([workspace.package])
  contract/               app.json and release-manifest.fixtures.json, written by contracts:export
  testdata/transcripts/   exchanges recorded against the agent, replayed by the tests
  packaging/              macos/, linux/, windows/, icons/
  scripts/assets.ts       writes the Lucide icons and the brand mark crates/ui draws
  crates/
    app/                  the binary `pupitre`: boot, runtime, stores, i18n, views, demo
      src/views/<area>/   access · activity · backups · catalog · config · connections · dashboard · files · fleet · forwards ·
                          help · import · install · onboarding · ports · project · project_add · servers · services · settings ·
                          terminals · transfers · updates; scaffold/ and shell/ are shared
      src/stores/         app-wide stores: navigation, servers, snapshot, appearance, channels, gate, account, announcements
      src/runtime/        the app-wide services: secrets, sudo, delivery, updates, mcp, reenroll, crash, folder
      src/i18n/           the texts, one file per subject, EN and FR
      src/demo/           --demo: recorded servers answering from inside the app
    ui/                   tokens and theme generated from packages/design, every control and overlay, icons
    contract/             the protocol's types and tables, generated from apps/agent-rs/contract/schema.json and contract/app.json
    agent-client/         channels, routing, gate, resume, knock, key install, agent binary push
    platform/             app.pupitre.studio: account, fleet, enrolment, key approvals, agent update, releases, S3 probe
    data/                 versioned files and their migrations, ssh config, keys, host keys, vault, the import from Pupitre 2
    terminal/             tmux control mode, the screen, completion, search, selection, links
    updater/              feed, verification, swap, launch guard
    system/               instance lock, tray, menu, deep links, forwards and their supervisor, power, background decisions
    integration/          what boot wires of system and updater: rollback check, update plan, background, power
    local-mcp/            the laptop's MCP server: socket, session, tools, clients, approvals
```

## Tests

`bun --cwd=apps/desktop-rs run test` is `cargo test --locked --workspace --no-fail-fast`. No test opens a window on screen, and none reaches a server.

- **Stores and screens** are `#[gpui::test]`s on a `TestAppContext`: `testing::app` wires the app on a launcher that reaches nothing, `testing::show_recording` puts a recorded server on screen. A test settles with `testing::settle`, never `run_until_parked`, and a suite runs under a wall-clock limit.
- **The width matrix** (`testing::width_matrix`, run over every view by `views::router::tests`) holds each screen's header at 940, 1200, 1440 and 1600 px.
- **The agent's side** is replayed, not mocked: `agent-client`'s `fake_ssh` binary plays exact channels, the transcripts of `testdata/transcripts/` are held to the schema by `contract/tests/transcripts.rs`, and `app/tests/demo.rs` drives the demo agent through the real `ssh` launcher.
- **The contract** is checked on both sides of each table: `contract/tests/` holds the generated types, the field rules and the backup vectors to the fixtures `contracts:export` writes.
- **Screenshots**: `cargo test -p pupitre-desktop screenshots -- --ignored`, on macOS, writes `target/screenshots/*.png` in both themes with GPUI's headless Metal renderer.
- **Against a throwaway server**: `app/src/e2e/` holds ignored tests that run the app's real stores and client stack against the container of `apps/agent-rs/test/vps` and a local console, behind `PUPITRE_E2E=1` with every path inside `PUPITRE_E2E_ROOT`; they refuse a platform that is not on this computer.
- **CI** lints and tests the workspace on macOS, and builds and tests it on Ubuntu 22.04 and Windows Server 2025: its Linux and Windows code compiles nowhere else before a release.
