//! The app's own MCP server for the laptop's Claude and Codex (decision 0022): a Unix socket opened while the
//! owner keeps the AI agents switch on, and the allow dialog its changes wait on.

mod bridge;
mod deps;

#[cfg(test)]
pub(crate) use deps::window_for_approval;

use std::path::PathBuf;
use std::sync::Arc;

use gpui::{App, Global};
use local_mcp::{AppMcp, Approvals, Pending};

use crate::background::AgentsListening;
use crate::runtime::Runtime;
use crate::runtime::mcp::bridge::Bridge;
use crate::runtime::mcp::deps::AppDeps;
use crate::stores::account::AccountArea;
use crate::views::forwards::store::Forwards;
#[cfg(unix)]
use crate::views::settings::agents_clients::private_socket_dir;

/// Held for the run: the socket while it listens, the requests waiting on the owner.
pub struct McpHost {
    #[cfg(unix)]
    socket: Option<local_mcp::McpSocket>,
    approvals: Approvals,
    bridge: Bridge,
}

impl Global for McpHost {}

fn host(cx: &mut App) -> &mut McpHost {
    if !cx.has_global::<McpHost>() {
        let host = McpHost {
            #[cfg(unix)]
            socket: None,
            approvals: Approvals::default(),
            bridge: Bridge::start(cx),
        };

        cx.set_global(host);
    }

    cx.global_mut::<McpHost>()
}

/// On quit only (Electron's `shutdown`): every allow dialog still open is refused, then every forward ends; the
/// kept ones come back at the next start.
pub fn shutdown(cx: &mut App) {
    let approvals = cx
        .try_global::<McpHost>()
        .map(|held| held.approvals.clone())
        .unwrap_or_default();

    approvals.refuse_all();

    if let Some(forwards) = Forwards::made(cx) {
        forwards.update(cx, |forwards, _| forwards.shutdown(&approvals));
    }
}

/// Opens the socket at `path`; a second call while it listens changes nothing.
#[cfg(unix)]
pub fn listen(path: PathBuf, cx: &mut App) {
    if cx
        .try_global::<McpHost>()
        .is_some_and(|held| held.socket.is_some())
    {
        return;
    }

    let runtime = Runtime::get(cx);
    let (client, servers, home) = (
        runtime.client.clone(),
        runtime.servers.clone(),
        runtime.home.clone(),
    );
    let account = AccountArea::get(cx).read(cx).platform();
    let held = host(cx);
    let deps = AppDeps {
        bridge: held.bridge.clone(),
        approvals: held.approvals.clone(),
        client,
        account,
        servers,
        home,
    };
    let server = Arc::new(AppMcp {
        deps,
        version: env!("CARGO_PKG_VERSION").to_owned(),
    });

    if let Err(error) = private_socket_dir(&path, &Runtime::home(cx)) {
        log::warn!("mcp listen-refused: {error}");
        return;
    }

    match local_mcp::McpSocket::listen(path, server) {
        Ok(socket) => {
            host(cx).socket = Some(socket);
            cx.set_global(AgentsListening(true));
        }
        Err(error) => log::warn!("mcp listen-failed: {error}"),
    }
}

#[cfg(not(unix))]
pub fn listen(_: PathBuf, _: &mut App) {}

/// Drops the socket, which removes its path; the requests still waiting are refused by their timeout.
pub fn close(cx: &mut App) {
    #[cfg(unix)]
    if cx.has_global::<McpHost>() {
        cx.global_mut::<McpHost>().socket = None;
    }

    cx.set_global(AgentsListening(false));
}

/// The oldest change an agent waits on, for the allow dialog.
pub fn pending(cx: &mut App) -> Option<Pending> {
    cx.try_global::<McpHost>()?.approvals.current()
}

pub fn answer(id: u64, allowed: bool, cx: &mut App) {
    if let Some(held) = cx.try_global::<McpHost>() {
        held.approvals.answer(id, allowed);
    }

    cx.refresh_windows();
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use contract::schema::DbUrlParamsEngine as Engine;
    use gpui::TestAppContext;
    use local_mcp::{ApprovalRequest, McpDeps};
    use serde_json::json;

    use super::*;
    use crate::i18n::Locale;

    #[gpui::test]
    fn the_owners_answer_reaches_the_agent_waiting_on_its_connection(cx: &mut TestAppContext) {
        let approvals = cx.update(|cx| host(cx).approvals.clone());
        let request = ApprovalRequest {
            tool: "project_remove",
            server_id: "demo-atelier".to_owned(),
            server_name: "Atelier".to_owned(),
            title: "Remove the project intranet from Atelier?".to_owned(),
            detail: "Asked by an AI agent on this computer.".to_owned(),
        };
        let waiting = std::thread::spawn(move || approvals.ask(request, Duration::from_secs(5)));
        let mut shown = None;

        for _ in 0..200 {
            shown = cx.update(pending);

            if shown.is_some() {
                break;
            }

            std::thread::sleep(Duration::from_millis(5));
        }

        let shown = shown.unwrap_or_else(|| panic!("the request never reached the window"));

        assert_eq!(shown.request.server_name, "Atelier");

        cx.update(|cx| answer(shown.id, true, cx));

        assert_eq!(waiting.join().ok(), Some(true));
        assert!(cx.update(pending).is_none());
    }

    fn reached(
        capabilities: &'static [&'static str],
        ai_access: bool,
        cx: &mut TestAppContext,
    ) -> AppDeps {
        cx.update(|cx| crate::testing::app(Locale::En, cx));
        crate::testing::answered_by(
            move |cmd, params| match cmd {
                "hello" => Ok(json!({
                    "agent_version": "9.9.9", "protocol": contract::PROTOCOL_VERSION, "license": "valid",
                    "capabilities": capabilities,
                })),
                "module.config" => Ok(json!({
                    "id": params["id"], "secrets": [], "values": { "ai_access": ai_access },
                })),
                "db.list" => Ok(
                    json!({ "databases": [{ "name": "shop", "size_bytes": 2048, "tables": 3 }] }),
                ),
                _ => Err(json!({ "code": "unknown_command", "message": cmd })),
            },
            cx,
        );

        cx.update(|cx| {
            let account = AccountArea::get(cx).read(cx).platform();
            let bridge = host(cx).bridge.clone();
            let runtime = Runtime::get(cx);

            AppDeps {
                bridge,
                approvals: Approvals::default(),
                client: runtime.client.clone(),
                account,
                servers: runtime.servers.clone(),
                home: runtime.home.clone(),
            }
        })
    }

    #[gpui::test]
    fn an_agent_reads_the_databases_the_owner_left_open(cx: &mut TestAppContext) {
        let deps = reached(&["module.config", "db.list"], true, cx);
        let listed = deps
            .databases("demo-atelier", Engine::Mysql)
            .unwrap_or_else(|error| panic!("{error:?}"));

        assert_eq!(listed.databases[0].name, "shop");
        assert_eq!(
            deps.figures(Engine::Mongodb, &listed.databases[0]),
            "2 KB · 3 collections"
        );
    }

    #[gpui::test]
    fn an_engine_closed_to_agents_or_an_older_server_lists_nothing(cx: &mut TestAppContext) {
        let refused = |deps: AppDeps| {
            deps.databases("demo-atelier", Engine::Mysql)
                .map_err(|error| (error.code, error.message))
                .err()
        };
        let words = Locale::En.strings();

        assert_eq!(
            refused(reached(&["module.config", "db.list"], false, cx)),
            Some(("access_refused".to_owned(), words.mcp.db_closed.to_owned()))
        );
        assert_eq!(
            refused(reached(&["module.config"], true, cx)),
            Some((
                "bad_request".to_owned(),
                words.services.databases_outdated.to_owned()
            ))
        );
    }

    #[cfg(unix)]
    #[gpui::test]
    fn the_switch_opens_the_socket_and_closing_removes_it(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let path = folder.path().join(local_mcp::APP_MCP_SOCKET);
        let listening = |cx: &mut TestAppContext| {
            cx.update(|cx| {
                cx.try_global::<AgentsListening>()
                    .is_some_and(|held| held.0)
            })
        };

        cx.update(|cx| {
            crate::testing::app(Locale::En, cx);
            listen(path.clone(), cx);
        });

        assert!(path.exists());
        assert!(listening(cx));

        cx.update(close);

        assert!(!path.exists());
        assert!(!listening(cx));
    }

    #[test]
    fn every_change_line_the_tools_word_has_its_sentence_in_both_languages() {
        let keys = [
            "mcpAllow",
            "mcpRefuse",
            "mcpAskedBy",
            "mcpBootOff",
            "mcpBootOn",
            "mcpChanged",
            "mcpDbCopied",
            "mcpDbDrop",
            "mcpDbExport",
            "mcpDbHolds",
            "mcpDbLost",
            "mcpFieldBranch",
            "mcpFieldCommand",
            "mcpFieldDir",
            "mcpFieldHost",
            "mcpFieldInstall",
            "mcpFieldPkgmgr",
            "mcpFieldPort",
            "mcpFieldPrefix",
            "mcpFieldRepo",
            "mcpFieldRuntimes",
            "mcpFieldSpan",
            "mcpFieldSuffix",
            "mcpInstallDefault",
            "mcpLocalRoute",
            "mcpModuleInstall",
            "mcpModuleUninstall",
            "mcpMoves",
            "mcpNoChange",
            "mcpNone",
            "mcpOpen",
            "mcpProcess",
            "mcpProcessAdded",
            "mcpProcessRemoved",
            "mcpStartsNothing",
            "mcpRemoveBare",
            "mcpProjectAdd",
            "mcpProjectRemove",
            "mcpProjectUpdate",
            "mcpProtect",
            "mcpRebootStops",
            "mcpRemoveKeeps",
            "mcpRemoveStops",
            "mcpRestarts",
            "mcpRouteAdded",
            "mcpRouteMoved",
            "mcpRouteRemoved",
            "mcpRouteRenamed",
            "mcpServerAffix",
            "mcpServerReboot",
            "mcpSet",
        ];

        for locale in [Locale::En, Locale::Fr] {
            for key in keys {
                assert!(
                    locale.strings().mcp.by_key(key).is_some(),
                    "{key} in {}",
                    locale.code()
                );
            }
        }
    }
}
