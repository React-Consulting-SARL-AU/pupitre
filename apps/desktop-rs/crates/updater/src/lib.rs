mod download;
mod feed;
mod guard;
mod installer;
mod plan;
mod relaunch;
mod run;
mod state;
mod swap;
mod ureq_http;
mod verify;

pub use download::{Downloader, Http, HttpResponse};
pub use feed::{Build, Manifest, Target};
pub use guard::{LaunchGuard, StartVerdict};
#[cfg(unix)]
pub use installer::AppImageInstaller;
pub use installer::{MacInstaller, Relaunch};
pub use plan::{BuildConfig, CHECK_EVERY, Installed, Off, UpdatePlan, update_plan};
pub use relaunch::{
    AfterExit, Detached, Launcher, ProcessLauncher, Reopen, WindowsInstaller, relaunch_command,
    windows_install_command,
};
pub use run::{Artefacts, Installer, Updater, UpdaterConfig, VerifiedUpdate};
pub use state::{UpdateFailure, UpdateState, UpdateStatus, UpdaterEvent};
pub use swap::{roll_back, swap_in, unpack_beside};
pub use ureq_http::UreqHttp;
pub use verify::{Refusal, ReleaseKey, sha256_hex, signed_app_message};
