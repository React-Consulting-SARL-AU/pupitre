use gpui::{App, ElementId, Hsla, IntoElement, RenderOnce, SharedString, Styled, Window, svg};

use crate::icon::IconName;
use crate::scale::u;
use crate::status_dot::{StatusDot, StatusShape, Tone};

/// What runs in a terminal: an AI agent by its maker's mark, or the plain shell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentKind {
    Claude,
    Codex,
    Copilot,
    Cursor,
    Gemini,
    Hermes,
    Opencode,
    Shell,
}

impl AgentKind {
    /// The marks come from Simple Icons as Electron's `agent-icons.tsx` draws them; Hermes and the shell wear Lucide glyphs.
    pub fn path(self) -> &'static str {
        match self {
            Self::Claude => "agents/claude.svg",
            Self::Codex => "agents/codex.svg",
            Self::Copilot => "agents/copilot.svg",
            Self::Cursor => "agents/cursor.svg",
            Self::Gemini => "agents/gemini.svg",
            Self::Opencode => "agents/opencode.svg",
            Self::Hermes => IconName::Bot.path(),
            Self::Shell => IconName::SquareTerminal.path(),
        }
    }
}

/// The mark of what runs in a terminal, in one ink like every glyph of the app.
#[derive(IntoElement)]
pub struct AgentIcon {
    kind: AgentKind,
    size: f32,
    color: Hsla,
}

impl AgentIcon {
    pub fn new(kind: AgentKind, color: Hsla) -> Self {
        Self {
            kind,
            size: 14.,
            color,
        }
    }

    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }
}

impl RenderOnce for AgentIcon {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        svg()
            .path(self.kind.path())
            .size(u(self.size))
            .flex_none()
            .text_color(self.color)
    }
}

/// Where an AI agent stands in its terminal; only working and waiting for the user catch the eye.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentState {
    Working,
    Attention,
    Idle,
    Asleep,
    Finished,
}

impl AgentState {
    fn look(self) -> (StatusShape, Tone) {
        match self {
            Self::Working => (StatusShape::Breathing, Tone::Neutral),
            Self::Attention => (StatusShape::Ringed, Tone::Warn),
            Self::Idle => (StatusShape::Filled, Tone::Neutral),
            Self::Asleep => (StatusShape::Empty, Tone::Neutral),
            Self::Finished => (StatusShape::Struck, Tone::Neutral),
        }
    }
}

/// An agent's state as a dot; `label` says it in words for its bubble and assistive readers.
#[derive(IntoElement)]
pub struct AgentDot {
    id: ElementId,
    state: AgentState,
    label: SharedString,
    size: f32,
}

impl AgentDot {
    pub fn new(
        id: impl Into<ElementId>,
        state: AgentState,
        label: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            state,
            label: label.into(),
            size: 9.,
        }
    }

    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }
}

impl RenderOnce for AgentDot {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let (shape, tone) = self.state.look();

        StatusDot::new(shape, tone)
            .size(self.size)
            .id(self.id)
            .label(self.label)
    }
}

#[cfg(test)]
mod tests {
    use gpui::AssetSource;

    use super::*;
    use crate::assets::Assets;

    #[test]
    fn every_agent_mark_is_served() {
        for kind in [
            AgentKind::Claude,
            AgentKind::Codex,
            AgentKind::Copilot,
            AgentKind::Cursor,
            AgentKind::Gemini,
            AgentKind::Hermes,
            AgentKind::Opencode,
            AgentKind::Shell,
        ] {
            assert!(matches!(Assets.load(kind.path()), Ok(Some(_))), "{kind:?}");
        }
    }
}
