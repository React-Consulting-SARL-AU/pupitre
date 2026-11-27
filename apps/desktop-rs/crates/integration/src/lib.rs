mod background;
mod boot;
mod updates;

pub use background::{BackgroundMode, LastWindow, on_last_window_closed, shutdown};
pub use boot::{
    Boot, BootContext, BootEffects, INSTANCE_FILE, PENDING_UPDATE_FILE, Session, SystemBootEffects,
    boot,
};
pub use updates::{AppUpdater, STAGING_FOLDER, app_updater, this_target};
