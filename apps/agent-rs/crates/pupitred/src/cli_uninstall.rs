use std::io::{BufRead, BufReader, Write};
use std::sync::Arc;

use core_modules::system::RESUME_UNIT;
use i18n::t;
use sys::path::{base, dir};
use sys::{Command, Sys, file, systemd};

use crate::{Cli, Input, Stream};

pub(crate) const COMMAND: &str = "uninstall";

const AGENT_BINARY: &str = selfupdate::DEFAULT_BINARY_PATH;
const UNIT_DIR: &str = "/etc/systemd/system";
const CONFIG_DIR: &str = migrate::DEFAULT_DIR;
const STATE_DIR: &str = "/var/lib/pupitre";
pub(crate) const LOG_ROTATION_PATH: &str = "/etc/logrotate.d/pupitre";
const CONFIRMED_ANSWERS: [&str; 4] = ["y", "yes", "o", "oui"];

/// os.File.Stat's ModeCharDevice on standard input, as Go reads a terminal.
pub(crate) fn stdin_is_a_terminal() -> bool {
    let mut stat = std::mem::MaybeUninit::<libc::stat>::zeroed();

    // SAFETY: fstat only writes the stat it is handed, and the result is read only when it succeeded.
    unsafe { libc::fstat(0, stat.as_mut_ptr()) == 0 && stat.assume_init().st_mode & libc::S_IFMT == libc::S_IFCHR }
}

type Apply = Box<dyn Fn(&dyn sys::Context) -> sys::Result<()>>;

struct Removal {
    label: String,
    fix: String,
    apply: Apply,
}

/// Its journal is /var/log/pupitre.log, which this command deletes: writing to it would bring the file back.
pub(crate) struct Unjournaled {
    pub sys: Arc<dyn Sys>,
}

impl sys::Context for Unjournaled {
    fn sys(&self) -> &dyn Sys {
        self.sys.as_ref()
    }

    fn log(&self, _: &str) {}

    fn once(&self, _: &str, body: &mut dyn FnMut() -> sys::Result<()>) -> sys::Result<()> {
        body()
    }
}

impl Cli {
    pub(crate) fn run_uninstall(&self, args: &[String], stdin: Input, stdout: &mut Stream, stderr: &mut Stream) -> i32 {
        let Some(confirmed) = uninstall_arguments(args) else {
            let _ = writeln!(stderr, "{}", t!("uninstall.usage"));
            return 2;
        };

        if (self.euid)() != 0 {
            let _ = writeln!(stderr, "{}", t!("uninstall.root"));
            return 1;
        }

        let ctx = Unjournaled { sys: self.sys.clone() };
        let (removals, binary) = uninstall_plan(&ctx);

        if removals.is_empty() && binary.is_none() {
            let _ = writeln!(stdout, "{}", t!("uninstall.nothing"));
            let _ = writeln!(stdout, "{}", t!("uninstall.seat"));
            return 0;
        }

        if !confirmed && !(self.terminal)() {
            let _ = writeln!(stderr, "{}", t!("uninstall.terminal"));
            return 1;
        }

        print_plan(&ctx, stdout, &removals, binary.as_ref());

        if !confirmed && !confirm(stdin, stdout) {
            let _ = writeln!(stdout, "{}", t!("uninstall.declined"));
            return 1;
        }

        let _ = writeln!(stdout);

        let mut failed = apply(&ctx, stdout, &removals);

        match binary {
            Some(binary) if failed == 0 => failed += apply(&ctx, stdout, &[binary]),
            Some(_) => {
                let _ = writeln!(stdout, "  · {}", t!("uninstall.binary.kept", AGENT_BINARY));
            }
            None => {}
        }

        let _ = writeln!(stdout);

        if failed > 0 {
            let _ = writeln!(stderr, "{}", t!("uninstall.failed", failed));
            return 1;
        }

        let _ = writeln!(stdout, "{}", t!("uninstall.done"));
        let _ = writeln!(stdout, "{}", t!("uninstall.seat"));

        0
    }
}

fn uninstall_arguments(args: &[String]) -> Option<bool> {
    match args {
        [] => Some(false),
        [flag] if flag == "--yes" => Some(true),
        _ => None,
    }
}

/// The binary goes last and only after everything else went, so a failed run can be run again.
fn uninstall_plan(ctx: &dyn sys::Context) -> (Vec<Removal>, Option<Removal>) {
    let mut removals = agent_units(ctx);
    removals.extend(agent_commands(ctx));
    removals.extend(sudo_rule(ctx));
    removals.extend(agent_config(ctx));
    removals.extend(agent_state(ctx));
    removals.extend(agent_logs(ctx));

    if !file::exists(ctx, AGENT_BINARY) {
        return (removals, None);
    }

    let binary = Removal {
        label: t!("uninstall.binary", AGENT_BINARY),
        fix: format!("sudo rm {AGENT_BINARY}"),
        apply: Box::new(|ctx| remove_entry(ctx, AGENT_BINARY, false)),
    };

    (removals, Some(binary))
}

/// Found by what they run rather than by name: pupitre-mailpit is a client's service, pupitre-gate is the agent.
fn agent_units(ctx: &dyn sys::Context) -> Vec<Removal> {
    let Ok(nodes) = ctx.sys().list_in(UNIT_DIR, ".") else {
        return Vec::new();
    };

    nodes
        .iter()
        .filter(|node| node.kind == sys::NODE_FILE && node.name.ends_with(".service"))
        .filter(|node| ctx.sys().read_file_in(UNIT_DIR, &node.name).is_ok_and(|content| runs_agent(&content)))
        .map(|node| unit_removal(node.name.trim_end_matches(".service")))
        .collect()
}

fn runs_agent(unit: &[u8]) -> bool {
    String::from_utf8_lossy(unit).split('\n').any(|line| {
        line.trim().strip_prefix("ExecStart=").is_some_and(|command| {
            command.split_whitespace().next().is_some_and(|program| program.trim_start_matches(['-', '@', '+', '!', ':']) == AGENT_BINARY)
        })
    })
}

/// The resume unit's cgroup holds the tmux server of the projects it brought back: stopping it would kill them.
fn unit_removal(unit: &str) -> Removal {
    let path = format!("{UNIT_DIR}/{unit}.service");
    let stop = unit != RESUME_UNIT;

    let (label, fix) = if stop {
        (t!("uninstall.unit.stopped", unit), format!("sudo systemctl disable --now {unit}"))
    } else {
        (t!("uninstall.unit.resume", unit), format!("sudo systemctl disable {unit}"))
    };

    let unit = unit.to_string();

    Removal {
        label,
        fix: format!("{fix} && sudo rm {path} && sudo systemctl daemon-reload"),
        apply: Box::new(move |ctx| {
            disable_unit(ctx, &unit, stop)?;
            file::remove(ctx, &path)?;

            sys::exec(ctx, Command::new(&["systemctl", "daemon-reload"])).map(|_| ())
        }),
    }
}

fn disable_unit(ctx: &dyn sys::Context, unit: &str, stop: bool) -> sys::Result<()> {
    if stop {
        return systemd::disable(ctx, unit);
    }

    sys::exec(ctx, Command::new(&["systemctl", "disable", unit])).map(|_| ())
}

fn agent_commands(ctx: &dyn sys::Context) -> Vec<Removal> {
    [devcli::LINK, ai::browser::RETIRED_LINK]
        .into_iter()
        .filter(|link| is_agent(ctx, link))
        .map(|link| Removal {
            label: t!("uninstall.command", link),
            fix: format!("sudo rm {link}"),
            apply: Box::new(move |ctx| remove_entry(ctx, link, false)),
        })
        .collect()
}

/// A link to the binary or a copy of it; any other program under that name is someone else's.
fn is_agent(ctx: &dyn sys::Context, path: &str) -> bool {
    if let Ok(out) = sys::exec(ctx, Command::new(&["readlink", path])) {
        let target = out.stdout.trim();

        if target.starts_with('/') {
            return target == AGENT_BINARY;
        }

        return sys::path::join(&[&dir(path), target]) == AGENT_BINARY;
    }

    if ctx.sys().stat(path).is_err() {
        return false;
    }

    let Ok(command) = ctx.sys().read_file(path) else {
        return false;
    };

    ctx.sys().read_file(AGENT_BINARY).is_ok_and(|agent| agent == command)
}

fn sudo_rule(ctx: &dyn sys::Context) -> Vec<Removal> {
    if !ctx.sys().read_file(sudo::PATH).is_ok_and(|raw| raw == sudo::RESTRICTED.as_bytes()) {
        return Vec::new();
    }

    vec![Removal {
        label: t!("uninstall.sudo", sudo::PATH),
        fix: format!("sudo visudo -f {}", sudo::PATH),
        apply: Box::new(|ctx| sudo::write(ctx, sudo::PASSWORD)),
    }]
}

/// env holds the only copy of the services' passwords and tokens: it stays, and so does its folder.
fn agent_config(ctx: &dyn sys::Context) -> Vec<Removal> {
    let Ok(nodes) = ctx.sys().list_in(CONFIG_DIR, ".") else {
        return Vec::new();
    };

    let env_name = base(sys::env::PATH);
    let keeps_env = nodes.iter().any(|node| node.name == env_name);

    if keeps_env && nodes.len() == 1 {
        return Vec::new();
    }

    if !keeps_env {
        return vec![Removal {
            label: CONFIG_DIR.to_string(),
            fix: format!("sudo rm -r {CONFIG_DIR}"),
            apply: Box::new(|ctx| remove_entry(ctx, CONFIG_DIR, true)),
        }];
    }

    let names: Vec<String> = nodes.into_iter().map(|node| node.name).filter(|name| *name != env_name).collect();

    vec![Removal {
        label: t!("uninstall.config", CONFIG_DIR, sys::env::PATH),
        fix: format!("sudo find {CONFIG_DIR} -mindepth 1 -maxdepth 1 ! -name {env_name} -exec rm -r {{}} +"),
        apply: Box::new(move |ctx| names.iter().try_for_each(|name| ctx.sys().remove_in(CONFIG_DIR, name, true))),
    }]
}

fn agent_state(ctx: &dyn sys::Context) -> Vec<Removal> {
    if ctx.sys().list_in(STATE_DIR, ".").is_err() {
        return Vec::new();
    }

    vec![Removal {
        label: t!("uninstall.state", STATE_DIR),
        fix: format!("sudo rm -r {STATE_DIR}"),
        apply: Box::new(|ctx| remove_entry(ctx, STATE_DIR, true)),
    }]
}

fn agent_logs(ctx: &dyn sys::Context) -> Vec<Removal> {
    let mut removals = Vec::new();
    let (log_dir, log_name) = (dir(modules::DEFAULT_LOG_PATH), base(modules::DEFAULT_LOG_PATH));

    if let Ok(nodes) = ctx.sys().list_in(&log_dir, ".") {
        let journals: Vec<String> =
            nodes.into_iter().map(|node| node.name).filter(|name| *name == log_name || name.starts_with(&format!("{log_name}."))).collect();

        if !journals.is_empty() {
            removals.push(Removal {
                label: t!("uninstall.logs", modules::DEFAULT_LOG_PATH),
                fix: format!("sudo rm {}*", modules::DEFAULT_LOG_PATH),
                apply: Box::new(move |ctx| journals.iter().try_for_each(|name| ctx.sys().remove_in(&log_dir, name, false))),
            });
        }
    }

    if file::exists(ctx, LOG_ROTATION_PATH) {
        removals.push(Removal {
            label: t!("uninstall.rotation", LOG_ROTATION_PATH),
            fix: format!("sudo rm {LOG_ROTATION_PATH}"),
            apply: Box::new(|ctx| remove_entry(ctx, LOG_ROTATION_PATH, false)),
        });
    }

    removals
}

/// Through the parent folder, so a link at the name is removed as a link and never followed.
fn remove_entry(ctx: &dyn sys::Context, path: &str, recursive: bool) -> sys::Result<()> {
    ctx.sys().remove_in(&dir(path), &base(path), recursive)
}

fn print_plan(ctx: &dyn sys::Context, stdout: &mut Stream, removals: &[Removal], binary: Option<&Removal>) {
    let _ = writeln!(stdout, "{}", t!("uninstall.removes"));

    for planned in removals.iter().chain(binary) {
        let _ = writeln!(stdout, "  - {}", planned.label);
    }

    let _ = writeln!(stdout);
    let _ = writeln!(stdout, "{}", t!("uninstall.keeps"));

    for kept in kept_lines(ctx) {
        let _ = writeln!(stdout, "  - {kept}");
    }

    let _ = writeln!(stdout);
}

fn kept_lines(ctx: &dyn sys::Context) -> Vec<String> {
    let mut kept = vec![
        t!("uninstall.keep.services"),
        t!("uninstall.keep.dev"),
        t!("uninstall.keep.exposure"),
        t!("uninstall.keep.hardening"),
        t!("uninstall.keep.keys"),
    ];

    if file::exists(ctx, sys::env::PATH) {
        kept.push(t!("uninstall.keep.env", sys::env::PATH));
    }

    match ctx.sys().read_file(sudo::PATH) {
        Err(_) => {}
        Ok(raw) if raw == sudo::RESTRICTED.as_bytes() => {}
        Ok(raw) if raw == sudo::PASSWORD.as_bytes() => kept.push(t!("uninstall.keep.sudo.password", sudo::PATH)),
        Ok(raw) if raw == sudo::OPEN.as_bytes() => kept.push(t!("uninstall.keep.sudo.open", sudo::PATH)),
        Ok(_) => kept.push(t!("uninstall.keep.sudo.other", sudo::PATH)),
    }

    kept
}

fn confirm(stdin: Input, stdout: &mut Stream) -> bool {
    let _ = write!(stdout, "{}", t!("uninstall.confirm"));
    let _ = stdout.flush();

    let mut answer = String::new();
    let _ = BufReader::new(stdin).read_line(&mut answer);

    CONFIRMED_ANSWERS.contains(&answer.trim().to_lowercase().as_str())
}

fn apply(ctx: &dyn sys::Context, stdout: &mut Stream, removals: &[Removal]) -> usize {
    let mut failed = 0;

    for planned in removals {
        if let Err(error) = (planned.apply)(ctx) {
            failed += 1;

            let _ = writeln!(stdout, "  ✗ {}\n    {error}\n    {}", planned.label, t!("uninstall.fix", &planned.fix));

            continue;
        }

        let _ = writeln!(stdout, "  ✓ {}", planned.label);
    }

    failed
}
