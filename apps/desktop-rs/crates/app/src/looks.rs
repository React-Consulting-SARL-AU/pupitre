use contract::schema::ServiceStopResultLoginState as LoginState;
use contract::{Pkgmgr, ProcessState, Project, ProjectState, ServiceState};
use ui::{StatusShape, Tone};

use crate::i18n::Strings;

/// The runtime module whose logo stands for a project; Bun gets none, since Node's mark would name the wrong product.
pub fn runtime_module_of(pkgmgr: Pkgmgr) -> Option<&'static str> {
    match pkgmgr {
        Pkgmgr::Gradle => Some("runtime.java"),
        Pkgmgr::Npm | Pkgmgr::Pnpm => Some("runtime.node"),
        Pkgmgr::Uv => Some("runtime.python"),
        Pkgmgr::Bun | Pkgmgr::Service | Pkgmgr::None => None,
    }
}

/// The shape carries the meaning and the tone only confirms it, so the screen reads in pure greys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    pub shape: StatusShape,
    pub tone: Tone,
}

pub fn project_look(state: ProjectState) -> Look {
    let (shape, tone) = match state {
        ProjectState::Online | ProjectState::External | ProjectState::Service => {
            (StatusShape::Filled, Tone::Ok)
        }
        ProjectState::Down | ProjectState::Failed => (StatusShape::Struck, Tone::Danger),
        ProjectState::Starting => (StatusShape::Breathing, Tone::Warn),
        ProjectState::Stopped => (StatusShape::Empty, Tone::Neutral),
        ProjectState::Partial => (StatusShape::Ringed, Tone::Warn),
    };

    Look { shape, tone }
}

pub fn service_look(state: ServiceState) -> Look {
    let (shape, tone) = match state {
        ServiceState::Running => (StatusShape::Filled, Tone::Ok),
        ServiceState::Failed => (StatusShape::Struck, Tone::Danger),
        ServiceState::Stopped | ServiceState::Unknown => (StatusShape::Empty, Tone::Neutral),
    };

    Look { shape, tone }
}

/// Signed out waits for the reader rather than alarms: the CLI still works, as nobody.
pub fn login_look(state: LoginState, strings: &Strings) -> (Look, &'static str) {
    let words = &strings.state;
    let (shape, tone, word) = match state {
        LoginState::SignedIn => (StatusShape::Filled, Tone::Ok, words.login_signed_in),
        LoginState::SignedOut => (StatusShape::Ringed, Tone::Warn, words.login_signed_out),
        LoginState::Unknown => (StatusShape::Empty, Tone::Neutral, words.login_unknown),
    };

    (Look { shape, tone }, word)
}

/// A module put on the machine with its questions left unanswered waits for the reader, it does not alarm.
pub fn unconfigured_look() -> Look {
    Look {
        shape: StatusShape::Ringed,
        tone: Tone::Warn,
    }
}

pub fn service_word(strings: &Strings, state: ServiceState) -> &'static str {
    let words = &strings.state;

    match state {
        ServiceState::Running => words.service_running,
        ServiceState::Failed => words.service_failed,
        ServiceState::Stopped => words.service_stopped,
        ServiceState::Unknown => words.service_unknown,
    }
}

pub fn process_look(state: ProcessState) -> Look {
    project_look(state.into())
}

/// The state of a project, or that it has none.
pub fn project_word(strings: &Strings, project: &Project) -> &'static str {
    if project.is_bare() {
        strings.state.project_bare
    } else {
        state_word(strings, project.state)
    }
}

pub fn state_word(strings: &Strings, state: ProjectState) -> &'static str {
    let words = &strings.state;

    match state {
        ProjectState::Down => words.project_down,
        ProjectState::External => words.project_external,
        ProjectState::Failed => words.project_failed,
        ProjectState::Online => words.project_online,
        ProjectState::Partial => words.project_partial,
        ProjectState::Service => words.project_service,
        ProjectState::Starting => words.project_starting,
        ProjectState::Stopped => words.project_stopped,
    }
}
