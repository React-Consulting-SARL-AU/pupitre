use std::sync::Arc;

use sys::{Command, Sys};

mod parse;
mod result;
mod verdict;

pub use result::{Decimal, Port, ProbeResult};
pub use verdict::{
    KIND_BARE, KIND_INCOMPATIBLE, KIND_MANAGED, KIND_OCCUPIED, LEVEL_BLOCKED, LEVEL_READY, LEVEL_WARNING, MIN_RAM_MB, Machine,
    SUPPORTED_ARCH, SUPPORTED_OS, SUPPORTED_VERSIONS, Verdict, decide,
};

/// probe.sh reaches a bare machine over `ssh <host> 'sh -s' < probe.sh`, before any binary is sent; the Go tree keeps the one copy.
pub const SCRIPT: &str = include_str!("../../../../agent/internal/probe/probe.sh");

pub const DEFAULT_PROJECTS_DIR: &str = "/home/dev/projects";

const AGENT_PATH: &str = "/usr/local/bin/pupitred";
const REPORT_PATH: &str = "/var/lib/pupitre/report.json";
const OS_RELEASE_PATH: &str = "/etc/os-release";
const PASSWD_PATH: &str = "/etc/passwd";
const MEM_INFO_PATH: &str = "/proc/meminfo";

const DOCKER_PATHS: [&str; 4] = ["/usr/bin/docker", "/usr/local/bin/docker", "/var/lib/docker", "/run/docker.sock"];

const PANELS: [(&str, &[&str]); 4] = [
    ("cPanel", &["/usr/local/cpanel"]),
    ("Plesk", &["/usr/local/psa", "/opt/psa"]),
    ("CloudPanel", &["/home/clp", "/etc/cloudpanel"]),
    ("aaPanel", &["/www/server/panel"]),
];

#[derive(Clone)]
pub struct Options {
    pub sys: Arc<dyn Sys>,
    pub root: String,
    pub projects_dir: String,
    pub version: String,
}

pub fn register_commands(server: &mut protocol::Server, options: Options) {
    server.register("probe", move |_, _| Ok::<_, protocol::Error>(run(&options)));
}

pub fn run(options: &Options) -> ProbeResult {
    let projects = if options.projects_dir.is_empty() { DEFAULT_PROJECTS_DIR } else { &options.projects_dir };
    let reader = Prober { sys: options.sys.as_ref(), root: &options.root, projects, current: &options.version };

    let machine = reader.machine();

    ProbeResult {
        os: machine.os.clone(),
        version: machine.version.clone(),
        arch: machine.arch.clone(),
        ram_mb: machine.ram_mb,
        disk_free_gb: machine.disk_free_gb.clone(),
        sudo: machine.sudo,
        ports: machine.ports.clone(),
        docker: machine.docker,
        panel: optional(&machine.panel),
        agent_version: optional(&machine.agent_version),
        installed_modules: parse::installed_modules(&reader.read(REPORT_PATH)),
        verdict: decide(&machine),
    }
}

fn optional(value: &str) -> Option<String> {
    (!value.is_empty()).then(|| value.to_string())
}

struct Prober<'a> {
    sys: &'a dyn Sys,
    root: &'a str,
    projects: &'a str,
    current: &'a str,
}

impl Prober<'_> {
    fn machine(&self) -> Machine {
        let (os, version) = parse::os_release(&self.read(OS_RELEASE_PATH));

        Machine {
            os,
            version,
            arch: parse::normalize_arch(self.output(&["uname", "-m"]).trim()).to_string(),
            ram_mb: self.ram_mb(),
            disk_free_gb: parse::gigabytes(self.disk_free()),
            sudo: self.sudo(),
            ports: self.ports(),
            docker: self.docker(),
            panel: self.panel(),
            agent_version: self.agent_version(),
            users: parse::users(&self.read(PASSWD_PATH)),
            current: self.current.to_string(),
        }
    }

    fn ram_mb(&self) -> i64 {
        let mut total = parse::free_bytes(&self.output(&["free", "-b"]));
        if total == 0 {
            total = parse::mem_info_bytes(&self.read(MEM_INFO_PATH));
        }

        total / 1048576
    }

    /// The projects folder often lives on its own volume; the smaller of the two is the one that will run out.
    fn disk_free(&self) -> i64 {
        let root = parse::avail_bytes(&self.output(&["df", "-P", "-B1", "/"]));
        let projects = parse::avail_bytes(&self.output(&["df", "-P", "-B1", &self.existing_dir(self.projects)]));

        smallest(root, projects)
    }

    fn existing_dir(&self, dir: &str) -> String {
        let mut dir = dir.to_string();

        while !dir.is_empty() && dir != "/" && dir != "." {
            if matches!(self.sys.exists(&dir), Ok(true)) {
                return dir;
            }

            dir = parent(&dir);
        }

        "/".to_string()
    }

    fn sudo(&self) -> bool {
        if self.output(&["id", "-u"]).trim() == "0" {
            return true;
        }

        if self.sys.run(Command::new(&["sudo", "-n", "true"])).is_ok() {
            return true;
        }

        // Decision 0015: a secured dev runs only `pupitred serve` without a password; -l checks that rule without running it.
        if !self.exists(AGENT_PATH) {
            return false;
        }

        self.sys.run(Command::new(&["sudo", "-n", "-l", &format!("{}{AGENT_PATH}", self.root), "serve"])).is_ok()
    }

    fn ports(&self) -> Vec<Port> {
        let out = self.output(&["ss", "-ltnp"]);
        if !out.trim().is_empty() {
            return parse::ss(&out);
        }

        parse::netstat(&self.output(&["netstat", "-ltnp"]))
    }

    fn docker(&self) -> bool {
        DOCKER_PATHS.iter().any(|candidate| self.exists(candidate))
    }

    fn panel(&self) -> String {
        PANELS.iter().find(|(_, dirs)| dirs.iter().any(|dir| self.exists(dir))).map(|(name, _)| name.to_string()).unwrap_or_default()
    }

    fn agent_version(&self) -> String {
        if !self.exists(AGENT_PATH) {
            return String::new();
        }

        parse::agent_version(&self.output(&[&format!("{}{AGENT_PATH}", self.root), "version"]))
    }

    fn read(&self, name: &str) -> Vec<u8> {
        self.sys.read_file(&format!("{}{name}", self.root)).unwrap_or_default()
    }

    fn exists(&self, name: &str) -> bool {
        matches!(self.sys.exists(&format!("{}{name}", self.root)), Ok(true))
    }

    fn output(&self, argv: &[&str]) -> String {
        self.sys.run(Command::new(argv)).map(|out| out.stdout).unwrap_or_default()
    }
}

/// path.Dir for the absolute folders a probe walks up: everything to the last slash, trailing slashes dropped.
fn parent(dir: &str) -> String {
    let Some(at) = dir.rfind('/') else {
        return ".".to_string();
    };

    match dir[..=at].trim_end_matches('/') {
        "" => "/".to_string(),
        head => head.to_string(),
    }
}

fn smallest(first: i64, second: i64) -> i64 {
    match (first, second) {
        (0, _) => second,
        (_, 0) => first,
        _ => first.min(second),
    }
}

#[cfg(test)]
mod tests;
