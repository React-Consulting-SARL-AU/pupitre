use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::Arc;

use contract::ErrorCode;
use gocompat::json::Value;
use i18n::t;
use protocol::{Raw, Sink};
use sys::Sys;

use crate::remote::{Caller, Launch, Remote, launch_sudo};

const SUDO: &str = "sudo";

/// The token and license cache are 0600 root: read from dev the machine looks unenrolled, so verbs go through sudo.
pub struct Elevation {
    pub sys: Arc<dyn Sys>,
    pub state: Vec<String>,
    pub euid: Arc<dyn Fn() -> u32 + Send + Sync>,
    pub look_path: LookPath,
    pub launch: Launch,
}

pub type LookPath = Arc<dyn Fn(&str) -> io::Result<String> + Send + Sync>;

/// The caller a verb runs through; the binary closes a remote one once the verb is done.
pub enum Elevated<L> {
    Local(L),
    Remote(Remote),
}

impl<L: Caller> Caller for Elevated<L> {
    fn call(&self, cmd: &str, params: &Value, emit: Option<Sink>) -> Result<Raw, protocol::Error> {
        match self {
            Elevated::Local(local) => local.call(cmd, params, emit),
            Elevated::Remote(remote) => remote.call(cmd, params, emit),
        }
    }
}

pub fn real_elevation(machine: Arc<dyn Sys>, state: &[&str]) -> Elevation {
    Elevation {
        sys: machine,
        state: state.iter().map(|path| path.to_string()).collect(),
        euid: Arc::new(|| unsafe { libc::geteuid() }),
        look_path: Arc::new(look_path),
        launch: Arc::new(launch_sudo),
    }
}

impl Elevation {
    pub fn caller<L>(&self, local: impl FnOnce() -> L, version: &str) -> Result<Elevated<L>, protocol::Error> {
        if (self.euid)() == 0 || !self.sealed() {
            return Ok(Elevated::Local(local()));
        }

        let path = (self.look_path)(SUDO).map_err(|_| {
            protocol::Error::new(ErrorCode::LicenseRequired, t!("devcli.elevate.required")).with_fix(t!("devcli.elevate.root.fix"))
        })?;

        Ok(Elevated::Remote(Remote::new(&path, version, self.launch.clone())))
    }

    /// An absent file is an unenrolled machine root would read the same way; only a permission refusal calls for root.
    fn sealed(&self) -> bool {
        self.state.iter().any(|path| match self.sys.read_file(path) {
            Err(error) => error.errno().is_some_and(|code| io::Error::from_raw_os_error(code).kind() == io::ErrorKind::PermissionDenied),
            Ok(_) => false,
        })
    }
}

/// exec.LookPath: the first executable of that name along PATH, never one found relative to the working directory.
pub fn look_path(name: &str) -> io::Result<String> {
    let path = std::env::var("PATH").unwrap_or_default();

    for dir in path.split(':') {
        let candidate = Path::new(if dir.is_empty() { "." } else { dir }).join(name);

        let executable = std::fs::metadata(&candidate).is_ok_and(|meta| !meta.is_dir() && meta.permissions().mode() & 0o111 != 0);

        if executable && candidate.is_absolute() {
            return Ok(candidate.to_string_lossy().into_owned());
        }
    }

    Err(io::Error::new(io::ErrorKind::NotFound, format!("exec: {}: executable file not found in $PATH", gocompat::fmt::quote(name))))
}
