//! The events a demo answer sends before its result, on the request's own id, as the agent sends them.

use std::cell::{Cell, RefCell};
use std::io::Write;
use std::thread::sleep;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

/// 48 KiB, a multiple of three so each chunk decodes on its own.
const FILE_CHUNK: usize = 48 * 1024;

pub trait Emit {
    /// False once the channel is gone: a follow stops there.
    fn emit(&self, event: Value) -> bool;

    fn paced(&self) -> bool;
}

/// One request's events written on the channel as they come.
pub struct Channel<W: Write> {
    id: u64,
    out: RefCell<W>,
    broken: Cell<bool>,
}

impl<W: Write> Channel<W> {
    pub fn new(id: u64, out: W) -> Self {
        Self {
            id,
            out: RefCell::new(out),
            broken: Cell::new(false),
        }
    }

    pub fn is_broken(&self) -> bool {
        self.broken.get()
    }
}

impl<W: Write> Emit for Channel<W> {
    fn emit(&self, mut event: Value) -> bool {
        if self.is_broken() {
            return false;
        }

        event["id"] = json!(self.id);

        let mut out = self.out.borrow_mut();
        let written = writeln!(out, "{event}").and_then(|()| out.flush());

        self.broken.set(written.is_err());

        written.is_ok()
    }

    fn paced(&self) -> bool {
        true
    }
}

/// For an answer read inside the agent itself, such as the snapshot's services, where no request waits.
pub struct Silent;

impl Emit for Silent {
    fn emit(&self, _: Value) -> bool {
        true
    }

    fn paced(&self) -> bool {
        false
    }
}

/// Events kept in order and never waited for, for the areas' tests.
#[cfg(test)]
#[derive(Default)]
pub struct Kept(pub RefCell<Vec<Value>>);

#[cfg(test)]
impl Emit for Kept {
    fn emit(&self, event: Value) -> bool {
        self.0.borrow_mut().push(event);
        true
    }

    fn paced(&self) -> bool {
        false
    }
}

pub fn pause(events: &dyn Emit, ms: u64) {
    if events.paced() {
        sleep(Duration::from_millis(ms));
    }
}

fn step(events: &dyn Emit, module: &str, name: &str, status: &str, ms: u64) -> bool {
    events.emit(
        json!({ "event": "step", "module": module, "step": name, "status": status, "ms": ms }),
    )
}

/// Each step starts, takes its time, then ends `ok` with that time, as a module's run reads.
pub fn steps(events: &dyn Emit, module: &str, timed: &[(&str, u64)]) -> bool {
    timed.iter().all(|(name, ms)| {
        let started = step(events, module, name, "start", 0);

        pause(events, *ms);

        started && step(events, module, name, "ok", *ms)
    })
}

/// The number of `file` events the bytes took, which the result's `chunks` repeats.
pub fn file(events: &dyn Emit, bytes: &[u8]) -> usize {
    let mut sent = 0;

    for (seq, chunk) in bytes.chunks(FILE_CHUNK).enumerate() {
        events.emit(json!({ "event": "file", "seq": seq, "bytes": STANDARD.encode(chunk) }));
        sent += 1;
    }

    sent
}

pub fn line(events: &dyn Emit, line: &str) -> bool {
    events.emit(json!({ "event": "log", "line": line }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_goes_out_in_chunks_that_decode_alone_and_together() {
        let kept = Kept::default();
        let bytes: Vec<u8> = (0..FILE_CHUNK * 2 + 7).map(|at| (at % 251) as u8).collect();

        assert_eq!(file(&kept, &bytes), 3);

        let mut whole = Vec::new();

        for (seq, event) in kept.0.borrow().iter().enumerate() {
            assert_eq!(event["event"], "file");
            assert_eq!(event["seq"], seq);
            whole.extend(
                STANDARD
                    .decode(event["bytes"].as_str().unwrap_or_default())
                    .unwrap_or_default(),
            );
        }

        assert_eq!(whole, bytes);
    }

    #[test]
    fn a_step_starts_then_ends_with_its_time() {
        let kept = Kept::default();

        assert!(steps(&kept, "core.backup", &[("dump", 420)]));

        let events = kept.0.borrow();

        assert_eq!(events[0]["status"], "start");
        assert_eq!(events[1]["status"], "ok");
        assert_eq!(events[1]["ms"], 420);
        assert_eq!(events[1]["module"], "core.backup");
        assert_eq!(events[1]["event"], "step");
    }

    #[test]
    fn a_channel_writes_each_event_on_the_request_id() {
        let mut out = Vec::new();

        {
            let channel = Channel::new(7, &mut out);

            assert!(line(&channel, "ready"));
        }

        let written: Value = serde_json::from_slice(out.trim_ascii_end()).unwrap_or_default();

        assert_eq!(written, json!({ "id": 7, "event": "log", "line": "ready" }));
    }
}
