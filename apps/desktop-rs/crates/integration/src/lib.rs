mod background;
mod boot;
mod power;
mod updates;

pub use background::{BackgroundMode, LastWindow, on_last_window_closed, shutdown};
pub use boot::{
    Boot, BootContext, BootEffects, INSTANCE_FILE, PENDING_UPDATE_FILE, Session, SystemBootEffects,
    boot,
};
pub use power::{on_power_event, reopen_kept, subscribe_power, subscribe_with};
pub use updates::{AppUpdater, STAGING_FOLDER, app_updater, this_target};
