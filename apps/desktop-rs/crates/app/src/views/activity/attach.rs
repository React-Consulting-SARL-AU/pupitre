//! Electron's `lib/sessions.ts`: an agent session is reattached by its kind and project, as `agent.open` names it.

use contract::schema::AgentOpenParamsKind;
use contract::{Session, SessionKind};
use gpui::App;
use terminal::run::TabKind;

use crate::stores::navigation::{Navigation, ProjectTab};
use crate::stores::servers::Servers;
use crate::stores::snapshot::Snapshot;
use crate::views::terminals::{Row, Terminals};

/// A shell and a remote editor die with what opened them: neither is reattached.
pub fn agent_of(kind: SessionKind) -> Option<AgentOpenParamsKind> {
    serde_json::to_value(kind)
        .ok()
        .and_then(|named| serde_json::from_value(named).ok())
}

/// `(project, kind)` of every agent tab open on this computer.
pub fn attached(cx: &mut App) -> Vec<(String, AgentOpenParamsKind)> {
    let terminals = Terminals::get(cx);
    let active = Servers::get(cx).read(cx).active().map(str::to_owned);
    let projects: Vec<String> = Snapshot::get(cx)
        .read(cx)
        .projects(active.as_deref())
        .iter()
        .map(|project| project.name.clone())
        .collect();
    let terminals = terminals.read(cx);

    projects
        .into_iter()
        .flat_map(|project| {
            terminals
                .group(Some(&project), Row::Agent)
                .into_iter()
                .filter_map(|tab| match tab.kind {
                    TabKind::Agent(kind) => Some((project.clone(), kind)),
                    TabKind::Shell => None,
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

pub fn is_attached(attached: &[(String, AgentOpenParamsKind)], session: &Session) -> bool {
    match (agent_of(session.kind), session.project.as_deref()) {
        (Some(kind), Some(project)) => attached
            .iter()
            .any(|(held, open)| held == project && *open == kind),
        _ => false,
    }
}

pub fn reattachable(attached: &[(String, AgentOpenParamsKind)], session: &Session) -> bool {
    agent_of(session.kind).is_some()
        && session
            .project
            .as_deref()
            .is_some_and(|project| !project.is_empty())
        && !is_attached(attached, session)
}

/// A new agent tab on the project's page; the server reattaches it to the session it keeps.
pub fn reattach(project: &str, kind: AgentOpenParamsKind, cx: &mut App) {
    Navigation::get(cx).update(cx, |navigation, cx| {
        navigation.select(project, cx);
        navigation.set_project_tab(project, ProjectTab::Agents, cx);
    });
    Terminals::get(cx).update(cx, |terminals, cx| {
        terminals.open(Some(project.to_owned()), TabKind::Agent(kind), None, cx);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(kind: &str, project: Option<&str>) -> Session {
        serde_json::from_value(serde_json::json!({
            "pid": 4242, "kind": kind, "command": kind, "seconds": 60, "ram_mb": 300,
            "project": project,
        }))
        .unwrap_or_else(|error| panic!("{error}"))
    }

    #[test]
    fn only_an_agent_of_a_project_without_its_tab_is_reattachable() {
        let attached = vec![("intranet".to_owned(), AgentOpenParamsKind::Claude)];

        assert!(is_attached(&attached, &session("claude", Some("intranet"))));
        assert!(!reattachable(
            &attached,
            &session("claude", Some("intranet"))
        ));
        assert!(reattachable(&attached, &session("codex", Some("intranet"))));
        assert!(!reattachable(
            &attached,
            &session("shell", Some("intranet"))
        ));
        assert!(!reattachable(&attached, &session("claude", None)));
    }
}
