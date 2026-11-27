use contract::schema::{ProbeResultVerdict, ProbeResultVerdictKind};

/// Electron's `ONBOARDING_STEPS`, same order: the agent precedes the catalogue, a bare machine cannot answer `catalog`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    Server,
    Inspection,
    Agent,
    Restore,
    Catalog,
    Config,
    Install,
    Harden,
    Data,
    Done,
}

impl Step {
    pub const ALL: [Self; 10] = [
        Self::Server,
        Self::Inspection,
        Self::Agent,
        Self::Restore,
        Self::Catalog,
        Self::Config,
        Self::Install,
        Self::Harden,
        Self::Data,
        Self::Done,
    ];

    pub fn slug(self) -> &'static str {
        match self {
            Self::Server => "server",
            Self::Inspection => "inspection",
            Self::Agent => "agent",
            Self::Restore => "restore",
            Self::Catalog => "catalog",
            Self::Config => "config",
            Self::Install => "install",
            Self::Harden => "harden",
            Self::Data => "data",
            Self::Done => "done",
        }
    }

    pub fn parse(slug: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|step| step.slug() == slug)
    }

    fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|step| *step == self)
            .unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ServerStage {
    Pick,
    Add,
    Key,
}

impl ServerStage {
    pub const ALL: [Self; 3] = [Self::Pick, Self::Add, Self::Key];
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MachineState {
    /// `None` is Electron's `"closed"`.
    pub step: Option<Step>,
    pub server_id: Option<String>,
    /// Once a module has started the machine has changed, so going back is no longer offered.
    pub installed: bool,
    pub replaying: Option<String>,
    /// Modules an interrupted onboarding still has to install.
    pub remaining: Vec<String>,
    /// Set while the platform does not confirm the usage right: every step holds where it is.
    pub frozen: bool,
    pub backups: bool,
    /// Backup whose configuration the machine took; its data comes back after the hardening.
    pub restored: Option<String>,
    /// Steps actually walked: going back follows it, never the list, since the agent step may be skipped.
    pub trail: Vec<Step>,
}

pub const CLOSED: MachineState = MachineState {
    step: None,
    server_id: None,
    installed: false,
    replaying: None,
    remaining: Vec::new(),
    frozen: false,
    backups: false,
    restored: None,
    trail: Vec::new(),
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    Persist,
    Forget,
    Inspect {
        server_id: String,
    },
    ListBackups,
    AbortRestore {
        server_id: String,
    },
    SendAgent {
        server_id: String,
    },
    StartInstall {
        server_id: String,
        modules: Vec<String>,
    },
    StartHarden {
        server_id: String,
    },
    ReloadReport {
        server_id: String,
    },
    PlatformSync {
        server_id: String,
    },
    ReloadFleet,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Open,
    Begin {
        server_id: String,
    },
    /// An installed server whose root stayed open takes the hardening step again, alone.
    Secure {
        server_id: String,
    },
    ServerChosen {
        server_id: String,
    },
    Inspected,
    NeedsAgent,
    AgentSent,
    BackupsListed {
        any: bool,
    },
    Restored {
        backup_id: String,
    },
    RestoreSkipped,
    DataRestored,
    DataSkipped,
    Chosen,
    Configured,
    Touched,
    Installed,
    Hardened,
    Replay {
        module_id: String,
        carries_secret: bool,
    },
    ReplayConfigured,
    Resume {
        step: Step,
        server_id: Option<String>,
        installed: bool,
        restored: Option<String>,
    },
    ResumeAt {
        step: Step,
        remaining: Vec<String>,
    },
    Back,
    PickAnother,
    ServerLost,
    UsageLost,
    UsageBack,
    Close,
}

impl Event {
    /// The only steps at which this answer is heard; `None` is heard anywhere.
    fn answered_at(&self) -> Option<&'static [Step]> {
        Some(match self {
            Self::AgentSent => &[Step::Agent],
            Self::Chosen => &[Step::Catalog],
            Self::Configured => &[Step::Config],
            Self::DataRestored | Self::DataSkipped => &[Step::Data],
            Self::Hardened => &[Step::Harden],
            Self::RestoreSkipped | Self::Restored { .. } => &[Step::Restore],
            Self::Inspected | Self::NeedsAgent => &[Step::Inspection],
            Self::Installed | Self::Replay { .. } => &[Step::Install],
            Self::PickAnother => &[Step::Server, Step::Inspection],
            Self::ReplayConfigured => &[Step::Config],
            Self::ServerChosen { .. } => &[Step::Server],
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transition {
    pub state: MachineState,
    pub effects: Vec<Effect>,
}

impl Transition {
    fn still(state: &MachineState) -> Self {
        Self {
            state: state.clone(),
            effects: Vec::new(),
        }
    }
}

pub fn planned_steps(state: &MachineState, verdict: Option<&ProbeResultVerdict>) -> Vec<Step> {
    let past_inspection = state
        .step
        .is_some_and(|step| step.index() > Step::Inspection.index());

    let with_agent = if past_inspection {
        state.step == Some(Step::Agent) || state.trail.contains(&Step::Agent)
    } else {
        // An agent that is behind may or may not be updated: its step counts until the reader decides.
        verdict.is_none_or(|verdict| {
            !(verdict.kind == ProbeResultVerdictKind::Managed && verdict.up_to_date != Some(false))
        })
    };

    let with_restore =
        state.backups || state.step == Some(Step::Restore) || state.trail.contains(&Step::Restore);
    let with_data = state.restored.is_some() || state.step == Some(Step::Data);

    Step::ALL
        .into_iter()
        .filter(|step| match step {
            Step::Agent => with_agent,
            Step::Restore => with_restore,
            Step::Data => with_data,
            _ => true,
        })
        .collect()
}

/// Excludes the agent step: a machine resumed past it already runs the agent, so there is nothing to deliver.
pub fn walked_before(step: Step, restored: Option<&str>) -> Vec<Step> {
    Step::ALL[..step.index()]
        .iter()
        .copied()
        .filter(|walked| match walked {
            Step::Agent | Step::Data => false,
            Step::Restore => restored.is_some(),
            _ => true,
        })
        .collect()
}

pub fn can_go_back(state: &MachineState) -> bool {
    !state.installed && state.step.is_some_and(|step| step != Step::Done) && !state.trail.is_empty()
}

fn on_enter(state: &MachineState) -> Vec<Effect> {
    let Some(server_id) = state.server_id.clone() else {
        return Vec::new();
    };

    match state.step {
        Some(Step::Inspection) => vec![Effect::Inspect { server_id }, Effect::ListBackups],
        Some(Step::Agent) => vec![Effect::SendAgent { server_id }],
        Some(Step::Install) => vec![Effect::StartInstall {
            server_id,
            modules: state.remaining.clone(),
        }],
        Some(Step::Harden) => vec![Effect::StartHarden { server_id }],
        _ => Vec::new(),
    }
}

fn move_to(state: MachineState, step: Option<Step>) -> Transition {
    let mut trail = state.trail.clone();

    if let (Some(to), Some(from)) = (step, state.step)
        && to != from
    {
        trail.push(from);
    }

    let next = MachineState {
        step,
        trail,
        ..state
    };

    let mut effects = on_enter(&next);

    effects.push(if step.is_none() {
        Effect::Forget
    } else {
        Effect::Persist
    });

    Transition {
        state: next,
        effects,
    }
}

// A new onboarding forgets the shelf: another attempt's choice is not this one's to inherit.
fn start(state: MachineState, step: Step) -> Transition {
    let moved = move_to(
        MachineState {
            trail: Vec::new(),
            ..state
        },
        Some(step),
    );

    let mut effects = vec![Effect::Forget];

    effects.extend(moved.effects);

    Transition {
        state: MachineState {
            trail: Vec::new(),
            ..moved.state
        },
        effects,
    }
}

pub fn transition(state: &MachineState, event: Event) -> Transition {
    match event {
        Event::UsageLost => {
            return Transition {
                state: MachineState {
                    frozen: true,
                    ..state.clone()
                },
                effects: Vec::new(),
            };
        }
        Event::UsageBack => {
            return Transition {
                state: MachineState {
                    frozen: false,
                    ..state.clone()
                },
                effects: Vec::new(),
            };
        }
        _ => {}
    }

    if state.frozen && !matches!(event, Event::Close | Event::Back) {
        return Transition::still(state);
    }

    if let Some(allowed) = event.answered_at()
        && !state.step.is_some_and(|step| allowed.contains(&step))
    {
        return Transition::still(state);
    }

    let held = state.clone();

    match event {
        Event::Open => start(CLOSED, Step::Server),
        Event::Begin { server_id } => start(
            MachineState {
                server_id: Some(server_id),
                ..CLOSED
            },
            Step::Inspection,
        ),
        Event::Secure { server_id } => start(
            MachineState {
                installed: true,
                server_id: Some(server_id),
                ..CLOSED
            },
            Step::Harden,
        ),
        Event::ServerChosen { server_id } => move_to(
            MachineState {
                server_id: Some(server_id),
                ..held
            },
            Some(Step::Inspection),
        ),
        Event::PickAnother => move_to(
            MachineState {
                server_id: None,
                ..held
            },
            Some(Step::Server),
        ),
        Event::ServerLost => match state.step {
            None | Some(Step::Server) => Transition::still(state),
            Some(Step::Done) => Transition {
                state: CLOSED,
                effects: vec![Effect::Forget],
            },
            Some(_) => start(CLOSED, Step::Server),
        },
        Event::Inspected | Event::AgentSent => after_agent(held),
        Event::NeedsAgent => move_to(held, Some(Step::Agent)),
        Event::BackupsListed { any } => Transition {
            state: MachineState {
                backups: any,
                ..held
            },
            effects: Vec::new(),
        },
        Event::Restored { backup_id } => move_to(
            MachineState {
                restored: Some(backup_id),
                ..held
            },
            Some(Step::Catalog),
        ),
        Event::RestoreSkipped => move_to(held, Some(Step::Catalog)),
        Event::DataRestored | Event::DataSkipped => finish(held),
        Event::Chosen => move_to(held, Some(Step::Config)),
        Event::Configured => move_to(
            MachineState {
                remaining: Vec::new(),
                ..held
            },
            Some(Step::Install),
        ),
        Event::Touched => Transition {
            state: MachineState {
                installed: true,
                ..held
            },
            effects: vec![Effect::Persist],
        },
        Event::Installed => with_sync(move_to(
            MachineState {
                installed: true,
                ..held
            },
            Some(Step::Harden),
        )),
        Event::Hardened => after_hardening(held),
        // The vault is emptied once the secrets leave, so a module carrying one is configured again.
        Event::Replay {
            module_id,
            carries_secret: true,
        } => move_to(
            MachineState {
                replaying: Some(module_id),
                ..held
            },
            Some(Step::Config),
        ),
        Event::Replay { .. } => Transition::still(state),
        Event::ReplayConfigured => move_to(
            MachineState {
                replaying: None,
                ..held
            },
            Some(Step::Install),
        ),
        Event::Back => step_back(held),
        Event::Resume {
            step,
            server_id,
            installed,
            restored,
        } => resume(step, server_id, installed, restored),
        Event::ResumeAt { step, remaining } => {
            let trail = walked_before(step, held.restored.as_deref());
            let moved = move_to(MachineState { remaining, ..held }, Some(step));

            Transition {
                state: MachineState {
                    trail,
                    ..moved.state
                },
                effects: moved.effects,
            }
        }
        // A finished sequence left on the shelf would read as an install stopped half-way.
        Event::Close => Transition {
            effects: if state.step == Some(Step::Done) {
                vec![Effect::Forget]
            } else {
                Vec::new()
            },
            state: MachineState { step: None, ..held },
        },
        Event::UsageLost | Event::UsageBack => Transition::still(state),
    }
}

fn resume(
    step: Step,
    server_id: Option<String>,
    installed: bool,
    restored: Option<String>,
) -> Transition {
    let effects = server_id.clone().map_or_else(Vec::new, |server_id| {
        let mut effects = vec![
            Effect::Inspect {
                server_id: server_id.clone(),
            },
            Effect::ListBackups,
        ];

        // Hardening leaves no report to read back, so resuming on it runs it again.
        if step == Step::Harden {
            effects.push(Effect::StartHarden { server_id });
        }

        effects
    });

    Transition {
        effects,
        state: MachineState {
            installed,
            trail: walked_before(step, restored.as_deref()),
            restored,
            server_id,
            step: Some(step),
            ..CLOSED
        },
    }
}

fn after_agent(state: MachineState) -> Transition {
    let next = if state.backups {
        Step::Restore
    } else {
        Step::Catalog
    };

    move_to(state, Some(next))
}

fn after_hardening(state: MachineState) -> Transition {
    if state.restored.is_some() {
        move_to(state, Some(Step::Data))
    } else {
        finish(state)
    }
}

fn finish(state: MachineState) -> Transition {
    let mut done = with_sync(move_to(state, Some(Step::Done)));

    done.effects.push(Effect::ReloadFleet);
    done
}

// A step walked back to re-runs nothing, except that a taken backup is let go so the choice reopens.
fn step_back(state: MachineState) -> Transition {
    if !can_go_back(&state) {
        return Transition::still(&state);
    }

    let mut trail = state.trail.clone();
    let back = trail.pop();
    let let_go = (back == Some(Step::Restore) && state.restored.is_some())
        .then(|| state.server_id.clone())
        .flatten();

    let mut effects = Vec::new();

    if let Some(server_id) = let_go.clone() {
        effects.push(Effect::AbortRestore { server_id });
    }

    effects.push(Effect::Persist);

    Transition {
        effects,
        state: MachineState {
            restored: if let_go.is_some() {
                None
            } else {
                state.restored.clone()
            },
            step: back,
            trail,
            ..state
        },
    }
}

fn with_sync(mut transition: Transition) -> Transition {
    if let Some(server_id) = transition.state.server_id.clone() {
        transition.effects.push(Effect::PlatformSync { server_id });
    }

    transition
}

#[cfg(test)]
mod tests {
    use contract::schema::ProbeResultVerdictLevel;

    use super::*;

    fn walk(from: &MachineState, events: impl IntoIterator<Item = Event>) -> MachineState {
        events
            .into_iter()
            .fold(from.clone(), |state, event| transition(&state, event).state)
    }

    fn kinds(state: &MachineState, event: Event) -> Vec<&'static str> {
        transition(state, event)
            .effects
            .iter()
            .map(|effect| match effect {
                Effect::Persist => "persist",
                Effect::Forget => "forget",
                Effect::Inspect { .. } => "inspect",
                Effect::ListBackups => "listBackups",
                Effect::AbortRestore { .. } => "abortRestore",
                Effect::SendAgent { .. } => "sendAgent",
                Effect::StartInstall { .. } => "startInstall",
                Effect::StartHarden { .. } => "startHarden",
                Effect::ReloadReport { .. } => "reloadReport",
                Effect::PlatformSync { .. } => "platformSync",
                Effect::ReloadFleet => "reloadFleet",
            })
            .collect()
    }

    fn opened() -> MachineState {
        walk(
            &CLOSED,
            [Event::Begin {
                server_id: "srv-1".into(),
            }],
        )
    }

    fn at(step: Step) -> MachineState {
        MachineState {
            step: Some(step),
            ..opened()
        }
    }

    fn verdict(kind: ProbeResultVerdictKind, up_to_date: Option<bool>) -> ProbeResultVerdict {
        ProbeResultVerdict {
            fixes: Vec::new(),
            kind,
            level: ProbeResultVerdictLevel::Ready,
            reasons: Vec::new(),
            up_to_date,
        }
    }

    fn restored(id: &str) -> Event {
        Event::Restored {
            backup_id: id.into(),
        }
    }

    fn resume(step: Step, installed: bool) -> Event {
        Event::Resume {
            step,
            server_id: Some("srv-1".into()),
            installed,
            restored: None,
        }
    }

    const BACKUP: &str = "20260919T031500Z-7f3a2c";

    fn listed() -> MachineState {
        walk(&opened(), [Event::BackupsListed { any: true }])
    }

    #[test]
    fn asks_for_the_backup_list_on_entering_the_inspection() {
        assert!(
            kinds(
                &CLOSED,
                Event::Begin {
                    server_id: "srv-1".into()
                }
            )
            .contains(&"listBackups")
        );
    }

    #[test]
    fn offers_the_backup_step_only_when_the_organization_has_backups() {
        assert_eq!(
            walk(&opened(), [Event::Inspected]).step,
            Some(Step::Catalog)
        );
        assert_eq!(
            walk(&listed(), [Event::Inspected]).step,
            Some(Step::Restore)
        );
        assert_eq!(
            walk(&listed(), [Event::NeedsAgent, Event::AgentSent]).step,
            Some(Step::Restore)
        );
    }

    #[test]
    fn leads_to_the_catalogue_whether_the_backup_is_taken_or_not() {
        let on_restore = walk(&listed(), [Event::Inspected]);

        let skipped = walk(&on_restore, [Event::RestoreSkipped]);
        let taken = walk(&on_restore, [restored(BACKUP)]);

        assert_eq!(
            (skipped.step, skipped.restored),
            (Some(Step::Catalog), None)
        );
        assert_eq!(
            (taken.step, taken.restored.as_deref()),
            (Some(Step::Catalog), Some(BACKUP))
        );
    }

    #[test]
    fn takes_a_backup_only_from_its_own_step() {
        assert_eq!(
            walk(&opened(), [restored(BACKUP)]).step,
            Some(Step::Inspection)
        );
    }

    #[test]
    fn drops_the_backup_taken_when_going_back_to_choose_it() {
        let taken = walk(&listed(), [Event::Inspected, restored(BACKUP)]);
        let back = transition(&taken, Event::Back);

        assert_eq!(back.state.restored, None);
        assert_eq!(back.state.step, Some(Step::Restore));
        assert!(back.effects.contains(&Effect::AbortRestore {
            server_id: "srv-1".into()
        }));
    }

    #[test]
    fn restores_the_data_after_hardening_then_finishes() {
        let hardened = walk(
            &listed(),
            [
                Event::Inspected,
                restored(BACKUP),
                Event::Chosen,
                Event::Configured,
                Event::Installed,
                Event::Hardened,
            ],
        );

        assert_eq!(hardened.step, Some(Step::Data));

        let effects = kinds(&hardened, Event::DataRestored);

        assert!(effects.contains(&"platformSync") && effects.contains(&"reloadFleet"));
        assert_eq!(walk(&hardened, [Event::DataSkipped]).step, Some(Step::Done));
    }

    #[test]
    fn counts_the_backup_steps_only_when_they_take_place() {
        let steps = planned_steps(
            &MachineState {
                backups: true,
                restored: Some("b".into()),
                step: Some(Step::Catalog),
                trail: vec![Step::Restore],
                ..CLOSED
            },
            None,
        );

        assert!(steps.contains(&Step::Restore) && steps.contains(&Step::Data));
        assert!(
            !planned_steps(
                &MachineState {
                    step: Some(Step::Catalog),
                    ..CLOSED
                },
                None
            )
            .contains(&Step::Data)
        );
    }

    #[test]
    fn goes_from_the_server_to_the_project_the_agent_before_the_catalogue() {
        let events = [
            Event::Open,
            Event::ServerChosen {
                server_id: "srv-1".into(),
            },
            Event::NeedsAgent,
            Event::AgentSent,
            Event::Chosen,
            Event::Configured,
            Event::Installed,
            Event::Hardened,
        ];

        let mut state = CLOSED;
        let mut path = Vec::new();

        for event in events {
            state = transition(&state, event).state;
            path.extend(state.step);
        }

        assert_eq!(
            path,
            vec![
                Step::Server,
                Step::Inspection,
                Step::Agent,
                Step::Catalog,
                Step::Config,
                Step::Install,
                Step::Harden,
                Step::Done,
            ]
        );
    }

    #[test]
    fn goes_to_the_catalogue_when_the_agent_is_already_there() {
        assert_eq!(
            walk(&opened(), [Event::Inspected]).step,
            Some(Step::Catalog)
        );
    }

    #[test]
    fn has_no_path_to_a_step_that_no_response_justifies() {
        assert_eq!(
            walk(&opened(), [Event::Installed]).step,
            Some(Step::Inspection)
        );
        assert_eq!(
            walk(&opened(), [Event::Hardened]).step,
            Some(Step::Inspection)
        );
    }

    #[test]
    fn the_way_back_is_open_as_long_as_nothing_is_installed() {
        let state = walk(&opened(), [Event::Inspected]);

        assert!(can_go_back(&state));
        assert_eq!(walk(&state, [Event::Back]).step, Some(Step::Inspection));
    }

    #[test]
    fn the_way_back_closes_as_soon_as_a_module_has_started() {
        let state = walk(
            &opened(),
            [
                Event::Inspected,
                Event::Chosen,
                Event::Configured,
                Event::Touched,
            ],
        );

        assert!(!can_go_back(&state));
        assert_eq!(walk(&state, [Event::Back]).step, Some(Step::Install));
    }

    #[test]
    fn the_way_back_exists_on_neither_the_first_screen_nor_the_last() {
        assert!(!can_go_back(&walk(&CLOSED, [Event::Open])));
        assert!(!can_go_back(&at(Step::Done)));
    }

    #[test]
    fn going_back_does_not_replay_what_entering_the_step_had_triggered() {
        let on_agent = walk(&opened(), [Event::NeedsAgent]);
        let on_catalog = walk(&on_agent, [Event::AgentSent]);

        assert_eq!(kinds(&on_catalog, Event::Back), vec!["persist"]);
        assert_eq!(kinds(&on_agent, Event::Back), vec!["persist"]);
    }

    #[test]
    fn entering_a_step_reads_places_installs_and_hardens() {
        assert!(kinds(&opened(), Event::NeedsAgent).contains(&"sendAgent"));
        assert!(kinds(&at(Step::Config), Event::Configured).contains(&"startInstall"));
        assert!(kinds(&at(Step::Install), Event::Installed).contains(&"startHarden"));
    }

    #[test]
    fn notifies_the_console_after_the_installation_and_after_hardening() {
        assert!(kinds(&at(Step::Install), Event::Installed).contains(&"platformSync"));
        assert!(kinds(&at(Step::Harden), Event::Hardened).contains(&"platformSync"));
    }

    #[test]
    fn reloads_the_fleet_when_the_onboarding_is_finished() {
        assert!(kinds(&at(Step::Harden), Event::Hardened).contains(&"reloadFleet"));
    }

    #[test]
    fn forgets_the_draft_when_opening_a_new_onboarding() {
        assert!(
            kinds(
                &opened(),
                Event::Begin {
                    server_id: "srv-2".into()
                }
            )
            .contains(&"forget")
        );
    }

    #[test]
    fn a_lost_server_returns_to_the_choice_with_no_machine_and_no_way_back() {
        let state = walk(&opened(), [Event::ServerLost]);

        assert_eq!(state.step, Some(Step::Server));
        assert_eq!(state.server_id, None);
        assert!(!can_go_back(&state));
    }

    #[test]
    fn a_lost_server_gives_the_choice_its_event_back() {
        let lost = walk(&opened(), [Event::ServerLost]);
        let chosen = Event::ServerChosen {
            server_id: "srv-2".into(),
        };

        assert_eq!(walk(&lost, [chosen.clone()]).step, Some(Step::Inspection));
        assert_eq!(walk(&opened(), [chosen]).step, Some(Step::Inspection));
    }

    #[test]
    fn a_lost_server_clears_the_shelf() {
        assert!(kinds(&opened(), Event::ServerLost).contains(&"forget"));
    }

    #[test]
    fn a_lost_server_returns_to_the_choice_even_once_the_machine_was_touched() {
        let state = walk(
            &MachineState {
                installed: true,
                ..at(Step::Install)
            },
            [Event::ServerLost],
        );

        assert_eq!(state.step, Some(Step::Server));
        assert!(!state.installed);
    }

    #[test]
    fn a_lost_server_closes_an_already_finished_sequence() {
        assert_eq!(walk(&at(Step::Done), [Event::ServerLost]).step, None);
    }

    #[test]
    fn leaving_a_finished_sequence_clears_the_shelf() {
        assert!(kinds(&at(Step::Done), Event::Close).contains(&"forget"));
    }

    #[test]
    fn leaving_a_sequence_in_progress_keeps_the_shelf() {
        assert!(!kinds(&at(Step::Config), Event::Close).contains(&"forget"));
    }

    #[test]
    fn a_lost_server_does_not_move_the_choice_already_on_screen() {
        let choosing = walk(&CLOSED, [Event::Open]);

        assert_eq!(
            walk(&choosing, [Event::ServerLost]).step,
            Some(Step::Server)
        );
        assert_eq!(walk(&CLOSED, [Event::ServerLost]).step, None);
    }

    #[test]
    fn a_licence_no_longer_confirmed_freezes_the_step_without_failing_it() {
        let held = walk(&opened(), [Event::UsageLost]);

        assert!(held.frozen);
        assert_eq!(walk(&held, [Event::Inspected]).step, Some(Step::Inspection));
    }

    #[test]
    fn a_frozen_wizard_can_always_be_left() {
        let held = walk(&opened(), [Event::UsageLost]);

        assert_eq!(walk(&held, [Event::Close]).step, None);
    }

    #[test]
    fn a_licence_back_resumes_where_it_was() {
        let back = walk(&opened(), [Event::UsageLost, Event::UsageBack]);

        assert!(!back.frozen);
        assert_eq!(walk(&back, [Event::Inspected]).step, Some(Step::Catalog));
    }

    #[test]
    fn a_replayed_module_with_a_secret_goes_back_through_the_configuration() {
        let state = walk(
            &at(Step::Install),
            [Event::Replay {
                module_id: "db.postgres".into(),
                carries_secret: true,
            }],
        );

        assert_eq!(state.step, Some(Step::Config));
        assert_eq!(state.replaying.as_deref(), Some("db.postgres"));
    }

    #[test]
    fn a_replayed_module_without_a_secret_does_not_move() {
        let state = walk(
            &at(Step::Install),
            [Event::Replay {
                module_id: "runtime.node".into(),
                carries_secret: false,
            }],
        );

        assert_eq!(state.step, Some(Step::Install));
        assert_eq!(state.replaying, None);
    }

    #[test]
    fn a_resumption_returns_to_the_shelf_step_and_rereads_the_machine() {
        let moved = transition(&CLOSED, resume(Step::Config, false));

        assert_eq!(moved.state.step, Some(Step::Config));
        assert_eq!(
            kinds(&CLOSED, resume(Step::Config, false)),
            vec!["inspect", "listBackups"]
        );
    }

    #[test]
    fn a_resumption_starts_on_what_is_missing_and_nothing_else() {
        let state = walk(
            &MachineState {
                server_id: Some("srv-1".into()),
                step: Some(Step::Config),
                ..CLOSED
            },
            [Event::ResumeAt {
                step: Step::Install,
                remaining: vec!["db.postgres".into()],
            }],
        );

        assert_eq!(state.step, Some(Step::Install));
        assert_eq!(state.remaining, vec!["db.postgres".to_owned()]);
    }

    #[test]
    fn a_resumption_relaunches_hardening_when_it_lands_on_that_step() {
        let moved = transition(&CLOSED, resume(Step::Harden, true));

        assert_eq!(moved.state.step, Some(Step::Harden));
        assert!(moved.effects.contains(&Effect::StartHarden {
            server_id: "srv-1".into()
        }));
    }

    #[test]
    fn the_declared_steps_are_the_ones_the_rail_counts() {
        assert_eq!(Step::ALL.len(), 10);
        assert_eq!(Step::ALL[0], Step::Server);
        assert_eq!(Step::ALL[9], Step::Done);
    }

    #[test]
    fn counts_the_agent_as_long_as_nothing_says_it_is_already_there() {
        let on_server = MachineState {
            step: Some(Step::Server),
            ..CLOSED
        };
        let on_inspection = MachineState {
            step: Some(Step::Inspection),
            trail: vec![Step::Server],
            ..CLOSED
        };

        assert_eq!(
            planned_steps(&on_server, None),
            Step::ALL
                .into_iter()
                .filter(|step| *step != Step::Restore && *step != Step::Data)
                .collect::<Vec<_>>()
        );
        assert!(
            planned_steps(
                &on_inspection,
                Some(&verdict(ProbeResultVerdictKind::Bare, None))
            )
            .contains(&Step::Agent)
        );
    }

    #[test]
    fn removes_the_agent_from_a_managed_up_to_date_machine_before_entering_it() {
        let on_inspection = MachineState {
            step: Some(Step::Inspection),
            trail: vec![Step::Server],
            ..CLOSED
        };
        let steps = planned_steps(
            &on_inspection,
            Some(&verdict(ProbeResultVerdictKind::Managed, Some(true))),
        );

        assert!(!steps.contains(&Step::Agent));
        assert_eq!(steps.len(), 7);
    }

    #[test]
    fn keeps_the_agent_of_a_managed_machine_that_is_behind() {
        let on_inspection = MachineState {
            step: Some(Step::Inspection),
            trail: vec![Step::Server],
            ..CLOSED
        };

        assert!(
            planned_steps(
                &on_inspection,
                Some(&verdict(ProbeResultVerdictKind::Managed, Some(false)))
            )
            .contains(&Step::Agent)
        );
    }

    #[test]
    fn follows_the_trail_once_the_inspection_has_passed() {
        let skipped = walk(&opened(), [Event::Inspected]);
        let walked = walk(&opened(), [Event::NeedsAgent, Event::AgentSent]);

        assert!(
            !planned_steps(&skipped, Some(&verdict(ProbeResultVerdictKind::Bare, None)))
                .contains(&Step::Agent)
        );
        assert!(
            planned_steps(
                &walked,
                Some(&verdict(ProbeResultVerdictKind::Managed, Some(true)))
            )
            .contains(&Step::Agent)
        );
        assert_eq!(
            planned_steps(&skipped, None)
                .iter()
                .position(|step| *step == Step::Catalog),
            Some(2)
        );
    }

    #[test]
    fn the_trail_of_a_resumption_is_rebuilt_up_to_the_step_the_agent_aside() {
        assert_eq!(
            walked_before(Step::Config, None),
            vec![Step::Server, Step::Inspection, Step::Catalog]
        );
        assert_eq!(
            walked_before(Step::Agent, None),
            vec![Step::Server, Step::Inspection]
        );
        assert!(walked_before(Step::Server, None).is_empty());
    }

    #[test]
    fn a_resumption_before_the_installation_can_go_back() {
        let state = transition(&CLOSED, resume(Step::Config, false)).state;

        assert!(can_go_back(&state));

        let back = walk(&state, [Event::Back]);

        assert_eq!(back.step, Some(Step::Catalog));
        assert_eq!(back.trail, vec![Step::Server, Step::Inspection]);
    }

    #[test]
    fn a_resumption_follows_the_step_the_reread_machine_imposes() {
        let state = walk(
            &transition(&CLOSED, resume(Step::Config, false)).state,
            [Event::ResumeAt {
                step: Step::Agent,
                remaining: Vec::new(),
            }],
        );

        assert_eq!(state.step, Some(Step::Agent));
        assert_eq!(state.trail, vec![Step::Server, Step::Inspection]);
    }

    #[test]
    fn a_resumption_after_the_installation_cannot_go_back() {
        let state = transition(&CLOSED, resume(Step::Harden, true)).state;

        assert!(!can_go_back(&state));
    }

    #[test]
    fn securing_an_installed_server_opens_the_security_step_and_launches_it() {
        let secure = Event::Secure {
            server_id: "srv-1".into(),
        };
        let moved = transition(&CLOSED, secure);

        assert!(moved.state.installed);
        assert_eq!(moved.state.server_id.as_deref(), Some("srv-1"));
        assert_eq!(moved.state.step, Some(Step::Harden));
        assert!(moved.effects.contains(&Effect::StartHarden {
            server_id: "srv-1".into()
        }));
        assert!(!can_go_back(&moved.state));
    }

    #[test]
    fn securing_again_relaunches_from_the_end_of_an_onboarding() {
        let secure = || Event::Secure {
            server_id: "srv-1".into(),
        };
        let done = walk(&transition(&CLOSED, secure()).state, [Event::Hardened]);

        assert_eq!(done.step, Some(Step::Done));
        assert!(kinds(&done, secure()).contains(&"startHarden"));
        assert_eq!(walk(&done, [secure()]).step, Some(Step::Harden));
    }
}
