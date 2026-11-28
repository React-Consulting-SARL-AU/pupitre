use std::collections::HashSet;
use std::io::{BufRead, BufReader, Write};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use agent_client::{Refusal, Spawned};

use crate::session::TmuxLauncher;

const PANE: &str = "%1";
const PROMPT: &str = "dev@demo:~/projects/atelier$ ";
const INPUT_MARK: &str = "\x1b]133;B\x07";
const COMMAND_MARK: &str = "\x1b]133;C\x07";
const DIR_MARK: &str = "\x1b]7;file://demo/home/dev/projects/atelier\x07";
const CONTROL: &str = "tmux -u -C ";

/// A scripted tmux control peer for `--demo` and tests: it answers the attach and runs a pretend shell.
pub struct FakeTmux {
    rows: u16,
    number: u32,
    line: String,
    pasted: String,
}

/// Reverses `commands::tmux_quoted`: what a `set-buffer` carried.
fn unquoted(text: &str) -> String {
    let inner = text
        .strip_prefix('"')
        .and_then(|text| text.strip_suffix('"'))
        .unwrap_or(text);
    let mut out = Vec::new();
    let mut bytes = inner.bytes().peekable();

    while let Some(byte) = bytes.next() {
        if byte != b'\\' {
            out.push(byte);

            continue;
        }

        let digits: Vec<u8> = (0..3)
            .map_while(|_| bytes.next_if(u8::is_ascii_digit))
            .collect();

        match u8::from_str_radix(&String::from_utf8_lossy(&digits), 8) {
            Ok(value) if digits.len() == 3 => out.push(value),
            _ => out.extend(bytes.next()),
        }
    }

    String::from_utf8_lossy(&out).into_owned()
}

fn size_in(remote: &str) -> Option<u16> {
    let mut words = remote.split(' ');

    words.find(|word| *word == "-y")?;
    words.next()?.parse().ok()
}

fn escaped(text: &str) -> String {
    let mut out = Vec::with_capacity(text.len());

    for byte in text.bytes() {
        if byte < b' ' || byte == b'\\' {
            out.extend_from_slice(format!("\\{byte:03o}").as_bytes());
        } else {
            out.push(byte);
        }
    }

    String::from_utf8_lossy(&out).into_owned()
}

fn output(text: &str) -> String {
    format!("%output {PANE} {}\n", escaped(text))
}

fn run(command: &str) -> String {
    match command.trim() {
        "" => String::new(),
        "ls" => "\x1b[1;34mapp\x1b[0m  \x1b[1;34mpublic\x1b[0m  package.json  README.md\r\n".into(),
        "pwd" => "/home/dev/projects/atelier\r\n".into(),
        "git status" => {
            "On branch \x1b[32mmain\x1b[0m\r\nnothing to commit, working tree clean\r\n".into()
        }
        other => format!("{other}: command not found\r\n"),
    }
}

impl FakeTmux {
    pub fn new(rows: u16) -> Self {
        Self {
            rows,
            number: 0,
            line: String::new(),
            pasted: String::new(),
        }
    }

    fn reply(&mut self, ok: bool, body: &[String]) -> String {
        self.number += 1;

        let close = if ok { "%end" } else { "%error" };
        let mut reply = format!("%begin 1 {} 1\n", self.number);

        for line in body {
            reply.push_str(line);
            reply.push('\n');
        }

        reply.push_str(&format!("{close} 1 {} 1\n", self.number));

        reply
    }

    fn keys(&mut self, hex: &str) -> String {
        let bytes: Vec<u8> = hex
            .split(' ')
            .filter_map(|pair| u8::from_str_radix(pair, 16).ok())
            .collect();

        self.typed(&String::from_utf8_lossy(&bytes))
    }

    fn typed(&mut self, text: &str) -> String {
        let mut echoed = String::new();

        for character in text.chars() {
            match character {
                '\r' => {
                    let command = std::mem::take(&mut self.line);

                    echoed.push_str(COMMAND_MARK);
                    echoed.push_str("\r\n");
                    echoed.push_str(&run(&command));
                    echoed.push_str(PROMPT);
                    echoed.push_str(INPUT_MARK);
                }
                '\x7f' => {
                    if self.line.pop().is_some() {
                        echoed.push_str("\x08 \x08");
                    }
                }
                '\x03' => {
                    self.line.clear();
                    echoed.push_str("^C\r\n");
                    echoed.push_str(PROMPT);
                    echoed.push_str(INPUT_MARK);
                }
                printable if !printable.is_control() => {
                    self.line.push(printable);
                    echoed.push(printable);
                }
                _ => {}
            }
        }

        if echoed.is_empty() {
            String::new()
        } else {
            output(&echoed)
        }
    }

    /// Takes what the client wrote, returns what tmux would print back.
    pub fn answer(&mut self, written: &[u8]) -> Vec<u8> {
        let mut stream = String::new();

        for command in String::from_utf8_lossy(written).lines() {
            if let Some(size) = command.strip_prefix("refresh-client -C ")
                && let Some(rows) = size.split(',').nth(1).and_then(|rows| rows.parse().ok())
            {
                self.rows = rows;
            }

            if let Some(rest) = command.strip_prefix("set-buffer -b ") {
                let quoted = rest.split_once(' ').map_or("", |(_, quoted)| quoted);
                let quoted = quoted.strip_prefix("-a ").unwrap_or(quoted);

                self.pasted.push_str(&unquoted(quoted));
            }

            let echoed = if let Some(hex) = command.strip_prefix("send-keys -H ") {
                Some(self.keys(hex))
            } else if command.starts_with("paste-buffer") {
                let pasted = std::mem::take(&mut self.pasted);

                Some(self.typed(&pasted))
            } else {
                None
            };
            let reply = if command.starts_with("capture-pane -p -e -N -a") {
                self.reply(false, &["no alternate screen".into()])
            } else if command.starts_with("capture-pane -p -e -N") {
                let mut screen = vec![PROMPT.trim_end().to_owned()];

                screen.resize(usize::from(self.rows), String::new());
                self.reply(true, &screen)
            } else if command.starts_with("display-message -p") {
                let last = self.rows.saturating_sub(1);
                let cursor = PROMPT.chars().count();
                let reply = self.reply(
                    true,
                    &[format!(
                        "{PANE}|0|{cursor}|0|1|0|0|0|0|0|0|0|0|1|0|0|{last}|{}",
                        self.rows
                    )],
                );

                // The `.zshrc` block marks the prompt it drew, as a reattach finds it.
                format!("{reply}{}", output(&format!("{DIR_MARK}{INPUT_MARK}")))
            } else {
                self.reply(true, &[])
            };

            stream.push_str(&reply);
            stream.push_str(&echoed.unwrap_or_default());
        }

        stream.into_bytes()
    }
}

/// Answers every launch with a `FakeTmux` over in-memory pipes, for the servers it was told about.
pub struct FakeLauncher {
    servers: HashSet<String>,
    launched: Arc<Mutex<Vec<String>>>,
}

impl Default for FakeLauncher {
    fn default() -> Self {
        Self::new(["demo"])
    }
}

fn serve(remote: &str, stdin: std::io::PipeReader, mut stdout: std::io::PipeWriter) {
    let Some(_) = remote.strip_prefix(CONTROL) else {
        return;
    };
    let mut peer = FakeTmux::new(size_in(remote).unwrap_or(24));

    for line in BufReader::new(stdin).lines() {
        let Ok(line) = line else {
            break;
        };
        let answer = peer.answer(format!("{line}\n").as_bytes());

        if stdout.write_all(&answer).is_err() {
            return;
        }
    }

    stdout.write_all(b"%exit\n").ok();
}

impl FakeLauncher {
    pub fn new<'a>(servers: impl IntoIterator<Item = &'a str>) -> Self {
        Self {
            servers: servers.into_iter().map(str::to_owned).collect(),
            launched: Arc::default(),
        }
    }

    /// Every launch so far, as `server: remote`.
    pub fn launched(&self) -> Vec<String> {
        self.launched
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl TmuxLauncher for FakeLauncher {
    fn launch(&self, server: &str, remote: &str) -> Result<Spawned, Refusal> {
        if !self.servers.contains(server) {
            return Err(Refusal::UnknownServer);
        }

        let dropped = |error: std::io::Error| Refusal::Dropped {
            detail: error.to_string(),
        };
        let (stdin_reader, stdin_writer) = std::io::pipe().map_err(dropped)?;
        let (stdout_reader, stdout_writer) = std::io::pipe().map_err(dropped)?;
        let (stderr_reader, _) = std::io::pipe().map_err(dropped)?;
        let remote = remote.to_owned();

        self.launched
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(format!("{server}: {remote}"));
        thread::spawn(move || serve(&remote, stdin_reader, stdout_writer));

        Ok(Spawned {
            stdin: Box::new(stdin_writer),
            stdout: Box::new(stdout_reader),
            stderr: Box::new(stderr_reader),
            kill: Box::new(|| {}),
            reap: Box::new(|| {}),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attach::{Attach, AttachEvent, AttachRequest};
    use crate::screen::{Screen, Size};

    fn shown(attach: &mut Attach, peer: &mut FakeTmux, screen: &mut Screen) {
        let written = attach.take_outbox();

        for event in attach.receive(&peer.answer(&written)) {
            if let AttachEvent::Data { bytes, .. } = event {
                screen.feed(&bytes);
            }
        }
    }

    #[test]
    fn attaches_types_and_runs_a_command_end_to_end() {
        let mut attach = Attach::new(&AttachRequest {
            tmux: "new-session -A -s shell-atelier-t1".into(),
            cols: 60,
            rows: 6,
            history: 1000,
            transient: false,
        });
        let mut peer = FakeTmux::new(6);
        let mut screen = Screen::new(Size { cols: 60, rows: 6 });

        shown(&mut attach, &mut peer, &mut screen);

        assert_eq!(screen.row_text(0), PROMPT.trim_end());
        assert_eq!(screen.cursor(), (PROMPT.chars().count(), 0));

        attach.write(b"pwd\r");
        shown(&mut attach, &mut peer, &mut screen);

        assert_eq!(screen.row_text(0), format!("{PROMPT}pwd"));
        assert_eq!(screen.row_text(1), "/home/dev/projects/atelier");
        assert_eq!(screen.row_text(2), PROMPT.trim_end());

        attach.write("\x1b[200~ls \"$é\"\x1b[201~".as_bytes());
        shown(&mut attach, &mut peer, &mut screen);

        assert_eq!(screen.row_text(2), format!("{PROMPT}ls \"$é\""));
    }
}
