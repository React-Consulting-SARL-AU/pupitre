const NEWLINE: u8 = b'\n';
const BACKSLASH: u8 = b'\\';
const OUTPUT: &[u8] = b"%output ";
const EXTENDED_OUTPUT: &[u8] = b"%extended-output ";
const EXTENDED_DATA: &[u8] = b" : ";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlEvent {
    Output {
        pane: String,
        data: Vec<u8>,
    },
    Reply {
        ours: bool,
        ok: bool,
        lines: Vec<Vec<u8>>,
    },
    Notification {
        name: String,
        arguments: Vec<String>,
    },
    Exit {
        reason: Option<String>,
    },
}

struct Block {
    stamp: String,
    ours: bool,
    lines: Vec<Vec<u8>>,
}

fn octal_digit(byte: u8) -> Option<u8> {
    (b'0'..=b'7').contains(&byte).then(|| byte - b'0')
}

/// tmux writes `\ooo` for every byte below a space and for the backslash itself; the rest is the program's own bytes.
pub fn decode_output(escaped: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(escaped.len());
    let mut at = 0;

    while at < escaped.len() {
        let byte = escaped[at];

        if byte == BACKSLASH && at + 3 < escaped.len() {
            let digits = (
                octal_digit(escaped[at + 1]),
                octal_digit(escaped[at + 2]),
                octal_digit(escaped[at + 3]),
            );

            if let (Some(high), Some(middle), Some(low)) = digits {
                out.push(high.wrapping_mul(64) | (middle << 3) | low);
                at += 4;

                continue;
            }
        }

        out.push(byte);
        at += 1;
    }

    out
}

/// `%output %pane data`, or with `pause-after` on, `%extended-output %pane age … : data`.
fn output_of(line: &[u8]) -> Option<ControlEvent> {
    if let Some(rest) = line.strip_prefix(EXTENDED_OUTPUT) {
        let space = rest.iter().position(|&byte| byte == b' ')?;
        let data = rest
            .windows(EXTENDED_DATA.len())
            .position(|window| window == EXTENDED_DATA)?;

        return Some(ControlEvent::Output {
            pane: String::from_utf8_lossy(&rest[..space]).into_owned(),
            data: decode_output(&rest[data + EXTENDED_DATA.len()..]),
        });
    }

    let rest = line.strip_prefix(OUTPUT)?;
    let space = rest.iter().position(|&byte| byte == b' ')?;

    Some(ControlEvent::Output {
        pane: String::from_utf8_lossy(&rest[..space]).into_owned(),
        data: decode_output(&rest[space + 1..]),
    })
}

fn notification_of(line: &[u8]) -> Option<ControlEvent> {
    let text = String::from_utf8_lossy(line.strip_prefix(b"%")?);
    let mut words = text.split(' ');
    let name = words.next()?.to_owned();

    if name.is_empty() {
        return None;
    }

    if name == "exit" {
        let reason = words.collect::<Vec<_>>().join(" ");

        return Some(ControlEvent::Exit {
            reason: (!reason.is_empty()).then_some(reason),
        });
    }

    Some(ControlEvent::Notification {
        name,
        arguments: words.map(str::to_owned).collect(),
    })
}

/// A command's reply is a block of raw lines, so a pane line reading "%end" closes it only with the same stamp.
#[derive(Default)]
pub struct ControlParser {
    rest: Vec<u8>,
    block: Option<Block>,
}

impl ControlParser {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn feed(&mut self, chunk: &[u8]) -> Vec<ControlEvent> {
        self.rest.extend_from_slice(chunk);

        let buffer = std::mem::take(&mut self.rest);
        let mut events = Vec::new();
        let mut start = 0;

        while let Some(offset) = buffer[start..].iter().position(|&byte| byte == NEWLINE) {
            let end = start + offset;

            if let Some(event) = self.line(&buffer[start..end]) {
                events.push(event);
            }

            start = end + 1;
        }

        self.rest = buffer[start..].to_vec();

        events
    }

    fn line(&mut self, line: &[u8]) -> Option<ControlEvent> {
        if self.block.is_some() {
            return self.in_block(line);
        }

        if let Some(header) = line.strip_prefix(b"%begin ") {
            let header = String::from_utf8_lossy(header);
            let mut fields = header.split(' ');
            let time = fields.next().unwrap_or_default();
            let number = fields.next().unwrap_or_default();
            let flags: u32 = fields
                .next()
                .and_then(|flags| flags.parse().ok())
                .unwrap_or(0);

            self.block = Some(Block {
                stamp: format!("{time} {number}"),
                // The low bit of the flags marks a command this client sent.
                ours: flags % 2 == 1,
                lines: Vec::new(),
            });

            return None;
        }

        output_of(line).or_else(|| {
            if line.starts_with(OUTPUT) {
                None
            } else {
                notification_of(line)
            }
        })
    }

    fn in_block(&mut self, line: &[u8]) -> Option<ControlEvent> {
        let block = self.block.as_mut()?;

        for (marker, ok) in [("%end ", true), ("%error ", false)] {
            let closing = format!("{marker}{} ", block.stamp);

            if line.starts_with(closing.as_bytes()) {
                let block = self.block.take()?;

                return Some(ControlEvent::Reply {
                    ours: block.ours,
                    ok,
                    lines: block.lines,
                });
            }
        }

        block.lines.push(line.to_vec());

        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(chunks: &[&str]) -> Vec<ControlEvent> {
        let mut parser = ControlParser::new();

        chunks
            .iter()
            .flat_map(|chunk| parser.feed(chunk.as_bytes()))
            .collect()
    }

    fn lines(text: &[&str]) -> Vec<Vec<u8>> {
        text.iter().map(|line| line.as_bytes().to_vec()).collect()
    }

    #[test]
    fn hands_back_the_programs_own_bytes_escapes_and_accents_included() {
        let events = feed(&["%output %4 \\033[32mvert\\033[0m \\134 é\\015\\012\n"]);

        assert_eq!(
            events,
            vec![ControlEvent::Output {
                pane: "%4".into(),
                data: "\x1b[32mvert\x1b[0m \\ é\r\n".as_bytes().to_vec(),
            }]
        );
    }

    #[test]
    fn reads_the_extended_output_that_pause_after_turns_on() {
        let events = feed(&["%extended-output %4 1250 : a : b\\015\\012\n%pause %4\n"]);

        assert_eq!(
            events,
            vec![
                ControlEvent::Output {
                    pane: "%4".into(),
                    data: b"a : b\r\n".to_vec(),
                },
                ControlEvent::Notification {
                    name: "pause".into(),
                    arguments: vec!["%4".into()],
                },
            ]
        );
    }

    #[test]
    fn joins_a_line_cut_between_two_reads_even_inside_a_multibyte_character() {
        let whole = "%output %1 été\n".as_bytes();
        let mut parser = ControlParser::new();
        let mut events = parser.feed(&whole[..13]);

        events.extend(parser.feed(&whole[13..]));

        assert_eq!(
            events,
            vec![ControlEvent::Output {
                pane: "%1".into(),
                data: "été".as_bytes().to_vec(),
            }]
        );
    }

    #[test]
    fn collects_a_reply_whole_says_whose_it_is_and_closes_it_only_on_its_own_stamp() {
        let events = feed(&[
            "%begin 1794226436 287 0\n%end 1794226436 287 0\n",
            "%begin 1794226436 288 1\n",
            "%end 1 2 1\n%output %9 pas une sortie\nligne\n",
            "%end 1794226436 288 1\n",
            "%begin 1794226436 289 1\nrefusé\n%error 1794226436 289 1\n%exit\n",
        ]);

        assert_eq!(
            events,
            vec![
                ControlEvent::Reply {
                    ours: false,
                    ok: true,
                    lines: vec![]
                },
                ControlEvent::Reply {
                    ours: true,
                    ok: true,
                    lines: lines(&["%end 1 2 1", "%output %9 pas une sortie", "ligne"]),
                },
                ControlEvent::Reply {
                    ours: true,
                    ok: false,
                    lines: lines(&["refusé"])
                },
                ControlEvent::Exit { reason: None },
            ]
        );
    }

    #[test]
    fn leaves_a_backslash_that_starts_no_octal_escape_as_it_is() {
        assert_eq!(decode_output(b"a\\9b\\0"), b"a\\9b\\0".to_vec());
    }

    #[test]
    fn reads_window_session_and_layout_notifications() {
        let events = feed(&[
            "%layout-change @1 b25d,80x24,0,0,1 b25d,80x24,0,0,1 *\n",
            "%window-add @2\n%window-renamed @2 web\n%window-close @2\n",
            "%session-changed $1 shell-web-t1\n%sessions-changed\n",
            "%exit detached\n",
        ]);

        let names: Vec<_> = events
            .iter()
            .map(|event| match event {
                ControlEvent::Notification { name, .. } => name.clone(),
                ControlEvent::Exit { reason } => {
                    format!("exit:{}", reason.clone().unwrap_or_default())
                }
                _ => String::new(),
            })
            .collect();

        assert_eq!(
            names,
            [
                "layout-change",
                "window-add",
                "window-renamed",
                "window-close",
                "session-changed",
                "sessions-changed",
                "exit:detached",
            ]
        );
        assert_eq!(
            events[2],
            ControlEvent::Notification {
                name: "window-renamed".into(),
                arguments: vec!["@2".into(), "web".into()],
            }
        );
    }

    #[test]
    fn decodes_a_whole_recorded_stream_in_one_pass_whatever_the_chunking() {
        let stream = "%begin 1 1 1\n%end 1 1 1\n%output %3 $ ls\\015\\012\n%output %3 a  b\\015\\012$ \n%window-add @5\n";
        let whole = feed(&[stream]);
        let mut parser = ControlParser::new();
        let bytewise: Vec<_> = stream
            .as_bytes()
            .iter()
            .flat_map(|byte| parser.feed(std::slice::from_ref(byte)))
            .collect();

        assert_eq!(whole, bytewise);
        assert_eq!(whole.len(), 4);
    }
}
