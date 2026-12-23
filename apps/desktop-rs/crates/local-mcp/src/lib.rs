mod agents_state;
mod app_tools;
mod approvals;
mod changes;
mod clients;
mod names;
mod schemas;
mod session;
#[cfg(unix)]
mod socket;
mod tools;
mod validate;

pub use agents_state::{LOCAL_AGENTS_SUPPORTED, LocalAgentsState, MachineEntry};
pub use app_tools::{
    AppMcp, ApprovalRequest, ForwardInfo, Machine, MachineUse, McpDeps, Opening, secret_fields_of,
};
pub use approvals::{Approvals, CONFIRM_TIMEOUT, Pending};
pub use changes::{ChangeLine, ModuleConfig, Say, detail_text};
pub use clients::{
    CliRun, Client, ClientDeps, ClientState, McpEntry, Plan, app_entry, binary_dirs,
    first_executable, held_entries, machine_entry, plan, sync_client, sync_clients,
};
pub use names::{
    APP_MCP_NAME, APP_MCP_SOCKET, SERVER_MCP_COMMAND, is_pupitre_mcp_name, machine_mcp_name,
};
pub use schemas::tool_schema;
pub use session::{
    Hints, MAX_LINE, McpServer, PROTOCOL_VERSIONS, ToolInfo, ToolResult, answer, serve_lines,
};
#[cfg(unix)]
pub use socket::McpSocket;
pub use tools::{APP_MCP_INSTRUCTIONS, APP_MCP_TOOLS, Gate, gate_of, tool_texts};
pub use validate::validate;
