use std::io::Write;
use std::sync::{Arc, Mutex};

use contract::{BackupRunResult, BackupStatusResult, ProjectActionResult, Status};
use gocompat::json::RawValue;
use gocompat::sprintf;
use i18n::t;
use protocol::{Fields, Sink};
use serde::de::DeserializeOwned;

use crate::grammar::usage;

pub(crate) type Stream = Arc<Mutex<dyn Write + Send>>;

pub(crate) type Failure = Box<dyn std::error::Error + Send + Sync>;

pub(crate) struct Printer {
    pub out: Stream,
    pub err: Stream,
    pub json: bool,
}

fn write(stream: &Stream, text: &str) -> std::io::Result<()> {
    stream.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).write_all(text.as_bytes())
}

/// json.Unmarshal into a typed value: a null leaves it at its zero value.
pub(crate) fn decode<T: DeserializeOwned + Default>(result: &RawValue) -> Result<T, Failure> {
    if result.get() == "null" {
        return Ok(T::default());
    }

    Ok(gocompat::json::unmarshal(result.get().as_bytes())?)
}

fn text<T: serde::Serialize>(value: &T) -> String {
    gocompat::json::to_value(value).as_str().unwrap_or_default().to_string()
}

fn field(fields: &Fields, key: &str) -> Option<String> {
    fields.get(key).and_then(|raw| gocompat::json::unmarshal::<String>(raw.get().as_bytes()).ok())
}

pub(crate) fn render<T: DeserializeOwned + Default>(out: &Printer, result: &RawValue, show: impl FnOnce(T)) -> i32 {
    if out.json {
        return out.raw(result);
    }

    match decode(result) {
        Ok(value) => {
            show(value);

            0
        }
        Err(error) => out.failure(&*error),
    }
}

impl Printer {
    pub fn raw<T: serde::Serialize + ?Sized>(&self, value: &T) -> i32 {
        let mut indented = gocompat::json::marshal_indent(&gocompat::json::raw(value), "", "  ");
        indented.push(b'\n');

        let written = self.out.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).write_all(&indented);

        if let Err(error) = written {
            let _ = write(&self.err, &format!("{}\n", gocompat::errno::io_text(&error)));

            return 1;
        }

        0
    }

    pub fn line(&self, text: &str) {
        let _ = write(&self.out, &format!("{text}\n"));
    }

    pub fn log_sink(&self) -> Sink {
        let out = self.out.clone();

        Arc::new(move |event: &str, fields: Fields| {
            if event != "log" {
                return;
            }

            if let Some(line) = field(&fields, "line") {
                let _ = write(&out, &format!("{line}\n"));
            }
        })
    }

    pub fn step_sink(&self) -> Sink {
        let out = self.out.clone();
        let json = self.json;

        Arc::new(move |event: &str, fields: Fields| {
            if event != "step" || json {
                return;
            }

            let step = field(&fields, "step").unwrap_or_default();
            let message = field(&fields, "message").unwrap_or_default();

            let shown = match field(&fields, "status").as_deref() {
                Some("ok") => format!("  ✓ {step}"),
                Some("skip") => format!("  · {step} ({})", t!("devcli.backup.copied")),
                Some("fail") => format!("  ✗ {step} : {message}"),
                _ => return,
            };

            let _ = write(&out, &format!("{shown}\n"));
        })
    }

    pub fn usage(&self, refusal: &str) -> i32 {
        let _ = write(&self.err, &format!("{refusal}\n{}", usage()));

        2
    }

    pub fn failure(&self, error: &(dyn std::error::Error + 'static)) -> i32 {
        print_failure(&mut *self.err.lock().unwrap_or_else(|poisoned| poisoned.into_inner()), error)
    }

    pub fn project_action(&self, name: &str, result: &ProjectActionResult, bare: &[String]) {
        if result.projects.is_empty() {
            if bare.iter().any(|project| project == name) {
                self.line(&sprintf!("%-24s %s", name, t!("devcli.status.bare")));

                return;
            }

            self.line(&sprintf!("%-24s %-9s", name, text(&result.state)));

            return;
        }

        for project in result.projects.iter().filter(|project| !bare.contains(&project.name)) {
            self.line(&sprintf!("%-24s %-9s", project.name.as_str(), text(&project.state)));
        }
    }

    pub fn status(&self, status: &Status) {
        let services = status.services.as_deref().unwrap_or_default();
        let projects = status.projects.as_deref().unwrap_or_default();

        for service in services {
            self.line(&sprintf!("%-24s %-9s %s", service.id.as_str(), text(&service.state), service.version.as_str()));
        }

        if !services.is_empty() && !projects.is_empty() {
            self.line("");
        }

        for project in projects {
            let processes = project.processes.as_deref().unwrap_or_default();

            if processes.is_empty() {
                self.line(&sprintf!("%-24s %-21s %s", project.name.as_str(), t!("devcli.status.bare"), project.branch.as_str()));

                continue;
            }

            if let [only] = processes {
                self.line(&sprintf!(
                    "%-24s %-9s %-11s %s",
                    project.name.as_str(),
                    text(&project.state),
                    port(only.port),
                    project.branch.as_str()
                ));

                continue;
            }

            self.line(&sprintf!("%-24s %-9s %-11s %s", project.name.as_str(), text(&project.state), "", project.branch.as_str()));

            for process in processes {
                self.line(&sprintf!("  %-22s %-9s %s", process.id.as_str(), text(&process.state), port(process.port)));
            }
        }
    }

    pub fn backup_run(&self, result: &BackupRunResult) {
        self.line(&t!("devcli.backup.made", result.id.as_str(), result.parts.len(), megabytes(result.bytes)));

        if !result.declared {
            self.line(&format!("  ! {}", t!("devcli.backup.undeclared")));
        }

        for warning in &result.warnings {
            self.line(&format!("  ! {warning}"));
        }
    }

    pub fn backup_status(&self, status: &BackupStatusResult) {
        if !status.configured {
            self.line(&t!("devcli.backup.unconfigured"));

            return;
        }

        if status.interval_hours == 0 {
            self.line(&t!("devcli.backup.manual", status.keep));
        } else {
            self.line(&t!("devcli.backup.schedule", status.interval_hours, status.keep));
        }

        if !status.next_run_at.is_empty() {
            self.line(&t!("devcli.backup.next", status.next_run_at.as_str()));
        }

        if status.running {
            self.line(&t!("devcli.backup.running"));
        }

        match &status.last {
            None => self.line(&t!("devcli.backup.never")),
            Some(last) if last.ok => self.line(&t!("devcli.backup.last.ok", last.at.as_str(), last.id.as_str(), megabytes(last.bytes))),
            Some(last) => self.line(&t!("devcli.backup.last.failed", last.at.as_str(), last.error.as_str())),
        }
    }
}

pub fn print_failure(stderr: &mut dyn Write, error: &(dyn std::error::Error + 'static)) -> i32 {
    let Some(failure) = error.downcast_ref::<protocol::Error>() else {
        let _ = writeln!(stderr, "{error}");

        return 1;
    };

    let _ = writeln!(stderr, "{} : {}", failure.code.as_str(), failure.message);

    if !failure.fix.is_empty() {
        let _ = writeln!(stderr, "  {}", failure.fix);
    }

    1
}

fn megabytes(bytes: i64) -> String {
    sprintf!("%.1f", bytes as f64 / f64::from(1 << 20))
}

fn port(value: i64) -> String {
    if value == 0 {
        return String::new();
    }

    format!("port {value}")
}

pub(crate) fn mark(ok: bool) -> &'static str {
    if ok { "ok" } else { "KO" }
}

pub(crate) fn current(is: bool) -> &'static str {
    if is { "*" } else { " " }
}

pub(crate) fn when(condition: bool, text: &str) -> String {
    if condition { text.to_string() } else { String::new() }
}

pub(crate) fn first<'a>(values: &[&'a str]) -> &'a str {
    values.iter().copied().find(|value| !value.is_empty()).unwrap_or_default()
}
