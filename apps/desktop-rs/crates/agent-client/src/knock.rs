use std::path::{Path, PathBuf};
use std::time::Duration;

use data::ssh_config::{SshPaths, argument, is_ssh_host, is_ssh_user};

use crate::key_install::{
    ALONE, CONNECT_TIMEOUT_S, Rebuff, ask_ssh, installs_with_password, rebuff_of,
};
use crate::reach::{AddressReach, ReachFailure};
use crate::ssh_run::last_line;

/// An address and account typed before the server exists; `key_file` is offered too, when the picker gave one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerKnock {
    pub host: String,
    pub port: u32,
    pub user: String,
    pub key_file: Option<PathBuf>,
}

/// "Manual": the app cannot put its key there by itself, and says why before the server exists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerAccess {
    Opens,
    Password,
    Manual { rebuff: Rebuff, detail: String },
    ManualWindows,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerReach {
    Reached {
        ms: u64,
        software: String,
        access: ServerAccess,
    },
    Failed(KnockFailure),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KnockFailure {
    BadHost,
    BadUser,
    Reach(ReachFailure),
}

pub fn knock_args(target: &ServerKnock, paths: &SshPaths, identities: &[PathBuf]) -> Vec<String> {
    let mut args: Vec<String> = ALONE.iter().map(|part| (*part).to_owned()).collect();

    args.extend([
        "-F".to_owned(),
        paths.config_path.display().to_string(),
        "-o".to_owned(),
        "BatchMode=yes".to_owned(),
        "-o".to_owned(),
        "IdentitiesOnly=no".to_owned(),
        "-o".to_owned(),
        format!("ConnectTimeout={CONNECT_TIMEOUT_S}"),
        "-o".to_owned(),
        format!(
            "UserKnownHostsFile={}",
            argument(&paths.known_hosts_path.display().to_string())
        ),
        "-o".to_owned(),
        "StrictHostKeyChecking=accept-new".to_owned(),
        "-p".to_owned(),
        target.port.to_string(),
        "-l".to_owned(),
        target.user.clone(),
    ]);

    for path in identities.iter().chain(target.key_file.as_ref()) {
        args.extend(["-i".to_owned(), path.display().to_string()]);
    }

    args.extend([target.host.clone(), "true".to_owned()]);

    args
}

pub struct KnockOptions<'a> {
    pub ssh: &'a Path,
    pub identities: &'a [PathBuf],
    pub timeout: Duration,
    /// Drops the pin a mismatched host key hit, when no listed server owns it: a leftover, dropped once.
    pub forget_stale_pin: &'a dyn Fn() -> bool,
    /// Only a path the file picker handed out may reach `ssh -i`.
    pub designated: &'a dyn Fn(&Path) -> bool,
}

pub fn probe_access(
    target: &ServerKnock,
    paths: &SshPaths,
    options: &KnockOptions<'_>,
) -> ServerAccess {
    let offered = ServerKnock {
        key_file: target
            .key_file
            .clone()
            .filter(|path| (options.designated)(path)),
        ..target.clone()
    };
    let args = knock_args(&offered, paths, options.identities);
    let ask = || ask_ssh(options.ssh, args.clone(), "", Vec::new(), options.timeout);
    let mut ran = ask();

    if ran.code != Some(0)
        && rebuff_of(&ran.stderr) == Rebuff::HostKey
        && (options.forget_stale_pin)()
    {
        ran = ask();
    }

    if ran.code == Some(0) {
        return ServerAccess::Opens;
    }

    match rebuff_of(&ran.stderr) {
        Rebuff::Password if installs_with_password() => ServerAccess::Password,
        Rebuff::Password => ServerAccess::ManualWindows,
        rebuff => ServerAccess::Manual {
            rebuff,
            detail: last_line(&ran.stderr),
        },
    }
}

pub fn knock(
    target: &ServerKnock,
    paths: &SshPaths,
    reach: &dyn Fn(&str, u32) -> AddressReach,
    options: &KnockOptions<'_>,
) -> ServerReach {
    if !is_ssh_host(&target.host) {
        return ServerReach::Failed(KnockFailure::BadHost);
    }

    if !is_ssh_user(&target.user) {
        return ServerReach::Failed(KnockFailure::BadUser);
    }

    match reach(&target.host, target.port) {
        AddressReach::Failed(failure) => ServerReach::Failed(KnockFailure::Reach(failure)),
        AddressReach::Reached { ms, software } => ServerReach::Reached {
            ms,
            software,
            access: probe_access(target, paths, options),
        },
    }
}
