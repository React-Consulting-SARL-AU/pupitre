use std::io::Write;
use std::path::Path;
use std::sync::Arc;

use contract::{ConfigRevision, InstallResult, StepEvent, StepStatus};
use i18n::t;
use modules::{Engine, Request};
use selfupdate::VERSION;

use crate::{Cli, Stream, usage};

/// A symlink named dev makes the binary itself the driving command, never a script laid on the client's disk.
pub(crate) fn arguments(argv: &[String]) -> Vec<String> {
    let Some(first) = argv.first() else {
        return Vec::new();
    };

    let name = Path::new(first).file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    if name == devcli::COMMAND {
        return std::iter::once(name).chain(argv[1..].iter().cloned()).collect();
    }

    argv[1..].to_vec()
}

impl Cli {
    /// The verbs reach a root server when this account cannot read what the answer depends on.
    pub(crate) fn run_dev(&self, engine: &Arc<Engine>, args: &[String], stdout: Stream, mut stderr: Stream) -> i32 {
        let elevation = devcli::real_elevation(self.sys.clone(), &[&self.token_path(), &self.license_path()]);

        let caller = match elevation.caller(|| self.new_server(engine, false), VERSION) {
            Ok(caller) => caller,
            Err(refusal) => return devcli::print_failure(&mut stderr, &refusal),
        };

        let code = devcli::run(&devcli::Options { server: &caller, tmux: self.state_options().tmux }, args, stdout, stderr);

        if let devcli::Elevated::Remote(remote) = &caller {
            remote.close();
        }

        code
    }
}

pub(crate) fn run_install(engine: &Engine, config: ConfigRevision, args: &[String], stderr: &mut Stream) -> i32 {
    if !config.current() {
        return devcli::print_failure(stderr, &protocol::migration_required(config));
    }

    let (mut only, mut skip) = (Vec::new(), Vec::new());

    for arg in args {
        if let Some(list) = arg.strip_prefix("--only=") {
            only = split_ids(list);
        } else if let Some(list) = arg.strip_prefix("--skip=") {
            skip = split_ids(list);
        } else {
            let _ = writeln!(stderr, "{}", t!("cli.argument.unknown", arg));
            usage(stderr);
            return 2;
        }
    }

    let mut request = match load_request(engine) {
        Ok(request) => request,
        Err(refusal) => {
            let _ = writeln!(stderr, "{refusal}");
            return 1;
        }
    };

    // Naming a deferred module answers for it, so that answer is persisted as the app's would be.
    if !only.is_empty() {
        let answered = without(&request.defer, &without(&request.defer, &only));
        request.modules = only.clone();
        request.defer = without(&request.defer, &only);
        request.persist = !answered.is_empty();
    }

    request.modules = without(&request.modules, &skip);

    if request.modules.is_empty() {
        let _ = writeln!(stderr, "{}", t!("cli.install.nothing", &engine.install_path));
        let _ = writeln!(stderr, "{}", t!("cli.install.nothing.fix"));
        return 2;
    }

    let _ = writeln!(stderr, "pupitred {} · install {}", engine.agent_version, request.modules.join(", "));

    match engine.install(request, Some(print_step(stderr.clone()))) {
        Ok(result) => print_summary(stderr, &result),
        Err(error) => devcli::print_failure(stderr, &*error),
    }
}

/// --script hands probe.sh to the app, which runs it on a bare machine before any binary exists there.
pub(crate) fn run_probe(mut options: probe::Options, args: &[String], stdout: &mut Stream, stderr: &mut Stream) -> i32 {
    for arg in args {
        if arg == "--script" {
            let _ = write!(stdout, "{}", probe::SCRIPT);
            return 0;
        }

        match arg.strip_prefix("--projects=") {
            Some(dir) => options.projects_dir = dir.to_string(),
            None => {
                let _ = writeln!(stderr, "{}", t!("cli.argument.unknown", arg));
                usage(stderr);
                return 2;
            }
        }
    }

    if let Err(error) = stdout.write_all(&probe::run(&options).json()) {
        let _ = writeln!(stderr, "{error}");
        return 1;
    }

    0
}

/// An unfinished report while nobody holds the install lock is a run that died: answering interrupted stops the wait.
pub(crate) fn run_report(engine: &Engine, stdout: &mut Stream, stderr: &mut Stream) -> i32 {
    let mut report = match engine.report() {
        Ok(report) => report,
        Err(error) => return devcli::print_failure(stderr, &*error),
    };

    if report.finished_at.is_empty() && nobody_installs(&engine.lock_path) {
        report = report.interrupted(gocompat::time::now_local());
    }

    let mut encoded = gocompat::json::marshal_indent(&report, "", "  ");
    encoded.push(b'\n');

    if let Err(error) = stdout.write_all(&encoded) {
        let _ = writeln!(stderr, "{error}");
        return 1;
    }

    0
}

fn nobody_installs(lock_path: &str) -> bool {
    matches!(sys::lock::acquire(lock_path), Ok(Some(_)))
}

fn load_request(engine: &Engine) -> Result<Request, String> {
    let path = &engine.install_path;

    let raw = match std::fs::read(path) {
        Ok(raw) => raw,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Request::default()),
        Err(error) => return Err(sys::Error::io("open", path, error).to_string()),
    };

    gocompat::json::unmarshal(&raw).map_err(|error| t!("cli.install.unreadable", path, error.to_string()))
}

fn print_step(stderr: Stream) -> modules::Sink {
    Arc::new(move |event: StepEvent| {
        let mut stderr = stderr.clone();

        let _ = match event.status {
            StepStatus::Ok => writeln!(stderr, "  ✓ {} · {} ({} ms)", event.module, event.step, event.ms),
            StepStatus::Skip => writeln!(stderr, "  · {} · {} ({})", event.module, event.step, t!("cli.step.done")),
            StepStatus::Fail => writeln!(stderr, "  ✗ {} · {}\n    {}", event.module, event.step, t!("cli.step.replay", &event.replay)),
            StepStatus::Start => Ok(()),
        };
    })
}

fn print_summary(stderr: &mut Stream, result: &InstallResult) -> i32 {
    let _ = writeln!(stderr);

    for warning in result.warned.iter().flatten() {
        let _ = writeln!(stderr, "  ! {warning}");
    }

    let failed = result.failed.as_deref().unwrap_or_default();

    if failed.is_empty() {
        let _ = writeln!(stderr, "{}", t!("cli.summary.clean", &result.report_path));
        return 0;
    }

    let _ = writeln!(stderr, "{}", t!("cli.summary.failed", failed.len()));

    for failure in failed {
        let _ = writeln!(stderr, "  ✗ {failure}");
    }

    let _ = writeln!(stderr, "{}", t!("cli.summary.report", &result.report_path));

    1
}

fn split_ids(list: &str) -> Vec<String> {
    list.split(',').map(str::trim).filter(|id| !id.is_empty()).map(str::to_string).collect()
}

fn without(ids: &[String], excluded: &[String]) -> Vec<String> {
    ids.iter().filter(|id| !excluded.contains(id)).cloned().collect()
}
