pub const APP_MCP_NAME: &str = "pupitre";

pub const APP_MCP_SOCKET: &str = "mcp.sock";

pub const SERVER_MCP_COMMAND: &str = "/usr/local/bin/pupitred";

const MACHINE_PREFIX: &str = "pupitre-";

/// Same as `machineMcpName` in `packages/shared/src/desktop-mcp`: each run of unfit characters becomes one dash.
pub fn machine_mcp_name(ssh_name: &str) -> String {
    let mut fit = String::with_capacity(ssh_name.len());
    let mut in_unfit = false;

    for c in ssh_name.chars() {
        if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
            fit.push(c);
            in_unfit = false;
        } else if !in_unfit {
            fit.push('-');
            in_unfit = true;
        }
    }

    if fit.starts_with(MACHINE_PREFIX) {
        fit
    } else {
        format!("{MACHINE_PREFIX}{fit}")
    }
}

pub fn is_pupitre_mcp_name(name: &str) -> bool {
    name == APP_MCP_NAME || name.starts_with(MACHINE_PREFIX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn machine_names_are_fit_and_prefixed_once() {
        assert_eq!(machine_mcp_name("mclovin"), "pupitre-mclovin");
        assert_eq!(machine_mcp_name("pupitre-mclovin"), "pupitre-mclovin");
        assert_eq!(machine_mcp_name("my box.é!"), "pupitre-my-box-");
    }

    #[test]
    fn only_pupitre_names_are_ours() {
        assert!(is_pupitre_mcp_name("pupitre"));
        assert!(is_pupitre_mcp_name("pupitre-mclovin"));
        assert!(!is_pupitre_mcp_name("pupitrex"));
        assert!(!is_pupitre_mcp_name("playwright"));
    }
}
