use std::time::{Duration, Instant};

pub use ui::AgentState;

const STREAM: Duration = Duration::from_millis(1200);
const ASLEEP: Duration = Duration::from_secs(5 * 60);
/// Below this, it is a keystroke echo or a redraw, not work.
const MINIMUM_WORK: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsoleKind {
    Shell,
    Process,
    Agent,
}

/// Read from the pipe, never the screen: the layouts of Claude and Codex change at every redesign.
#[derive(Debug, Clone)]
pub struct Activity {
    kind: ConsoleKind,
    seen_at: Instant,
    last_byte_at: Instant,
    burst: usize,
    since_keystroke: usize,
    pub bell: bool,
    pub finished: bool,
}

impl Activity {
    pub fn new(kind: ConsoleKind, now: Instant) -> Self {
        Self {
            kind,
            seen_at: now,
            last_byte_at: now,
            burst: 0,
            since_keystroke: 0,
            bell: false,
            finished: false,
        }
    }

    /// tmux redraws its status line on its own: counted as work, it would keep a session from ever sleeping.
    pub fn note_output(&mut self, bytes: usize, now: Instant) {
        let quiet = now.saturating_duration_since(self.last_byte_at) > STREAM;
        let counted = self.burst >= MINIMUM_WORK && !quiet;

        self.burst = if quiet { bytes } else { self.burst + bytes };
        self.last_byte_at = now;

        if self.burst < MINIMUM_WORK {
            return;
        }

        self.seen_at = now;
        self.since_keystroke += if counted { bytes } else { self.burst };
    }

    pub fn note_keystroke(&mut self, now: Instant) {
        self.bell = false;
        self.since_keystroke = 0;
        self.burst = 0;
        self.seen_at = now;
        self.last_byte_at = now;
    }

    /// The bell is not guaranteed, so an agent that produced output then went quiet is waiting too; not a shell nor a process.
    pub fn state(&self, now: Instant) -> AgentState {
        if self.finished {
            return AgentState::Finished;
        }

        let silence = now.saturating_duration_since(self.seen_at);

        if silence < STREAM {
            return AgentState::Working;
        }

        if self.kind == ConsoleKind::Agent && (self.bell || self.since_keystroke > MINIMUM_WORK) {
            return AgentState::Attention;
        }

        if silence > ASLEEP {
            AgentState::Asleep
        } else {
            AgentState::Idle
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);
    const MINUTE: Duration = Duration::from_secs(60);
    const BANNER: usize = 120;
    const OUTPUT: usize = 4000;

    fn opened(kind: ConsoleKind) -> (Activity, Instant) {
        let start = Instant::now();

        (Activity::new(kind, start), start)
    }

    #[test]
    fn works_while_output_flows_then_stops() {
        let (mut session, start) = opened(ConsoleKind::Shell);

        session.note_output(OUTPUT, start + SECOND);

        assert_eq!(session.state(start + SECOND), AgentState::Working);
        assert_eq!(session.state(start + 3 * SECOND), AgentState::Idle);
    }

    #[test]
    fn counts_thin_output_as_work_as_long_as_it_continues() {
        let (mut session, start) = opened(ConsoleKind::Shell);

        for tick in 1..=4 {
            session.note_output(60, start + tick * SECOND);
        }

        assert_eq!(session.state(start + 4 * SECOND), AgentState::Working);
    }

    #[test]
    fn does_not_take_tmuxs_banner_for_work_and_still_goes_idle() {
        let (mut session, start) = opened(ConsoleKind::Shell);
        let mut now = start;

        for tick in 1..=40 {
            now = start + tick * 15 * SECOND;
            session.note_output(BANNER, now);
        }

        assert_eq!(session.state(now), AgentState::Asleep);
    }

    #[test]
    fn stays_awake_under_the_readers_hand_with_nothing_displayed() {
        let (mut session, start) = opened(ConsoleKind::Shell);
        let typed = start + 10 * MINUTE;

        session.note_keystroke(typed);

        assert_eq!(session.state(typed + 2 * SECOND), AgentState::Idle);
    }

    #[test]
    fn an_agent_calls_when_it_rang_the_bell() {
        let (mut session, start) = opened(ConsoleKind::Agent);

        session.bell = true;

        assert_eq!(session.state(start + 5 * SECOND), AgentState::Attention);
    }

    #[test]
    fn an_agent_calls_when_it_wrote_then_went_quiet_without_a_bell() {
        let (mut session, start) = opened(ConsoleKind::Agent);

        session.note_output(OUTPUT, start + SECOND);

        assert_eq!(session.state(start + 5 * SECOND), AgentState::Attention);
    }

    #[test]
    fn an_agent_does_not_call_for_tmuxs_banner_alone() {
        let (mut session, start) = opened(ConsoleKind::Agent);

        session.note_output(BANNER, start + 15 * SECOND);
        session.note_output(BANNER, start + 30 * SECOND);

        assert_eq!(session.state(start + 35 * SECOND), AgentState::Idle);
    }

    #[test]
    fn an_agent_goes_quiet_once_the_reader_has_answered() {
        let (mut session, start) = opened(ConsoleKind::Agent);

        session.note_output(OUTPUT, start + SECOND);
        session.note_keystroke(start + 2 * SECOND);

        assert_eq!(session.state(start + 5 * SECOND), AgentState::Idle);
    }

    #[test]
    fn says_the_process_is_gone_whatever_it_wrote() {
        let (mut session, start) = opened(ConsoleKind::Agent);

        session.finished = true;

        assert_eq!(session.state(start), AgentState::Finished);
    }
}
