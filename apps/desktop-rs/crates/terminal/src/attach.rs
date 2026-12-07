use std::collections::VecDeque;
use std::time::Instant;

use crate::commands::{
    Captured, continue_command, control_line, is_own_paste, keys_commands, parse_state,
    paste_commands, pasted, pause_after_command, resize_command, restore_commands,
    restore_sequence, show_buffer_command,
};
use crate::control::{ControlEvent, ControlParser};
use crate::flow::Flow;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachRequest {
    pub tmux: String,
    pub cols: u16,
    pub rows: u16,
    pub history: u32,
    pub transient: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AttachEvent {
    Data {
        bytes: Vec<u8>,
        replay: bool,
    },
    /// A program on the server copied this into a tmux buffer (turbo's `c`, `tmux load-buffer -w`).
    Copied {
        text: String,
    },
    Exit,
}

enum Step {
    Ignore,
    Copied,
    History,
    Screen,
    Saved,
    State,
}

/// One tmux control client, without the transport: the caller writes `take_outbox` to the ssh stdin and hands back its stdout.
pub struct Attach {
    parser: ControlParser,
    pending: VecDeque<Step>,
    history: Vec<String>,
    screen: Vec<String>,
    saved: Vec<String>,
    /// The pane drawn from; `None` while its screen is being captured.
    pane: Option<String>,
    /// The pane followed, kept through a recapture.
    followed: Option<String>,
    ended: bool,
    outbox: Vec<u8>,
    command_line: String,
    history_lines: u32,
    flow: Flow,
}

fn text(lines: Vec<Vec<u8>>) -> Vec<String> {
    lines
        .into_iter()
        .map(|line| String::from_utf8_lossy(&line).into_owned())
        .collect()
}

impl Attach {
    pub fn new(request: &AttachRequest) -> Self {
        let mut attach = Self {
            parser: ControlParser::new(),
            pending: VecDeque::new(),
            history: Vec::new(),
            screen: Vec::new(),
            saved: Vec::new(),
            pane: None,
            followed: None,
            ended: false,
            outbox: Vec::new(),
            command_line: control_line(&request.tmux, request.cols, request.rows),
            history_lines: request.history,
            flow: Flow::default(),
        };

        attach.send(&resize_command(request.cols, request.rows), Step::Ignore);

        if request.transient {
            attach.send("set-option destroy-unattached on", Step::Ignore);
        }

        attach.restore();
        attach
    }

    /// Captures, then the screen drawn from them once the last answer is in: until then the pane's output is
    /// already in what they return, so it is dropped rather than played twice.
    fn restore(&mut self) {
        let [history, screen, saved, state] = restore_commands(self.history_lines);

        self.pane = None;
        self.send(&history, Step::History);
        self.send(&screen, Step::Screen);
        self.send(&saved, Step::Saved);
        self.send(&state, Step::State);
    }

    /// The remote command ssh runs, `tmux -u -C …`.
    pub fn command_line(&self) -> &str {
        &self.command_line
    }

    pub fn pane(&self) -> Option<&str> {
        self.pane.as_deref()
    }

    pub fn is_ended(&self) -> bool {
        self.ended
    }

    pub fn take_outbox(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.outbox)
    }

    fn send(&mut self, command: &str, step: Step) {
        if self.ended {
            return;
        }

        self.pending.push_back(step);
        self.outbox.extend_from_slice(command.as_bytes());
        self.outbox.push(b'\n');
    }

    pub fn receive(&mut self, chunk: &[u8]) -> Vec<AttachEvent> {
        self.parser
            .feed(chunk)
            .into_iter()
            .filter_map(|event| self.handle(event))
            .collect()
    }

    /// The same, weighing the stream: on a link too slow for it, tmux is asked to pause the pane rather than queue.
    pub fn receive_at(&mut self, chunk: &[u8], now: Instant) -> Vec<AttachEvent> {
        if let Some(on) = self.flow.note(chunk.len(), now) {
            self.send(&pause_after_command(on), Step::Ignore);
        }

        self.receive(chunk)
    }

    /// ssh's and tmux's own words (an unreachable host, a missing session) belong on the screen.
    pub fn stderr(&self, chunk: &[u8]) -> AttachEvent {
        let mut bytes = Vec::with_capacity(chunk.len());

        for &byte in chunk {
            if byte == b'\n' && bytes.last() != Some(&b'\r') {
                bytes.push(b'\r');
            }

            bytes.push(byte);
        }

        AttachEvent::Data {
            bytes,
            replay: false,
        }
    }

    fn handle(&mut self, event: ControlEvent) -> Option<AttachEvent> {
        match event {
            ControlEvent::Exit { .. } => {
                self.ended = true;

                Some(AttachEvent::Exit)
            }
            ControlEvent::Reply {
                ours: true,
                ok,
                lines,
            } => {
                let step = self.pending.pop_front()?;

                self.answered(step, ok, lines)
            }
            // tmux dropped what it held for us: it goes on, and the screen is drawn again from its captures.
            ControlEvent::Notification { name, arguments }
                if name == "pause" && arguments.first() == self.followed.as_ref() =>
            {
                let pane = arguments.into_iter().next()?;
                let drawing = self.pane.is_some();

                self.send(&continue_command(&pane), Step::Ignore);

                if drawing {
                    self.restore();
                }

                None
            }
            ControlEvent::Notification { name, arguments } if name == "paste-buffer-changed" => {
                let buffer = arguments
                    .into_iter()
                    .next()
                    .filter(|buffer| !is_own_paste(buffer))?;

                self.send(&show_buffer_command(&buffer), Step::Copied);

                None
            }
            // Until the screen is drawn, every byte is already in what the captures return.
            ControlEvent::Output { pane, data } if self.pane.as_deref() == Some(pane.as_str()) => {
                Some(AttachEvent::Data {
                    bytes: data,
                    replay: false,
                })
            }
            _ => None,
        }
    }

    fn answered(&mut self, step: Step, ok: bool, lines: Vec<Vec<u8>>) -> Option<AttachEvent> {
        match step {
            Step::Ignore => None,
            // tmux prints the buffer raw and ends it with one newline of its own.
            Step::Copied => ok.then(|| AttachEvent::Copied {
                text: text(lines).join("\n"),
            }),
            Step::History => {
                self.history = text(lines);

                None
            }
            Step::Screen => {
                self.screen = text(lines);

                None
            }
            Step::Saved => {
                self.saved = if ok { text(lines) } else { Vec::new() };

                None
            }
            Step::State => {
                let first = lines
                    .first()
                    .map(|line| String::from_utf8_lossy(line).into_owned());
                let Some(state) = parse_state(&first.unwrap_or_default()) else {
                    self.pane = self.followed.clone();

                    return None;
                };

                self.pane = Some(state.pane_id.clone());
                self.followed = Some(state.pane_id.clone());

                let sequence = restore_sequence(&Captured {
                    history: std::mem::take(&mut self.history),
                    screen: std::mem::take(&mut self.screen),
                    saved: std::mem::take(&mut self.saved),
                    state,
                });

                Some(AttachEvent::Data {
                    bytes: sequence.into_bytes(),
                    replay: true,
                })
            }
        }
    }

    pub fn write(&mut self, data: &[u8]) {
        let text = std::str::from_utf8(data)
            .ok()
            .and_then(pasted)
            .map(str::to_owned);
        let commands = match text {
            Some(text) => paste_commands(&text),
            None => keys_commands(data),
        };

        for command in commands {
            self.send(&command, Step::Ignore);
        }
    }

    pub fn resize(&mut self, cols: u16, rows: u16) {
        self.send(&resize_command(cols, rows), Step::Ignore);
    }

    pub fn clear_history(&mut self) {
        self.send("clear-history", Step::Ignore);
    }

    pub fn end(&mut self) {
        self.ended = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::{Screen, Size};

    fn request() -> AttachRequest {
        AttachRequest {
            tmux: "new-session -A -s shell-web-t1".into(),
            cols: 20,
            rows: 3,
            history: 1000,
            transient: false,
        }
    }

    fn state_line(pane: &str) -> String {
        format!("{pane}|0|2|1|1|0|0|0|0|0|0|0|0|1|0|0|2|3")
    }

    /// What tmux 3.4 answers to the attach, recorded and trimmed to a three-row pane.
    fn recorded() -> String {
        [
            "%begin 1 10 0",
            "%end 1 10 0",
            "%output %4 ignored before the screen",
            "%begin 1 11 1",
            "%end 1 11 1",
            "%begin 1 12 1",
            "old",
            "%end 1 12 1",
            "%begin 1 13 1",
            "$ ls",
            "a b",
            "$",
            "%end 1 13 1",
            "%begin 1 14 1",
            "no alternate screen",
            "%error 1 14 1",
            "%begin 1 15 1",
            &state_line("%4"),
            "%end 1 15 1",
            "%output %4 \\033[2;1Hc",
            "%output %9 another pane",
            "",
        ]
        .join("\n")
    }

    #[test]
    fn asks_for_size_captures_and_modes_in_order() {
        let mut attach = Attach::new(&request());
        let outbox = String::from_utf8(attach.take_outbox()).expect("commands are text");
        let commands: Vec<&str> = outbox.lines().collect();

        assert_eq!(
            attach.command_line(),
            "tmux -u -C new-session -x 20 -y 3 -A -s shell-web-t1"
        );
        assert_eq!(commands[0], "refresh-client -C 20,3");
        assert_eq!(commands[1], "capture-pane -p -e -J -S -1000 -E -1");
        assert!(commands[4].starts_with("display-message -p \"#{pane_id}"));
        assert_eq!(commands.len(), 5);
    }

    #[test]
    fn draws_the_screen_once_the_modes_are_in_then_follows_only_its_pane() {
        let mut attach = Attach::new(&request());
        let events = attach.receive(recorded().as_bytes());
        let mut screen = Screen::new(Size { cols: 20, rows: 3 });

        assert_eq!(events.len(), 2);
        assert!(matches!(events[0], AttachEvent::Data { replay: true, .. }));

        for event in &events {
            if let AttachEvent::Data { bytes, .. } = event {
                screen.feed(bytes);
            }
        }

        assert_eq!(attach.pane(), Some("%4"));
        assert_eq!(screen.lines(), ["old", "$ ls", "c b", "$"]);
    }

    #[test]
    fn a_paused_pane_goes_on_and_is_drawn_again_from_its_captures_without_doubles() {
        let mut attach = Attach::new(&request());
        let mut screen = Screen::new(Size { cols: 20, rows: 3 });
        let play = |events: Vec<AttachEvent>, screen: &mut Screen| {
            for event in events {
                if let AttachEvent::Data { bytes, .. } = event {
                    screen.feed(&bytes);
                }
            }
        };

        play(attach.receive(recorded().as_bytes()), &mut screen);
        attach.take_outbox();
        play(
            attach.receive(b"%extended-output %4 1100 : yyyy\r\n%pause %4\n"),
            &mut screen,
        );

        let outbox = String::from_utf8(attach.take_outbox()).expect("commands are text");
        let commands: Vec<&str> = outbox.lines().collect();

        assert_eq!(commands[0], "refresh-client -A '%4:continue'");
        assert_eq!(commands[1], "capture-pane -p -e -J -S -1000 -E -1");
        assert_eq!(commands.len(), 5);
        assert_eq!(attach.pane(), None);

        let answers = [
            "%begin 2 1 1",
            "%end 2 1 1",
            "%output %4 already in the capture",
            "%begin 2 2 1",
            "old",
            "%end 2 2 1",
            "%begin 2 3 1",
            "y",
            "$ echo ok",
            "ok",
            "%end 2 3 1",
            "%begin 2 4 1",
            "%error 2 4 1",
            "%begin 2 5 1",
            "%4|0|2|2|1|0|0|0|0|0|0|0|0|1|0|0|2|3",
            "%end 2 5 1",
            "%extended-output %4 0 : !",
            "",
        ]
        .join("\n");

        play(attach.receive(answers.as_bytes()), &mut screen);

        assert_eq!(attach.pane(), Some("%4"));
        assert_eq!(screen.lines(), ["old", "y", "$ echo ok", "ok!"]);
    }

    #[test]
    fn sends_a_paste_through_a_buffer_and_keys_as_bytes() {
        let mut attach = Attach::new(&request());

        attach.take_outbox();
        attach.write(b"\x1b[200~ls\x1b[201~");
        attach.write(b"\x03");

        assert_eq!(
            String::from_utf8(attach.take_outbox()).expect("commands are text"),
            "set-buffer -b pupitre-paste \"ls\"\npaste-buffer -p -r -d -b pupitre-paste\nsend-keys -H 03\n"
        );
    }

    #[test]
    fn hands_over_what_a_program_copied_into_a_tmux_buffer_but_not_its_own_paste() {
        let mut attach = Attach::new(&request());

        attach.receive(recorded().as_bytes());
        attach.take_outbox();

        assert!(
            attach
                .receive(b"%paste-buffer-changed pupitre-paste\n")
                .is_empty()
        );
        assert!(attach.take_outbox().is_empty());

        attach.receive(b"%paste-buffer-changed buffer3\n");

        assert_eq!(
            String::from_utf8(attach.take_outbox()).expect("commands are text"),
            "show-buffer -b \"buffer3\"\n"
        );
        assert_eq!(
            attach.receive("%begin 3 1 1\n$ vp dev\nété\n\n%end 3 1 1\n".as_bytes()),
            [AttachEvent::Copied {
                text: "$ vp dev\nété\n".into()
            }]
        );
    }

    #[test]
    fn stops_sending_once_tmux_has_exited() {
        let mut attach = Attach::new(&request());

        attach.take_outbox();

        assert_eq!(attach.receive(b"%exit\n"), [AttachEvent::Exit]);

        attach.resize(80, 24);

        assert!(attach.take_outbox().is_empty());
    }

    #[test]
    fn puts_sshs_own_words_on_the_screen_line_by_line() {
        let attach = Attach::new(&request());

        assert_eq!(
            attach.stderr(b"no route\nto host\r\n"),
            AttachEvent::Data {
                bytes: b"no route\r\nto host\r\n".to_vec(),
                replay: false
            }
        );
    }
}
