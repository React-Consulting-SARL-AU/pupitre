use contract::schema::AgentOpenParamsKind;
use gpui::{ElementId, Hsla};
use terminal::AgentState;
use terminal::run::TabKind;
use ui::AgentDot;

use crate::i18n::Strings;

/// The terminal crate's reading of an agent, in the words of `ui`'s dot.
fn look(state: AgentState) -> ui::AgentState {
    match state {
        AgentState::Working => ui::AgentState::Working,
        AgentState::Attention => ui::AgentState::Attention,
        AgentState::Idle => ui::AgentState::Idle,
        AgentState::Asleep => ui::AgentState::Asleep,
        AgentState::Finished => ui::AgentState::Finished,
    }
}

pub fn agent_dot(id: impl Into<ElementId>, state: AgentState, strings: &Strings) -> AgentDot {
    AgentDot::new(id, look(state), state_word(strings, state))
}

pub fn state_word(strings: &Strings, state: AgentState) -> &'static str {
    let words = &strings.ui;

    match state {
        AgentState::Working => words.agent_working,
        AgentState::Attention => words.agent_attention,
        AgentState::Idle => words.agent_idle,
        AgentState::Asleep => words.agent_asleep,
        AgentState::Finished => words.agent_finished,
    }
}

/// What runs in a terminal, drawn by its maker's mark.
pub fn kind_icon(kind: TabKind, color: Hsla) -> ui::AgentIcon {
    let mark = match kind {
        TabKind::Shell => ui::AgentKind::Shell,
        TabKind::Agent(agent) => match agent {
            AgentOpenParamsKind::Claude => ui::AgentKind::Claude,
            AgentOpenParamsKind::Codex => ui::AgentKind::Codex,
            AgentOpenParamsKind::Cursor => ui::AgentKind::Cursor,
            AgentOpenParamsKind::Gemini => ui::AgentKind::Gemini,
            AgentOpenParamsKind::Copilot => ui::AgentKind::Copilot,
            AgentOpenParamsKind::Opencode => ui::AgentKind::Opencode,
            AgentOpenParamsKind::Hermes => ui::AgentKind::Hermes,
        },
    };

    ui::AgentIcon::new(mark, color)
}
