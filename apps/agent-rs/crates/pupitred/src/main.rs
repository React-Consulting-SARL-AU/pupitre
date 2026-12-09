use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use contract::{ConfigRevision, Manifest};
use modules::{ContextOptions, Engine, Registry};
use selfupdate::VERSION;
use sys::Sys;

mod backups;
mod cli;
mod cli_backup;
mod cli_binary;
mod cli_daemon;
mod cli_env;
mod cli_gate;
mod cli_keys;
mod cli_mcp;
mod cli_migrate;
mod cli_resume;
mod cli_uninstall;
mod error_reports;

#[cfg(test)]
mod tests;

pub(crate) type Getenv = Arc<dyn Fn(&str) -> String + Send + Sync>;

/// One end of the terminal or the session, shared by whatever writes to it.
#[derive(Clone)]
pub(crate) struct Stream(Arc<Mutex<Box<dyn Write + Send>>>);

impl Stream {
    pub fn new(writer: impl Write + Send + 'static) -> Stream {
        Stream(Arc::new(Mutex::new(Box::new(writer))))
    }
}

impl Write for Stream {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).write(data)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).flush()
    }
}

pub(crate) type Input = Box<dyn Read + Send>;

/// What Go reached through globals: the machine, the catalogue, the environment and who runs the binary.
pub(crate) struct Cli {
    pub sys: Arc<dyn Sys>,
    pub registry: Arc<Registry>,
    pub getenv: Getenv,
    pub euid: daemon::Euid,
    /// Standard input is a character device, as a terminal is.
    pub terminal: Arc<dyn Fn() -> bool + Send + Sync>,
    pub cwd: Arc<dyn Fn() -> Option<String> + Send + Sync>,
}

fn main() {
    protocol::silence_handler_panics();
    error_reports::install();

    let argv: Vec<String> = std::env::args_os().map(|arg| arg.to_string_lossy().into_owned()).collect();
    let code =
        Cli::real().run(&cli::arguments(&argv), Box::new(std::io::stdin()), Stream::new(std::io::stdout()), Stream::new(std::io::stderr()));

    let _ = std::io::stdout().flush();

    std::process::exit(code);
}

pub(crate) fn catalog() -> Registry {
    let mut registry = Registry::new();

    ai::register(&mut registry);
    core_modules::register(&mut registry);
    db::register(&mut registry);
    editor::register(&mut registry);
    exposure::register(&mut registry);
    runtime::register(&mut registry);
    tool::register(&mut registry);

    registry
}

pub(crate) fn usage(stderr: &mut dyn Write) {
    let _ = writeln!(
        stderr,
        "usage: pupitred <serve [--privileged]|daemon|enroll|install [--only=id,id] [--skip=id,id]|migrate [--status] [--restore=NAME]|probe [--script] [--projects=DIR]|report|resume|env|dev|mcp|gate|backup open [--salt=B64|--private-key] FILE|keys reset --key KEY|FILE.pub|uninstall [--yes]|binary install [--privileged] [--allow-downgrade] < HEADER+FILE|version [--json]>"
    );
}

/// sudo runs exactly `pupitred serve` without a password (decision 0015): that line is the limited session, any other is refused.
pub(crate) fn serve_mode(args: &[String]) -> Option<bool> {
    match args {
        [] => Some(true),
        [flag] if flag == "--privileged" => Some(false),
        _ => None,
    }
}

impl Cli {
    fn real() -> Cli {
        Cli {
            sys: Arc::new(sys::Real),
            registry: Arc::new(catalog()),
            getenv: Arc::new(|name| std::env::var_os(name).map(|value| value.to_string_lossy().into_owned()).unwrap_or_default()),
            // SAFETY: geteuid has no preconditions and cannot fail.
            euid: Arc::new(|| unsafe { libc::geteuid() }),
            terminal: Arc::new(cli_uninstall::stdin_is_a_terminal),
            cwd: Arc::new(cli_env::getwd),
        }
    }

    pub fn run(&self, args: &[String], stdin: Input, mut stdout: Stream, mut stderr: Stream) -> i32 {
        let Some(command) = args.first() else {
            usage(&mut stderr);
            return 2;
        };

        // A protocol session states its language in hello; a terminal states it through its shell.
        if command != "serve" {
            i18n::from_env(|name| (self.getenv)(name));
        }

        let rest = &args[1..];

        match command.as_str() {
            "version" => {
                if rest.first().is_some_and(|flag| flag == "--json") {
                    return print_identity(&mut stdout);
                }

                let _ = writeln!(stdout, "pupitred {VERSION}");
                0
            }
            cli_env::COMMAND => self.run_env(rest, &mut stdout, &mut stderr),
            migrate::COMMAND => cli_migrate::run_migrate(&self.new_migrator(&self.new_engine()), rest, &mut stdout, &mut stderr),
            "serve" => self.serve(rest, stdin, stdout, stderr),
            "daemon" => cli_daemon::run_daemon(self),
            "enroll" => cli_daemon::run_enroll(&self.new_daemon(&self.new_engine()), stdin, &mut stderr),
            "install" => {
                let engine = self.new_engine();
                let migrator = self.new_migrator(&engine);

                brought(&migrator, &engine);
                cli::run_install(&engine, migrator.state(), rest, &mut stderr)
            }
            "report" => cli::run_report(&self.new_engine(), &mut stdout, &mut stderr),
            "probe" => cli::run_probe(self.probe_options(&self.new_engine()), rest, &mut stdout, &mut stderr),
            devcli::COMMAND => self.run_dev(&self.new_engine(), rest, stdout, stderr),
            cli_mcp::COMMAND => self.run_mcp(&self.new_engine(), stdin, stdout, stderr),
            "resume" => {
                let engine = self.new_engine();
                let migrator = self.new_migrator(&engine);

                brought(&migrator, &engine);
                cli_resume::run_resume(&state::Reader::from_engine(&engine, self.state_options()), migrator.state(), &mut stdout)
            }
            cli_gate::COMMAND => cli_gate::run_gate(rest, stderr),
            "backup" => cli_backup::run_backup(rest, stdin, &mut stdout, &mut stderr),
            "binary" => {
                let engine = self.new_engine();
                let options = self.upgrade_options(&engine, Arc::new(self.new_migrator(&engine)));
                let binary_path = options.binary_path.clone();

                cli_binary::run_binary(&selfupdate::Upgrader::new(options), &binary_path, rest, stdin, &mut stdout, &mut stderr)
            }
            cli_keys::COMMAND => self.run_keys(&self.new_engine(), rest, &mut stdout, &mut stderr),
            cli_uninstall::COMMAND => self.run_uninstall(rest, stdin, &mut stdout, &mut stderr),
            _ => {
                usage(&mut stderr);
                2
            }
        }
    }

    fn serve(&self, args: &[String], stdin: Input, stdout: Stream, mut stderr: Stream) -> i32 {
        let Some(limited) = serve_mode(args) else {
            usage(&mut stderr);
            return 2;
        };

        // A dropped channel ends the session, not the command: the write fails and the work goes on.
        // SAFETY: ignoring a signal installs no handler and touches no Rust state.
        unsafe { libc::signal(libc::SIGHUP, libc::SIG_IGN) };

        let engine = self.new_engine();
        let server = self.new_server(&engine, limited);

        // Beside the session, never before hello: a tunnel restart takes half a minute.
        let settled = {
            let engine = engine.clone();

            // A refusal leaves the steps in the journal; the next session, or tunnel.sync, tries again.
            std::thread::spawn(move || exposure::settle(&engine))
        };

        let served = server.serve(stdin, stdout);
        let _ = settled.join();

        if let Err(error) = served {
            let _ = writeln!(stderr, "{error}");
            return 1;
        }

        0
    }

    pub(crate) fn env(&self, name: &str) -> String {
        (self.getenv)(name)
    }

    pub(crate) fn path_from_env(&self, name: &str, fallback: &str) -> String {
        let value = self.env(name);

        if value.is_empty() { fallback.to_string() } else { value }
    }

    /// Migrates before any read; a machine already at the revision answers without a lock, as every extra channel does.
    pub(crate) fn new_server(&self, engine: &Arc<Engine>, limited: bool) -> protocol::Server {
        let migrator = Arc::new(self.new_migrator(engine));
        brought(&migrator, engine);

        let reader = Arc::new(state::Reader::from_engine(engine, self.state_options()).with_journal(&engine.log_path));
        let resolver = self.new_resolver(engine);
        let config = migrator.clone();
        let (machine, server_id_path) = (engine.sys.clone(), self.server_id_path());

        let mut server = protocol::Server::new(protocol::Options {
            agent_version: VERSION.to_string(),
            config: Some(Arc::new(move || config.state())),
            license: Some(Arc::new(move || resolver.state())),
            server_id: Some(Arc::new(move || platform::load_server_id(machine.as_ref(), &server_id_path))),
            limited,
            ..protocol::Options::default()
        });

        modules::register_commands(&mut server, engine.clone());
        ai::register_commands(&mut server, engine.clone());
        core_modules::register_commands(&mut server, engine.clone());
        db::register_commands(&mut server, engine.clone());
        exposure::register_commands(&mut server, engine.clone());
        tool::register_commands(&mut server, engine.clone());
        probe::register_commands(&mut server, self.probe_options(engine));
        selfupdate::register_commands(&mut server, self.upgrade_options(engine, migrator.clone()));
        migrate::register_commands(&mut server, migrator);
        daemon::register_commands(&mut server, self.daemon_options(engine));
        state::register_commands(&mut server, reader.clone());
        backup::register_commands(&mut server, self.new_backups(engine, reader));
        gate::access::register_commands(
            &mut server,
            Arc::new(gate::access::Store::new(gate::access::Options {
                ctx: Arc::new(cli_uninstall::Unjournaled { sys: engine.sys.clone() }),
                lock: self.path_from_env("PUPITRE_ACCESS_LOCK_PATH", gate::access::DEFAULT_LOCK_PATH),
                now: engine.now.clone(),
            })),
        );

        server
    }

    pub(crate) fn server_id_path(&self) -> String {
        self.path_from_env("PUPITRE_SERVER_ID_PATH", platform::DEFAULT_SERVER_ID_PATH)
    }

    /// The grace between C-c and the kill lets a dev server close its port.
    pub(crate) fn state_options(&self) -> state::Options {
        state::Options {
            tmux: tmux::Options { grace: Duration::from_millis(400), ..tmux::Options::default() },
            paths: registry::Paths {
                backups: self.path_from_env("PUPITRE_BACKUPS_PATH", migrate::DEFAULT_BACKUPS),
                lock: self.projects_lock_path(),
                ..registry::Paths::default()
            },
            install_lock: self.path_from_env("PUPITRE_PROJECT_INSTALL_LOCK_PATH", state::DEFAULT_INSTALL_LOCK),
            ..state::Options::default()
        }
    }

    /// One lock for every writer of the registry: project.add in the state reader, a domain move in the exposure module.
    fn projects_lock_path(&self) -> String {
        self.path_from_env("PUPITRE_PROJECTS_LOCK_PATH", registry::DEFAULT_LOCK)
    }

    pub(crate) fn new_daemon(&self, engine: &Arc<Engine>) -> daemon::Daemon {
        let migrator = Arc::new(self.new_migrator(engine));
        brought(&migrator, engine);

        let reader = Arc::new(state::Reader::from_engine(engine, self.state_options()).with_journal(&engine.log_path));
        let backups = self.new_backups(engine, reader.clone());

        daemon::Daemon::new(daemon::Options {
            reader: Some(reader),
            backups: Some(Arc::new(backups::Backups(backups))),
            refresh: Some(refresher(engine.clone(), migrator)),
            ..self.daemon_options(engine)
        })
    }

    pub(crate) fn daemon_options(&self, engine: &Engine) -> daemon::Options {
        daemon::Options {
            license: Some(Arc::new(self.new_resolver(engine))),
            agent_version: VERSION.to_string(),
            token_path: self.token_path(),
            server_id_path: self.server_id_path(),
            keys_path: self.keys_path(),
            signers_path: self.signers_path(),
            keys_lock: self.keys_lock_path(),
            euid: Some(self.euid.clone()),
            host_key_path: self.path_from_env("PUPITRE_HOST_KEY_PATH", daemon::DEFAULT_HOST_KEY_PATH),
            log_path: engine.log_path.clone(),
            platform: self.platform_client(),
            ..daemon::Options::new(engine.sys.clone())
        }
    }

    pub(crate) fn platform_client(&self) -> platform::Client {
        platform::Client { base_url: self.env("PUPITRE_PLATFORM_URL"), version: VERSION.to_string(), ..platform::Client::default() }
    }

    pub(crate) fn new_resolver(&self, engine: &Engine) -> license::Resolver {
        license::Resolver::new(license::Options {
            sys: Some(engine.sys.clone()),
            cache_path: self.license_path(),
            token_path: self.token_path(),
            ..license::Options::default()
        })
    }

    pub(crate) fn token_path(&self) -> String {
        self.path_from_env("PUPITRE_TOKEN_PATH", platform::DEFAULT_TOKEN_PATH)
    }

    pub(crate) fn license_path(&self) -> String {
        self.path_from_env("PUPITRE_LICENSE_PATH", license::DEFAULT_CACHE_PATH)
    }

    pub(crate) fn upgrade_options(&self, engine: &Engine, migrator: Arc<migrate::Runner>) -> selfupdate::Options {
        selfupdate::Options {
            version: VERSION.to_string(),
            binary_path: self.path_from_env("PUPITRE_BINARY_PATH", selfupdate::DEFAULT_BINARY_PATH),
            token_path: self.token_path(),
            log_path: engine.log_path.clone(),
            platform: self.platform_client(),
            migrator: Some(migrator),
            upgrade_lock: self.path_from_env("PUPITRE_UPGRADE_LOCK_PATH", selfupdate::DEFAULT_LOCK_PATH),
            install_lock: engine.lock_path.clone(),
            ..selfupdate::Options::new(engine.sys.clone())
        }
    }

    pub(crate) fn probe_options(&self, engine: &Engine) -> probe::Options {
        probe::Options { sys: engine.sys.clone(), root: String::new(), projects_dir: String::new(), version: engine.agent_version.clone() }
    }

    pub(crate) fn new_engine(&self) -> Arc<Engine> {
        let mut engine = Engine::new(self.registry.clone(), self.sys.clone());
        engine.agent_version = VERSION.to_string();
        engine.report_path = self.path_from_env("PUPITRE_REPORT_PATH", modules::DEFAULT_REPORT_PATH);
        engine.log_path = self.path_from_env("PUPITRE_LOG_PATH", modules::DEFAULT_LOG_PATH);
        engine.install_path = self.path_from_env("PUPITRE_INSTALL_PATH", modules::DEFAULT_INSTALL_PATH);
        engine.lock_path = self.path_from_env("PUPITRE_LOCK_PATH", modules::DEFAULT_LOCK_PATH);
        engine.projects_lock_path = self.projects_lock_path();

        let resolver = self.new_resolver(&engine);
        engine.license = Some(Arc::new(move || resolver.current()));

        Arc::new(engine)
    }

    pub(crate) fn new_migrator(&self, engine: &Engine) -> migrate::Runner {
        migrate::Runner::new(self.migrate_options(engine))
    }

    fn migrate_options(&self, engine: &Engine) -> migrate::Options {
        migrate::Options {
            agent_version: VERSION.to_string(),
            logf: Some(journal_of(engine)),
            paths: migrate::Paths {
                install: engine.install_path.clone(),
                ledger: self.path_from_env("PUPITRE_LEDGER_PATH", migrate::DEFAULT_LEDGER),
                backups: self.path_from_env("PUPITRE_BACKUPS_PATH", migrate::DEFAULT_BACKUPS),
                lock: engine.lock_path.clone(),
                keys: self.keys_path(),
                signers: self.signers_path(),
                license: self.license_path(),
                ..migrate::Paths::default()
            },
            ..migrate::Options::new(engine.sys.clone())
        }
    }
}

/// The agent that upgrades to this binary asks it which protocol to greet it in.
fn print_identity(stdout: &mut dyn Write) -> i32 {
    let encoded = gocompat::json::marshal_string(&selfupdate::Identity::current());
    let _ = writeln!(stdout, "{encoded}");

    0
}

fn refresher(engine: Arc<Engine>, migrator: Arc<migrate::Runner>) -> daemon::Refresh {
    Arc::new(move || {
        let config: ConfigRevision = migrator.state();
        if !config.current() {
            return Err(Box::new(protocol::migration_required(config)));
        }

        engine.refresh(None).map(|_| ())
    })
}

/// A refused migration never stops the agent, or nobody could repair the server; the protocol refuses per command.
pub(crate) fn brought(migrator: &migrate::Runner, engine: &Engine) {
    let journal = journal_of(engine);

    match migrator.run() {
        Err(error) => journal(&format!("configuration migration could not run: {error}")),
        Ok(outcome) => {
            if !outcome.applied.is_empty() {
                journal(&format!("configuration migrated to revision {}", outcome.revision));
            }

            if let Some(failure) = &outcome.failure {
                journal(&format!("configuration migration {} ({}) refused: {}", failure.id, failure.slug, failure.message));
            }
        }
    }
}

pub(crate) fn journal_of(engine: &Engine) -> migrate::Logf {
    let journal = pupitred_context(engine);

    Arc::new(move |line| journal.log(line))
}

pub(crate) fn pupitred_context(engine: &Engine) -> modules::Context {
    modules::Context::new(ContextOptions {
        log_path: engine.log_path.clone(),
        ..ContextOptions::new(engine.sys.clone(), Manifest { id: "pupitred".to_string(), ..Manifest::default() })
    })
}
