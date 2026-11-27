use std::collections::VecDeque;

use crate::commands::{
    Captured, control_line, keys_commands, parse_state, paste_commands, pasted, resize_command,
    restore_commands, restore_sequence,
};
use crate::control::{ControlEvent, ControlParser};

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
    Data { bytes: Vec<u8>, replay: bool },
    Exit,
}

enum Step {
    Ignore,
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
    pane: Option<String>,
    ended: bool,
    outbox: Vec<u8>,
    command_line: String,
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
            ended: false,
            outbox: Vec::new(),
            command_line: control_line(&request.tmux, request.cols, request.rows),
        };

        attach.send(&resize_command(request.cols, request.rows), Step::Ignore);

        if request.transient {
            attach.send("set-option destroy-unattached on", Step::Ignore);
        }

        let [history, screen, saved, state] = restore_commands(request.history);

        attach.send(&history, Step::History);
        attach.send(&screen, Step::Screen);
        attach.send(&saved, Step::Saved);
        attach.send(&state, Step::State);

        attach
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
                let state = parse_state(&first.unwrap_or_default())?;

                self.pane = Some(state.pane_id.clone());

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
