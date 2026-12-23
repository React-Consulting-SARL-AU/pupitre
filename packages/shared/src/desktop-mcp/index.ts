import { z } from "zod"
import { ModuleConfigSchema } from "../agent-protocol/install"
import { PortSchema } from "../agent-protocol/ports"
import {
  ProjectAddParamsSchema,
  ProjectUpdateParamsSchema,
} from "../agent-protocol/projects"
import {
  DbDropParamsSchema,
  DbListParamsSchema,
} from "../agent-protocol/secrets"
import { GitBranchSchema, ProjectNameSchema } from "../agent-protocol/state"

export const APP_MCP_NAME = "pupitre"

export const APP_MCP_SOCKET = "mcp.sock"

export const SERVER_MCP_COMMAND = "/usr/local/bin/pupitred"

const CLIENT_NAME_UNFIT = /[^A-Za-z0-9_-]+/g

const MACHINE_PREFIX = `${APP_MCP_NAME}-`

/** A client names a server with letters, digits, `-` and `_`; an app alias already starts with the prefix. */
export function machineMcpName(sshName: string): string {
  const fit = sshName.replace(CLIENT_NAME_UNFIT, "-")

  return fit.startsWith(MACHINE_PREFIX) ? fit : `${MACHINE_PREFIX}${fit}`
}

export function isPupitreMcpName(name: string): boolean {
  return name === APP_MCP_NAME || name.startsWith(MACHINE_PREFIX)
}

const ServerArgSchema = z
  .string()
  .min(1)
  .describe("The server's id, as `servers` lists it")

const ModuleIdsSchema = z.array(z.string().min(1)).min(1)

export const APP_MCP_TOOLS = {
  servers: z.strictObject({}),
  catalog: z.strictObject({ server: ServerArgSchema }),
  project_list: z.strictObject({ server: ServerArgSchema }),
  project_detect: z.strictObject({
    server: ServerArgSchema,
    repo: z.string().min(1).optional(),
    branch: GitBranchSchema.optional(),
    dir: z.string().min(1).optional(),
  }),
  module_install: z.strictObject({
    server: ServerArgSchema,
    modules: ModuleIdsSchema,
    config: ModuleConfigSchema.optional(),
  }),
  module_uninstall: z.strictObject({
    server: ServerArgSchema,
    modules: ModuleIdsSchema,
  }),
  project_add: z.strictObject({
    server: ServerArgSchema,
    project: ProjectAddParamsSchema,
  }),
  project_update: ProjectUpdateParamsSchema.extend({ server: ServerArgSchema }),
  project_remove: z.strictObject({
    server: ServerArgSchema,
    name: ProjectNameSchema,
  }),
  port_list: z.strictObject({ server: ServerArgSchema }),
  db_list: DbListParamsSchema.extend({ server: ServerArgSchema }),
  db_export: DbDropParamsSchema.extend({ server: ServerArgSchema }),
  db_drop: DbDropParamsSchema.extend({ server: ServerArgSchema }),
  server_reboot: z.strictObject({ server: ServerArgSchema }),
  forward_list: z.strictObject({}),
  forward_open: z.strictObject({
    server: ServerArgSchema,
    port: PortSchema.describe(
      "The port on the server, as project_list or status gives it"
    ),
    local_port: PortSchema.optional().describe(
      "The port on this computer. Default: the server's own number when it is free here, another one otherwise"
    ),
    keep: z
      .boolean()
      .optional()
      .describe(
        "Open it again each time the app starts and after the connection drops, until closed"
      ),
  }),
  forward_close: z.strictObject({
    server: ServerArgSchema,
    port: PortSchema.describe("The port on the server"),
  }),
} as const

export type AppMcpTool = keyof typeof APP_MCP_TOOLS

// Read by the model like the server's own tools: one language for the whole contract.
export const APP_MCP_INSTRUCTIONS =
  "Pupitre sets up the owner's servers: the services installed from its catalogue and the projects declared on each machine. " +
  "Call servers first. To start, stop or restart a project or a service, or to read its logs, use the MCP server named in that " +
  "machine's entry, never this one. A change here may wait for the owner to allow it in the Pupitre app; a refused one is not retried " +
  "without asking them. Secrets are never " +
  "passed here: the owner fills them in the app. " +
  "A server's ports stay on its loopback: when something on this computer must reach one — an app, a simulator or a browser " +
  "that calls localhost:<port> — open a forward with forward_open, with keep when it should outlive this session." +
  " Read port_list before giving a new process its port. A database is deleted with db_drop only when the owner asked for it: offer db_export first."

export const APP_MCP_TEXTS: Record<
  AppMcpTool,
  { title: string; description: string }
> = {
  catalog: {
    description:
      "The modules this server can install, with their configuration fields; an installed one carries its current values, secrets left out. The prefix and suffix the server puts around its subdomains are name_prefix and name_suffix of its exposure module.",
    title: "Service catalogue",
  },
  db_drop: {
    description:
      "Delete a database and everything it holds from the server's MySQL, PostgreSQL or MongoDB. It cannot be undone: offer the owner db_export first. " +
      "The owner reads its name and its size, then allows or refuses in the app.",
    title: "Delete a database",
  },
  db_export: {
    description:
      "Write a copy of a database to a file on the server, and answer with that file's path and its size in bytes. The database does not change. " +
      "The owner allows or refuses in the app.",
    title: "Export a database",
  },
  db_list: {
    description:
      "The databases of the server's MySQL, PostgreSQL or MongoDB, the engine's own left out, with the size in bytes and the number of tables (collections on MongoDB) of each. " +
      "Query one with db_query on the machine's own MCP server.",
    title: "Databases of a service",
  },
  forward_close: {
    description:
      "Close the forwards this computer holds to a server's port, kept ones included: they no longer come back.",
    title: "Close a forward",
  },
  forward_list: {
    description:
      "The forwards this computer holds: each server port reachable here, its local address, and whether it is kept.",
    title: "Forwards on this computer",
  },
  forward_open: {
    description:
      "Make a server's port reachable on this computer over the app's SSH connection (ssh -L), and answer once it listens with its local address. " +
      "The server's port stays closed to the internet. Nothing is asked of the owner.",
    title: "Open a forward",
  },
  module_install: {
    description:
      "Install modules from the catalogue, or reconfigure installed ones, with config keyed by module id then field key. " +
      "A field left out keeps its current value: name_suffix alone, on the exposure module, changes the suffix of the names declared afterwards. " +
      "The configuration is checked first; the owner then allows or refuses in the app. Secret fields are refused: the owner fills them in the app.",
    title: "Install or reconfigure modules",
  },
  module_uninstall: {
    description:
      "Uninstall modules from the server, after the owner allows it in the app.",
    title: "Uninstall modules",
  },
  port_list: {
    description:
      "Every port the server's projects and services reserve, by number: the port or its span (port to last_port), whose it is, its state now, its web addresses, " +
      "held_by when another project's process listens on it, and shares_with when two reservations overlap. " +
      "next_free is a span nothing reserves: take it for a new process instead of guessing a number.",
    title: "Reserved ports",
  },
  project_add: {
    description:
      "Declare a project on the server: its repository, branch and processes. Use project_detect first to read the processes from the repository. A project that starts nothing, a component library for instance, is declared with processes: []. " +
      "Without a repository (repo omitted) the project is created from scratch: dir names a new folder under the projects folder and the agent makes it. " +
      "dir may be nested to sort projects by owner or client, for instance acme/shop: the folders on the way are made. " +
      "A route's subdomain gets the server's prefix and suffix, or those of naming, only where they are missing: send it bare or whole, nothing is added twice. The owner allows or refuses in the app.",
    title: "Declare a project",
  },
  project_detect: {
    description:
      "Read a repository (repo, with an optional branch) or a folder already on the server (dir) and propose the project's processes, without declaring anything. A folder with no start command comes back as one process with an empty cmd: declare it with processes: [] when it starts nothing.",
    title: "Detect a project",
  },
  project_list: {
    description:
      "The projects declared on the server with their settings: repository, branch, processes, ports and addresses. processes: [] is a project that starts nothing: its folder, its git and its terminals are there, and it is never offline.",
    title: "Projects and their settings",
  },
  project_remove: {
    description:
      "Remove a project from the server: its processes stop and its addresses go; its folder stays. The owner allows or refuses in the app.",
    title: "Remove a project",
  },
  project_update: {
    description:
      "Change a declared project's settings with a patch: dir, repo, branch, boot, protected, runtimes, naming, processes. " +
      "dir moves the project's folder under the projects folder, for instance from shop to acme/shop: what runs in it stops, the folder moves with its uncommitted work, " +
      "and what ran starts again; its addresses do not change. repo points the clone's origin at another address. The addresses are the routes of processes, which replaces the whole list: " +
      "send every process complete, as project_list gives it, install included, or what is left out goes back to its default. processes: [] leaves a project that starts nothing. " +
      "A subdomain gets the project's prefix and suffix only where they are missing; a hostname is kept as it is. " +
      "naming sets the project's own prefix and suffix, an empty one following the server's, and renames every address it has under the server's domain. The owner allows or refuses in the app.",
    title: "Change a project",
  },
  server_reboot: {
    description:
      "Restart the whole machine, not one project or service: everything that runs on it stops for a few minutes, then what starts with the server comes back by itself. " +
      "Answers once the restart is asked, without waiting for its end. The owner allows or refuses in the app.",
    title: "Restart a server",
  },
  servers: {
    description:
      "The servers this app manages: their id, their name, the MCP server that runs their projects and services, and the usage of each now: processor (cpu_percent, 0 to 100 over all its cores), memory and disk. One that does not answer comes without usage.",
    title: "Servers",
  },
}

export type AppMcpArgs<T extends AppMcpTool> = z.output<
  (typeof APP_MCP_TOOLS)[T]
>

/** The tools that change a machine: each one waits for the owner's answer in the app. */
export const CONFIRMED_TOOLS: ReadonlySet<AppMcpTool> = new Set<AppMcpTool>([
  "module_install",
  "module_uninstall",
  "project_add",
  "project_update",
  "project_remove",
  "db_export",
  "db_drop",
  "server_reboot",
])

/** The tools that change only this computer: they run at once, never asking the owner. */
export const LOCAL_TOOLS: ReadonlySet<AppMcpTool> = new Set<AppMcpTool>([
  "forward_open",
  "forward_close",
])

export function isAppMcpTool(name: string): name is AppMcpTool {
  return Object.hasOwn(APP_MCP_TOOLS, name)
}

export const MCP_CLIENTS = ["claude-code", "claude-desktop", "codex"] as const

export type McpClient = (typeof MCP_CLIENTS)[number]

export interface McpClientState {
  id: McpClient
  found: boolean
  /** The `pupitre*` entries the client holds, read back from it rather than assumed. */
  declared: string[]
  problem?: string
}

export interface LocalAgentsState {
  enabled: boolean
  /** Changes run without the app's allow dialog. */
  unattended: boolean
  /** False on Windows: the app's server rides a Unix socket. */
  supported: boolean
  clients: McpClientState[]
  /** The entries laid for the machines, by server name. */
  machines: { serverName: string; entry: string }[]
}
