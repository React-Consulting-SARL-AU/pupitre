use std::path::{Path, PathBuf};
use std::process::Stdio;

use crate::installer::Relaunch;
use crate::run::{Installer, VerifiedUpdate};

const WAIT_FOR_EXIT: &str = "while kill -0 \"$0\" 2>/dev/null; do sleep 0.2; done";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Detached {
    pub program: String,
    pub args: Vec<String>,
}

/// Starts a helper that outlives this process; the real one is `ProcessLauncher`, tests record instead.
pub trait Launcher {
    fn launch(&self, command: &Detached) -> Result<(), String>;
}

pub struct ProcessLauncher;

impl Launcher for ProcessLauncher {
    fn launch(&self, command: &Detached) -> Result<(), String> {
        std::process::Command::new(&command.program)
            .args(&command.args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(drop)
            .map_err(|error| error.to_string())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reopen {
    /// `open -n` on the bundle: LaunchServices starts it as a fresh app.
    MacBundle,
    /// The AppImage runs itself again.
    Exec,
}

/// The helper waits for `pid` to be gone first: otherwise the new start would meet the old single-instance lock.
pub fn relaunch_command(reopen: Reopen, pid: u32, app: &Path) -> Detached {
    let start = match reopen {
        Reopen::MacBundle => "exec /usr/bin/open -n \"$1\"",
        Reopen::Exec => "exec \"$1\"",
    };

    Detached {
        program: "/bin/sh".to_owned(),
        args: vec![
            "-c".to_owned(),
            format!("{WAIT_FOR_EXIT}; {start}"),
            pid.to_string(),
            app.to_string_lossy().into_owned(),
        ],
    }
}

pub struct AfterExit<L: Launcher> {
    pub launcher: L,
    pub pid: u32,
    pub reopen: Reopen,
}

impl<L: Launcher> Relaunch for AfterExit<L> {
    fn relaunch(&self, app: &Path) -> Result<(), String> {
        self.launcher
            .launch(&relaunch_command(self.reopen, self.pid, app))
    }
}

fn powershell_quoted(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

/// Inno Setup replaces the installed files once the app has quit, silently, then the app starts again.
pub fn windows_install_command(pid: u32, installer: &Path, app: &Path) -> Detached {
    let script = format!(
        "Wait-Process -Id {pid} -ErrorAction SilentlyContinue; \
         Start-Process -Wait -FilePath {} -ArgumentList '/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART'; \
         Start-Process -FilePath {}",
        powershell_quoted(&installer.to_string_lossy()),
        powershell_quoted(&app.to_string_lossy()),
    );

    Detached {
        program: "powershell.exe".to_owned(),
        args: vec![
            "-NoProfile".to_owned(),
            "-NonInteractive".to_owned(),
            "-WindowStyle".to_owned(),
            "Hidden".to_owned(),
            "-Command".to_owned(),
            script,
        ],
    }
}

/// No previous copy is kept on Windows: the installer owns the folder, so a failed start is reinstalled by hand.
pub struct WindowsInstaller<L: Launcher> {
    pub launcher: L,
    pub pid: u32,
    pub app: PathBuf,
}

impl<L: Launcher> Installer for WindowsInstaller<L> {
    fn apply(&self, update: &VerifiedUpdate) -> Result<(), String> {
        self.launcher
            .launch(&windows_install_command(self.pid, &update.file, &self.app))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    #[derive(Default)]
    struct Recorded(RefCell<Vec<Detached>>);

    impl Launcher for &Recorded {
        fn launch(&self, command: &Detached) -> Result<(), String> {
            self.0.borrow_mut().push(command.clone());
            Ok(())
        }
    }

    #[test]
    fn a_mac_relaunch_waits_then_opens_a_new_instance() {
        let recorded = Recorded::default();
        let relaunch = AfterExit {
            launcher: &recorded,
            pid: 4242,
            reopen: Reopen::MacBundle,
        };

        relaunch
            .relaunch(Path::new("/Applications/Pupitre.app"))
            .expect("relaunch");

        let commands = recorded.0.borrow();
        assert_eq!(commands[0].program, "/bin/sh");
        assert_eq!(
            commands[0].args,
            [
                "-c",
                "while kill -0 \"$0\" 2>/dev/null; do sleep 0.2; done; exec /usr/bin/open -n \"$1\"",
                "4242",
                "/Applications/Pupitre.app",
            ]
        );
    }

    #[test]
    fn paths_reach_the_shell_as_arguments_never_as_code() {
        let command = relaunch_command(
            Reopen::Exec,
            1,
            Path::new("/tmp/a\"; rm -rf ~; \".AppImage"),
        );

        assert_eq!(
            command.args[1],
            "while kill -0 \"$0\" 2>/dev/null; do sleep 0.2; done; exec \"$1\""
        );
        assert_eq!(command.args[3], "/tmp/a\"; rm -rf ~; \".AppImage");
    }

    #[test]
    fn the_windows_installer_runs_silently_after_exit_then_restarts_the_app() {
        let recorded = Recorded::default();
        let installer = WindowsInstaller {
            launcher: &recorded,
            pid: 7,
            app: PathBuf::from("C:\\Users\\o'neil\\AppData\\Local\\Programs\\Pupitre\\Pupitre.exe"),
        };
        let update = VerifiedUpdate {
            version: "3.0.0".into(),
            file: PathBuf::from("C:\\Temp\\Pupitre-3.0.0-x64.exe"),
            format: "exe".into(),
            sha256: String::new(),
        };

        installer.apply(&update).expect("apply");

        let script = recorded.0.borrow()[0]
            .args
            .last()
            .cloned()
            .unwrap_or_default();

        assert!(script.starts_with("Wait-Process -Id 7 "));
        assert!(
            script.contains(
                "-FilePath 'C:\\Temp\\Pupitre-3.0.0-x64.exe' -ArgumentList '/VERYSILENT'"
            )
        );
        assert!(script.ends_with("Start-Process -FilePath 'C:\\Users\\o''neil\\AppData\\Local\\Programs\\Pupitre\\Pupitre.exe'"));
    }

    #[cfg(unix)]
    #[test]
    fn the_helper_script_waits_for_a_gone_process_then_execs() {
        let mut gone = std::process::Command::new("/usr/bin/true")
            .spawn()
            .expect("spawn");
        let pid = gone.id();
        let _ = gone.wait();
        let command = relaunch_command(Reopen::Exec, pid, Path::new("/usr/bin/true"));

        let status = std::process::Command::new(&command.program)
            .args(&command.args)
            .status()
            .expect("sh");

        assert!(status.success());
    }

    #[cfg(unix)]
    #[test]
    fn the_process_launcher_starts_a_detached_program() {
        let started = ProcessLauncher.launch(&Detached {
            program: "/usr/bin/true".into(),
            args: vec![],
        });
        let missing = ProcessLauncher.launch(&Detached {
            program: "/nonexistent/helper".into(),
            args: vec![],
        });

        assert!(started.is_ok());
        assert!(missing.is_err());
    }
}
