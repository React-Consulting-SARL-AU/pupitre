use std::io::{BufRead, BufReader, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::error::Refusal;
use crate::launch::{Launcher, Purpose, Spawned};

const ANY: &str = "*";

/// Serves each connection the next transcript in this process, the last one again once they run out.
/// Nothing can be killed in-process: a severed session lingers until its transcript ends.
pub struct TranscriptLauncher {
    transcripts: Vec<Transcript>,
    next: AtomicUsize,
}

impl TranscriptLauncher {
    pub fn new(transcripts: Vec<Transcript>) -> Self {
        Self {
            transcripts,
            next: AtomicUsize::new(0),
        }
    }

    /// How many connections were opened so far.
    pub fn started(&self) -> usize {
        self.next.load(Ordering::SeqCst)
    }
}

impl Launcher for TranscriptLauncher {
    fn launch(&self, _server: &str, _purpose: Purpose) -> Result<Spawned, Refusal> {
        let index = self.next.fetch_add(1, Ordering::SeqCst);
        let transcript = self
            .transcripts
            .get(index)
            .or_else(|| self.transcripts.last())
            .cloned()
            .ok_or(Refusal::Unopened)?;
        let dropped = |error: std::io::Error| Refusal::Dropped {
            detail: error.to_string(),
        };
        let (stdin_reader, stdin) = std::io::pipe().map_err(dropped)?;
        let (stdout, stdout_writer) = std::io::pipe().map_err(dropped)?;
        let (stderr, stderr_writer) = std::io::pipe().map_err(dropped)?;

        drop(stderr_writer);
        thread::spawn(move || transcript.serve(BufReader::new(stdin_reader), stdout_writer));

        Ok(Spawned {
            stdin: Box::new(stdin),
            stdout: Box::new(stdout),
            stderr: Box::new(stderr),
            kill: Box::new(|| {}),
            reap: Box::new(|| {}),
        })
    }
}

/// One request a transcript expects, and what the agent says back.
#[derive(Clone, Debug, PartialEq)]
struct Exchange {
    cmd: String,
    params: Value,
    secret: Option<String>,
    replies: Vec<Value>,
    repeat: bool,
    hang: bool,
    die: bool,
    pace: Option<Duration>,
    looping: bool,
}

/// The Electron fake agent's format, plus `@pace <ms>` and `@loop` so a demo can stream for as long as it is watched.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Transcript {
    exchanges: Vec<Exchange>,
}

#[derive(Default)]
struct Flags {
    repeat: bool,
    hang: bool,
    die: bool,
    pace: Option<Duration>,
    looping: bool,
}

impl Transcript {
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut exchanges: Vec<Exchange> = Vec::new();
        let mut flags = Flags::default();

        for (number, raw) in text.lines().enumerate() {
            let line = raw.trim_end();
            let at = number + 1;

            if line.is_empty() || line.starts_with('#') {
                continue;
            }

            if let Some(directive) = line.strip_prefix('@') {
                flags
                    .read(directive)
                    .map_err(|error| format!("line {at}: {error}"))?;
                continue;
            }

            let (mark, body) = line.split_at(line.len().min(2));
            let value = || {
                serde_json::from_str::<Value>(body).map_err(|error| format!("line {at}: {error}"))
            };

            match mark {
                "> " => {
                    let request = value()?;
                    let flags = std::mem::take(&mut flags);

                    exchanges.push(Exchange {
                        cmd: request["cmd"].as_str().unwrap_or_default().to_owned(),
                        params: request.get("params").cloned().unwrap_or(json!({})),
                        secret: None,
                        replies: Vec::new(),
                        repeat: flags.repeat,
                        hang: flags.hang,
                        die: flags.die,
                        pace: flags.pace,
                        looping: flags.looping,
                    });
                }
                "< " | "$ " => {
                    let current = exchanges
                        .last_mut()
                        .ok_or_else(|| format!("line {at}: a reply with no request"))?;

                    if mark == "$ " {
                        current.secret = Some(body.to_owned());
                    } else {
                        current.replies.push(value()?);
                    }
                }
                _ => return Err(format!("line {at}: unexpected {line}")),
            }
        }

        Ok(Self { exchanges })
    }

    /// Answers requests read from `input` until it ends, as `pupitred serve` would.
    pub fn serve(&self, input: impl BufRead, mut output: impl Write) {
        let mut lines = input.lines();
        let mut cursor = 0;
        let mut last_id: Option<u64> = None;

        while let Some(Ok(line)) = lines.next() {
            let Ok(request) = serde_json::from_str::<Value>(line.trim()) else {
                continue;
            };

            let id = request["id"].as_u64().unwrap_or_default();
            let cmd = request["cmd"].as_str().unwrap_or_default();
            let params = request.get("params").cloned().unwrap_or(json!({}));

            if last_id.is_some_and(|last| id <= last) {
                let refused = format!("id {id} refused: last id received {last_id:?}");

                if say(&mut output, &failure(id, "bad_request", &refused)).is_err() {
                    return;
                }
                continue;
            }

            last_id = Some(id);

            let Some(exchange) = self.exchanges.get(cursor) else {
                let exhausted = format!("transcript exhausted on {cmd}");

                if say(&mut output, &failure(id, "internal", &exhausted)).is_err() {
                    return;
                }
                continue;
            };

            if exchange.cmd != cmd || !matches(&exchange.params, &params) {
                let expected = format!(
                    "expected {} {}, received {cmd} {params}",
                    exchange.cmd, exchange.params
                );

                if say(&mut output, &failure(id, "internal", &expected)).is_err() {
                    return;
                }
                continue;
            }

            if let Some(expected) = &exchange.secret {
                let Some(Ok(secret)) = lines.next() else {
                    return;
                };

                if !same_json(expected, &secret) {
                    let differ = format!("secrets line differs from {expected}");

                    if say(&mut output, &failure(id, "internal", &differ)).is_err() {
                        return;
                    }
                    continue;
                }
            }

            if !exchange.repeat {
                cursor += 1;
            }

            if exchange.hang {
                continue;
            }

            if exchange.answer(id, &mut output).is_err() || exchange.die {
                return;
            }
        }
    }
}

impl Flags {
    fn read(&mut self, directive: &str) -> Result<(), String> {
        let (name, argument) = directive.split_once(' ').unwrap_or((directive, ""));

        match name {
            "repeat" => self.repeat = true,
            "hang" => self.hang = true,
            "die" => self.die = true,
            "loop" => self.looping = true,
            "pace" => {
                let millis = argument
                    .trim()
                    .parse::<u64>()
                    .map_err(|_| format!("@pace wants milliseconds, got {argument}"))?;

                self.pace = Some(Duration::from_millis(millis));
            }
            other => return Err(format!("unknown directive @{other}")),
        }

        Ok(())
    }
}

impl Exchange {
    fn answer(&self, id: u64, output: &mut impl Write) -> std::io::Result<()> {
        let (events, answers): (Vec<_>, Vec<_>) = self
            .replies
            .iter()
            .partition(|reply| reply.get("event").is_some());

        loop {
            for event in &events {
                self.wait();
                say(output, &stamped(event, id))?;
            }

            if !self.looping || events.is_empty() {
                break;
            }
        }

        for answer in answers {
            self.wait();
            say(output, &stamped(answer, id))?;
        }

        Ok(())
    }

    fn wait(&self) {
        if let Some(pace) = self.pace {
            thread::sleep(pace);
        }
    }
}

/// Never the recorded id: a transcript that pinned it would break on a reconnect.
fn stamped(reply: &Value, id: u64) -> Value {
    let mut reply = reply.clone();

    if let Value::Object(object) = &mut reply {
        object.insert("id".to_owned(), json!(id));
    }

    reply
}

fn failure(id: u64, code: &str, message: &str) -> Value {
    json!({ "id": id, "ok": false, "error": { "code": code, "message": message } })
}

fn say(output: &mut impl Write, value: &Value) -> std::io::Result<()> {
    writeln!(output, "{value}")?;
    output.flush()
}

/// `"*"` in a transcript stands for a value the test cannot know beforehand.
fn matches(expected: &Value, got: &Value) -> bool {
    match (expected, got) {
        (Value::String(wildcard), _) if wildcard == ANY => true,
        (Value::Array(want), Value::Array(have)) => {
            want.len() == have.len() && want.iter().zip(have).all(|(w, h)| matches(w, h))
        }
        (Value::Object(want), Value::Object(have)) => same_object(want, have),
        _ => expected == got,
    }
}

fn same_json(expected: &str, got: &str) -> bool {
    if expected == ANY {
        return true;
    }

    match (
        serde_json::from_str::<Value>(expected),
        serde_json::from_str::<Value>(got),
    ) {
        (Ok(want), Ok(have)) => matches(&want, &have),
        _ => false,
    }
}

fn same_object(want: &Map<String, Value>, have: &Map<String, Value>) -> bool {
    want.len() == have.len()
        && want
            .iter()
            .all(|(key, value)| have.get(key).is_some_and(|held| matches(value, held)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn served(transcript: &str, requests: &[&str]) -> Vec<Value> {
        let transcript = Transcript::parse(transcript).unwrap_or_default();
        let input = requests.join("\n");
        let mut output = Vec::new();

        transcript.serve(input.as_bytes(), &mut output);

        String::from_utf8_lossy(&output)
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }

    #[test]
    fn replies_carry_the_id_of_the_request() {
        let replies = served(
            "> {\"id\":1,\"cmd\":\"ping\"}\n< {\"id\":1,\"ok\":true,\"result\":{\"ts\":\"x\"}}\n",
            &[r#"{"id":9,"cmd":"ping"}"#],
        );

        assert_eq!(replies, vec![json!({"id":9,"ok":true,"result":{"ts":"x"}})]);
    }

    #[test]
    fn a_repeated_exchange_answers_every_time() {
        let replies = served(
            "@repeat\n> {\"id\":1,\"cmd\":\"snapshot\"}\n< {\"id\":1,\"ok\":true,\"result\":{}}\n",
            &[
                r#"{"id":1,"cmd":"snapshot"}"#,
                r#"{"id":2,"cmd":"snapshot"}"#,
                r#"{"id":3,"cmd":"snapshot"}"#,
            ],
        );

        assert_eq!(replies.len(), 3);
    }

    #[test]
    fn an_unexpected_request_is_refused_with_both_sides_named() {
        let replies = served(
            "> {\"id\":1,\"cmd\":\"ping\"}\n< {\"id\":1,\"ok\":true,\"result\":{}}\n",
            &[r#"{"id":1,"cmd":"snapshot"}"#],
        );

        assert_eq!(replies[0]["error"]["code"], "internal");
        assert!(
            replies[0]["error"]["message"]
                .as_str()
                .is_some_and(|message| message.contains("expected ping"))
        );
    }

    #[test]
    fn an_id_that_does_not_grow_is_refused() {
        let replies = served(
            "@repeat\n> {\"id\":1,\"cmd\":\"ping\"}\n< {\"id\":1,\"ok\":true,\"result\":{}}\n",
            &[r#"{"id":4,"cmd":"ping"}"#, r#"{"id":4,"cmd":"ping"}"#],
        );

        assert_eq!(replies[1]["error"]["code"], "bad_request");
    }

    #[test]
    fn a_wildcard_matches_any_value() {
        let replies = served(
            "> {\"id\":1,\"cmd\":\"hello\",\"params\":{\"app_version\":\"*\"}}\n< {\"id\":1,\"ok\":true,\"result\":{}}\n",
            &[r#"{"id":1,"cmd":"hello","params":{"app_version":"2.7.0"}}"#],
        );

        assert_eq!(replies[0]["ok"], true);
    }

    #[test]
    fn the_secrets_line_must_be_the_one_the_transcript_expects() {
        let transcript = "@repeat\n> {\"id\":1,\"cmd\":\"enroll\"}\n$ {\"token\":\"t\"}\n< {\"id\":1,\"ok\":true,\"result\":{}}\n";
        let replies = served(
            transcript,
            &[
                r#"{"id":1,"cmd":"enroll"}"#,
                r#"{"token":"t"}"#,
                r#"{"id":2,"cmd":"enroll"}"#,
                r#"{"token":"other"}"#,
            ],
        );

        assert_eq!(replies[0]["ok"], true);
        assert_eq!(replies[1]["error"]["code"], "internal");
    }

    #[test]
    fn an_unknown_directive_is_named() {
        assert_eq!(
            Transcript::parse("@sometimes\n"),
            Err("line 1: unknown directive @sometimes".to_owned())
        );
    }
}
