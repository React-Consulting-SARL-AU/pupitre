/// Read by the model like the server's own tools: one language for the whole contract.
pub const APP_MCP_INSTRUCTIONS: &str = "Pupitre sets up the owner's servers: the services installed from its catalogue and the projects declared on each machine. \
Call servers first. To start, stop or restart a project or a service, or to read its logs, use the MCP server named in that \
machine's entry, never this one. A change here may wait for the owner to allow it in the Pupitre app; a refused one is not retried \
without asking them. Secrets are never passed here: the owner fills them in the app. \
A server's ports stay on its loopback: when something on this computer must reach one — an app, a simulator or a browser \
that calls localhost:<port> — open a forward with forward_open, with keep when it should outlive this session.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gate {
    /// Reads only: answered at once.
    Read,
    /// Changes a machine: waits for the owner's answer in the app's allow dialog.
    Confirmed,
    /// Changes only this computer: runs at once, never asking the owner.
    Local,
}

pub const APP_MCP_TOOLS: [(&str, Gate); 12] = [
    ("servers", Gate::Read),
    ("catalog", Gate::Read),
    ("project_list", Gate::Read),
    ("project_detect", Gate::Read),
    ("module_install", Gate::Confirmed),
    ("module_uninstall", Gate::Confirmed),
    ("project_add", Gate::Confirmed),
    ("project_update", Gate::Confirmed),
    ("project_remove", Gate::Confirmed),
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
            "The modules this server can install, with their state, their configuration fields and their current values.",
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
The configuration is checked first; the owner then allows or refuses in the app. Secret fields are refused: the owner fills them in the app.",
        ),
        "module_uninstall" => (
            "Uninstall modules",
            "Uninstall modules from the server, after the owner allows it in the app.",
        ),
        "project_add" => (
            "Declare a project",
            "Declare a project on the server: its repository, branch and processes. Use project_detect first to read the processes from the repository. \
Without a repository (repo omitted) the project is created from scratch: dir names a new folder under the projects folder and the agent makes it. \
dir may be nested to sort projects by owner or client, for instance acme/shop: the folders on the way are made. The owner allows or refuses in the app.",
        ),
        "project_detect" => (
            "Detect a project",
            "Read a repository (repo, with an optional branch) or a folder already on the server (dir) and propose the project's processes, without declaring anything.",
        ),
        "project_list" => (
            "Projects and their settings",
            "The projects declared on the server with their settings: repository, branch, processes, ports and addresses.",
        ),
        "project_remove" => (
            "Remove a project",
            "Remove a project from the server: its processes stop and its addresses go; its folder stays. The owner allows or refuses in the app.",
        ),
        "project_update" => (
            "Change a project",
            "Change a declared project's settings with a patch: dir, repo, branch, boot, protected, runtimes, processes. \
dir moves the project's folder under the projects folder, for instance from shop to acme/shop: what runs in it stops, the folder moves with its uncommitted work, \
and what ran starts again; its addresses do not change. repo points the clone's origin at another address. The addresses are the routes of processes, which replaces the whole list: \
send every process complete, as project_list gives it, install included, or what is left out goes back to its default. The owner allows or refuses in the app.",
        ),
        "servers" => (
            "Servers",
            "The servers this app manages: their id, their name and the MCP server that runs their projects and services.",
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
                "project_remove"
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
