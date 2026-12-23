/// Read by the model like the server's own tools: one language for the whole contract.
pub const APP_MCP_INSTRUCTIONS: &str = "Pupitre sets up the owner's servers: the services installed from its catalogue and the projects declared on each machine. \
Call servers first. To start, stop or restart a project or a service, or to read its logs, use the MCP server named in that \
machine's entry, never this one. A change here may wait for the owner to allow it in the Pupitre app; a refused one is not retried \
without asking them. Secrets are never passed here: the owner fills them in the app. \
A server's ports stay on its loopback: when something on this computer must reach one — an app, a simulator or a browser \
that calls localhost:<port> — open a forward with forward_open, with keep when it should outlive this session. \
Read port_list before giving a new process its port. A database is deleted with db_drop only when the owner asked for it: offer db_export first.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gate {
    /// Reads only: answered at once.
    Read,
    /// Changes a machine: waits for the owner's answer in the app's allow dialog.
    Confirmed,
    /// Changes only this computer: runs at once, never asking the owner.
    Local,
}

pub const APP_MCP_TOOLS: [(&str, Gate); 17] = [
    ("servers", Gate::Read),
    ("catalog", Gate::Read),
    ("project_list", Gate::Read),
    ("project_detect", Gate::Read),
    ("module_install", Gate::Confirmed),
    ("module_uninstall", Gate::Confirmed),
    ("project_add", Gate::Confirmed),
    ("project_update", Gate::Confirmed),
    ("project_remove", Gate::Confirmed),
    ("port_list", Gate::Read),
    ("db_list", Gate::Read),
    ("db_export", Gate::Confirmed),
    ("db_drop", Gate::Confirmed),
    ("server_reboot", Gate::Confirmed),
    ("forward_list", Gate::Read),
    ("forward_open", Gate::Local),
    ("forward_close", Gate::Local),
];

pub fn gate_of(tool: &str) -> Option<Gate> {
    APP_MCP_TOOLS
        .iter()
        .find(|(name, _)| *name == tool)
        .map(|(_, gate)| *gate)
}

/// `APP_MCP_TEXTS`: the title and description the model reads, in English like the server's own tools.
pub fn tool_texts(tool: &str) -> Option<(&'static str, &'static str)> {
    Some(match tool {
        "catalog" => (
            "Service catalogue",
            "The modules this server can install, with their configuration fields; an installed one carries its current values, secrets left out. The prefix and suffix the server puts around its subdomains are name_prefix and name_suffix of its exposure module.",
        ),
        "db_drop" => (
            "Delete a database",
            "Delete a database and everything it holds from the server's MySQL, PostgreSQL or MongoDB. It cannot be undone: offer the owner db_export first. \
The owner reads its name and its size, then allows or refuses in the app.",
        ),
        "db_export" => (
            "Export a database",
            "Write a copy of a database to a file on the server, and answer with that file's path and its size in bytes. The database does not change. \
The owner allows or refuses in the app.",
        ),
        "db_list" => (
            "Databases of a service",
            "The databases of the server's MySQL, PostgreSQL or MongoDB, the engine's own left out, with the size in bytes and the number of tables (collections on MongoDB) of each. \
Query one with db_query on the machine's own MCP server.",
        ),
        "forward_close" => (
            "Close a forward",
            "Close the forwards this computer holds to a server's port, kept ones included: they no longer come back.",
        ),
        "forward_list" => (
            "Forwards on this computer",
            "The forwards this computer holds: each server port reachable here, its local address, and whether it is kept.",
        ),
        "forward_open" => (
            "Open a forward",
            "Make a server's port reachable on this computer over the app's SSH connection (ssh -L), and answer once it listens with its local address. \
The server's port stays closed to the internet. Nothing is asked of the owner.",
        ),
        "module_install" => (
            "Install or reconfigure modules",
            "Install modules from the catalogue, or reconfigure installed ones, with config keyed by module id then field key. \
A field left out keeps its current value: name_suffix alone, on the exposure module, changes the suffix of the names declared afterwards. \
The configuration is checked first; the owner then allows or refuses in the app. Secret fields are refused: the owner fills them in the app.",
        ),
        "module_uninstall" => (
            "Uninstall modules",
            "Uninstall modules from the server, after the owner allows it in the app.",
        ),
        "port_list" => (
            "Reserved ports",
            "Every port the server's projects and services reserve, by number: the port or its span (port to last_port), whose it is, its state now, its web addresses, \
held_by when another project's process listens on it, and shares_with when two reservations overlap. \
next_free is a span nothing reserves: take it for a new process instead of guessing a number.",
        ),
        "project_add" => (
            "Declare a project",
            "Declare a project on the server: its repository, branch and processes. Use project_detect first to read the processes from the repository. A project that starts nothing, a component library for instance, is declared with processes: []. \
Without a repository (repo omitted) the project is created from scratch: dir names a new folder under the projects folder and the agent makes it. \
dir may be nested to sort projects by owner or client, for instance acme/shop: the folders on the way are made. \
A route's subdomain gets the server's prefix and suffix, or those of naming, only where they are missing: send it bare or whole, nothing is added twice. The owner allows or refuses in the app.",
        ),
        "project_detect" => (
            "Detect a project",
            "Read a repository (repo, with an optional branch) or a folder already on the server (dir) and propose the project's processes, without declaring anything. A folder with no start command comes back as one process with an empty cmd: declare it with processes: [] when it starts nothing.",
        ),
        "project_list" => (
            "Projects and their settings",
            "The projects declared on the server with their settings: repository, branch, processes, ports and addresses. processes: [] is a project that starts nothing: its folder, its git and its terminals are there, and it is never offline.",
        ),
        "project_remove" => (
            "Remove a project",
            "Remove a project from the server: its processes stop and its addresses go; its folder stays. The owner allows or refuses in the app.",
        ),
        "project_update" => (
            "Change a project",
            "Change a declared project's settings with a patch: dir, repo, branch, boot, protected, runtimes, naming, processes. \
dir moves the project's folder under the projects folder, for instance from shop to acme/shop: what runs in it stops, the folder moves with its uncommitted work, \
and what ran starts again; its addresses do not change. repo points the clone's origin at another address. The addresses are the routes of processes, which replaces the whole list: \
send every process complete, as project_list gives it, install included, or what is left out goes back to its default. processes: [] leaves a project that starts nothing. \
A subdomain gets the project's prefix and suffix only where they are missing; a hostname is kept as it is. \
naming sets the project's own prefix and suffix, an empty one following the server's, and renames every address it has under the server's domain. The owner allows or refuses in the app.",
        ),
        "server_reboot" => (
            "Restart a server",
            "Restart the whole machine, not one project or service: everything that runs on it stops for a few minutes, then what starts with the server comes back by itself. \
Answers once the restart is asked, without waiting for its end. The owner allows or refuses in the app.",
        ),
        "servers" => (
            "Servers",
            "The servers this app manages: their id, their name, the MCP server that runs their projects and services, and the usage of each now: processor (cpu_percent, 0 to 100 over all its cores), memory and disk. One that does not answer comes without usage.",
        ),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_to_a_machine_wait_for_the_owner() {
        let confirmed: Vec<&str> = APP_MCP_TOOLS
            .iter()
            .filter(|(_, gate)| *gate == Gate::Confirmed)
            .map(|(name, _)| *name)
            .collect();

        assert_eq!(
            confirmed,
            [
                "module_install",
                "module_uninstall",
                "project_add",
                "project_update",
                "project_remove",
                "db_export",
                "db_drop",
                "server_reboot"
            ]
        );
    }

    #[test]
    fn forwards_run_at_once_and_unknown_tools_have_no_gate() {
        assert_eq!(gate_of("forward_open"), Some(Gate::Local));
        assert_eq!(gate_of("forward_close"), Some(Gate::Local));
        assert_eq!(gate_of("servers"), Some(Gate::Read));
        assert_eq!(gate_of("db_query"), None);
    }
}
