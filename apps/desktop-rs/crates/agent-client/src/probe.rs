use std::path::Path;
use std::time::Duration;

use contract::schema::ProbeResult;

use crate::ssh_run::{SshCommand, SshRun, last_line, run_ssh};

/// `sh -s` runs the script from stdin: probing a machine must leave nothing written on it.
pub const PROBE_REMOTE_COMMAND: &str = "sh -s";

pub const PROBE_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ProbeFailure {
    #[error("the server could not be probed: {detail}")]
    Unreachable { detail: String },
    #[error("the probe did not finish within {} s", .after.as_secs())]
    Timeout { after: Duration },
    #[error("the probe answered in a form this app does not read")]
    Unreadable,
}

pub fn probe_ssh_args(args: &[String]) -> Vec<String> {
    let mut all = vec!["-o".to_owned(), "BatchMode=yes".to_owned()];

    all.extend(args.iter().cloned());
    all.push(PROBE_REMOTE_COMMAND.to_owned());

    all
}

/// A login banner, a motd or a `sudo` warning share stdout with the report: the last probe line wins.
pub fn parse_probe(output: &str) -> Option<ProbeResult> {
    output
        .lines()
        .rev()
        .filter(|line| line.trim_start().starts_with('{'))
        .find_map(|line| serde_json::from_str(line.trim()).ok())
}

pub fn run_shell_probe(
    ssh: &Path,
    args: &[String],
    script: &str,
    timeout: Duration,
) -> Result<ProbeResult, ProbeFailure> {
    let run = run_ssh(SshCommand {
        program: ssh,
        args: probe_ssh_args(args),
        stdin: script.as_bytes().to_vec(),
        env: Vec::new(),
        timeout,
        scope: "probe",
    });

    let (code, stdout, stderr) = match run {
        SshRun::Failed { message } => return Err(ProbeFailure::Unreachable { detail: message }),
        SshRun::Timeout { .. } => return Err(ProbeFailure::Timeout { after: timeout }),
        SshRun::Exited {
            code,
            stdout,
            stderr,
        } => (code, stdout, stderr),
    };

    if let Some(probe) = parse_probe(&stdout) {
        return Ok(probe);
    }

    if code == Some(0) {
        Err(ProbeFailure::Unreadable)
    } else {
        Err(ProbeFailure::Unreachable {
            detail: last_line(&stderr),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use crate::ssh_run::tests::fake_ssh;

    const PROBE: &str = r#"{"os":"ubuntu","version":"24.04","arch":"amd64","ram_mb":4096,"disk_free_gb":40.5,"sudo":true,"docker":false,"panel":null,"agent_version":null,"installed_modules":[],"ports":[],"verdict":{"level":"ready","kind":"bare","reasons":[],"fixes":[]}}"#;

    #[test]
    fn the_last_probe_line_wins_over_a_banner() {
        let output = format!("Welcome!\n{{not json\n{PROBE}\n");

        assert_eq!(
            parse_probe(&output).map(|probe| probe.arch),
            Some("amd64".to_owned())
        );
        assert!(parse_probe("motd only\n").is_none());
    }

    #[cfg(unix)]
    #[test]
    fn a_probe_runs_its_script_on_stdin_and_reads_the_answer() {
        let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let ssh = fake_ssh(
            folder.path(),
            "ssh",
            &format!("cat >/dev/null; echo 'motd'; echo '{PROBE}'"),
        );

        let probe = run_shell_probe(&ssh, &["host".to_owned()], "echo probe", PROBE_TIMEOUT);

        assert_eq!(probe.map(|probe| probe.os), Ok("ubuntu".to_owned()));
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_silent_or_slow_probe_is_named() {
        let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let refused = fake_ssh(
            folder.path(),
            "refused",
            "echo 'Permission denied (publickey).' >&2; exit 255",
        );
        let mute = fake_ssh(folder.path(), "mute", "exit 0");
        let slow = fake_ssh(folder.path(), "slow", "sleep 5");
        let after = Duration::from_millis(200);

        assert_eq!(
            run_shell_probe(&refused, &[], "", PROBE_TIMEOUT),
            Err(ProbeFailure::Unreachable {
                detail: "Permission denied (publickey).".to_owned()
            })
        );
        assert_eq!(
            run_shell_probe(&mute, &[], "", PROBE_TIMEOUT),
            Err(ProbeFailure::Unreadable)
        );
        assert_eq!(
            run_shell_probe(&slow, &[], "", after),
            Err(ProbeFailure::Timeout { after })
        );
    }
}
