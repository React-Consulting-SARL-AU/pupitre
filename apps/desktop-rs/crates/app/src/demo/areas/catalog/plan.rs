/// The module whose first install fails in the demo; a replay passes.
pub const FAILS_ONCE: &str = "runtime.java";
pub const FAILING_STEP: &str = "install-java";
pub const FAILURE: &str = "mise ERROR failed to install core:java@temurin-21: HTTP status server error (503 Service Unavailable) for url (https://api.adoptium.net/v3/assets/latest/21/hotspot)";

/// The module one of whose steps passes with a warning.
pub const WARNS: &str = "editor.vscode";
pub const WARNING_STEP: &str = "install-extensions";
pub const WARNING: &str =
    "The extension ms-vscode.remote-server is not published for this release: left out.";

/// Each module's steps as the agent names them, with the time the demo spends on each.
pub fn steps_of(module: &str) -> &'static [(&'static str, u64)] {
    match module {
        "core.system" => &[
            ("repair-dpkg", 300),
            ("install-packages", 2600),
            ("create-swap", 700),
            ("enable-memory-guard", 300),
            ("configure-unattended-upgrades", 200),
            ("raise-system-limits", 200),
        ],
        "core.hardening" => &[
            ("install-packages", 1200),
            ("write-fail2ban-jail", 200),
            ("enable-fail2ban", 500),
            ("prepare-sshd-fragment", 200),
            ("configure-firewall", 900),
            ("reopen-sshd", 600),
        ],
        "runtime.node" => &[
            ("install-mise", 1100),
            ("install-node", 3200),
            ("enable-corepack", 400),
            ("install-bun", 900),
        ],
        "runtime.java" => &[
            ("install-mise", 400),
            (FAILING_STEP, 3800),
            ("write-gradle-properties", 150),
        ],
        "db.mysql" => &[
            ("install-engine", 3400),
            ("write-config", 200),
            ("enable-service", 700),
            ("store-passwords", 150),
            ("create-accounts", 500),
        ],
        "db.postgres" => &[
            ("add-repository", 600),
            ("install-package", 3000),
            ("write-config", 200),
            ("allow-loopback", 150),
            ("enable-service", 700),
            ("store-passwords", 150),
            ("create-roles", 400),
        ],
        "ai.hermes" => &[
            ("install-cli", 1800),
            ("write-service", 200),
            ("enable-service", 500),
        ],
        "editor.jetbrains" => &[
            ("install-backend", 4200),
            ("write-vmoptions", 150),
            ("mark-backend", 100),
        ],
        "editor.vscode" => &[
            ("install-cli", 900),
            ("install-server", 2400),
            ("link-server", 150),
            ("record-release", 100),
            (WARNING_STEP, 1600),
        ],
        "exposure.cloudflare" => &[
            ("install-cloudflared", 1300),
            ("write-credentials", 150),
            ("write-ingress", 150),
            ("store-domain", 100),
            ("write-service", 150),
            ("enable-service", 600),
            ("verify-tunnel", 1500),
        ],
        "exposure.caddy" => &[
            ("add-repository", 500),
            ("install-caddy", 1700),
            ("write-caddyfile", 150),
            ("sync-firewall", 400),
            ("store-domain", 100),
            ("enable-service", 500),
        ],
        _ => &[("install-packages", 1500), ("write-config", 200)],
    }
}
