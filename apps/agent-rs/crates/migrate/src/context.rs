use std::sync::Arc;

use gocompat::json::{Map, Value, marshal_indent};
use sys::Sys;
use sys::path::dir;
use time::OffsetDateTime;

use crate::json;
use crate::paths::{MODE, Paths, Target};

/// What a migration refuses with; its text becomes the failure the app reads.
pub type Refusal = Box<dyn std::error::Error + Send + Sync>;

pub type Logf = Arc<dyn Fn(&str) + Send + Sync>;

pub type Clock = Arc<dyn Fn() -> OffsetDateTime + Send + Sync>;

/// Raw JSON and lines on purpose: decoding into today's types would drop the old fields a migration must carry over.
pub struct Context {
    pub paths: Paths,
    machine: Arc<dyn Sys>,
    logf: Option<Logf>,
    now: Clock,
}

impl Context {
    pub(crate) fn new(paths: Paths, machine: Arc<dyn Sys>, logf: Option<Logf>, now: Clock) -> Context {
        Context { paths, machine, logf, now }
    }

    pub fn sys(&self) -> &dyn Sys {
        self.machine.as_ref()
    }

    pub fn now(&self) -> OffsetDateTime {
        (self.now)()
    }

    pub fn log(&self, line: &str) {
        if let Some(logf) = &self.logf {
            logf(line);
        }
    }

    pub fn exists(&self, target: &Target) -> bool {
        matches!(self.machine.exists(&self.paths.of(target)), Ok(true))
    }

    pub fn json(&self, target: &Target) -> Result<Option<Map<String, Value>>, Refusal> {
        let Some(raw) = self.read(target)? else {
            return Ok(None);
        };

        Ok(Some(json::object(&raw)?))
    }

    pub fn set_json(&self, target: &Target, document: &Map<String, Value>) -> Result<(), Refusal> {
        let mut encoded = marshal_indent(document, "", "  ");
        encoded.push(b'\n');

        Ok(self.write(target, &encoded)?)
    }

    pub fn lines(&self, target: &Target) -> Result<Option<Vec<String>>, Refusal> {
        let Some(raw) = self.read(target)? else {
            return Ok(None);
        };

        let text = String::from_utf8_lossy(&raw);
        let content = text.strip_suffix('\n').unwrap_or(&text);

        if content.is_empty() {
            return Ok(Some(Vec::new()));
        }

        Ok(Some(content.split('\n').map(str::to_string).collect()))
    }

    pub fn set_lines(&self, target: &Target, lines: &[String]) -> Result<(), Refusal> {
        if lines.is_empty() {
            return Ok(self.write(target, &[])?);
        }

        Ok(self.write(target, format!("{}\n", lines.join("\n")).as_bytes())?)
    }

    pub fn read(&self, target: &Target) -> sys::Result<Option<Vec<u8>>> {
        match self.machine.read_file(&self.paths.of(target)) {
            Ok(raw) => Ok(Some(raw)),
            Err(error) if error.is_not_exist() => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub fn write(&self, target: &Target, content: &[u8]) -> sys::Result<()> {
        self.write_path(&self.paths.of(target), content)
    }

    pub fn remove(&self, target: &Target) -> sys::Result<()> {
        self.remove_path(&self.paths.of(target))
    }

    pub(crate) fn write_path(&self, path: &str, content: &[u8]) -> sys::Result<()> {
        self.machine.mkdir_all(&dir(path), 0o700)?;
        self.log(&format!("write {path}"));

        self.machine.write_file(path, content, MODE)
    }

    pub(crate) fn remove_path(&self, path: &str) -> sys::Result<()> {
        match self.machine.remove(path) {
            Err(error) if !error.is_not_exist() => Err(error),
            _ => Ok(()),
        }
    }
}
