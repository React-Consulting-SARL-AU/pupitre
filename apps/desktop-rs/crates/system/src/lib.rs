mod attention;
mod background;
mod deep_link;
mod desktop;
mod forward;
mod identity;
mod instance;
mod menu;
mod power;
mod shell;
mod supervisor;
mod tray;

pub use attention::{Attention, AttentionSink};
pub use background::{
    BACKGROUND_ARGUMENT, BackgroundLaunch, BackgroundNeeds, Platform, TrayAction, TrayEntry,
    TrayForward, TrayWords, starts_in_background, tray_action, tray_entries, tray_lines,
};
pub use deep_link::{AccountQuery, DeepLink, Directory, deep_link_argument, parse_deep_link};
pub use desktop::{
    Badge, Dock, DockBadge, LoginItem, Notifier, StartupState, SystemDock, SystemLoginItem,
    SystemNotifier, badge_label, set_startup,
};
pub use forward::{
    ForwardOptions, ForwardRefusal, LocalPort, LocalPorts, borrowed_port, local_port_for,
    next_retry, port_bindable, port_listening, remote_port, ssh_forward_args,
};
pub use identity::{AppIdentity, INSTALLED_BUNDLE_ID};
pub use instance::{Arrival, InstanceLock, Primary, arrival_of};
pub use menu::{AppMenu, MenuCommand, MenuEntry, MenuTitle, SystemRole, menu_template};
#[cfg(target_os = "linux")]
pub use power::LogindPower;
pub use power::{
    ClockWake, Clocks, POLL_EVERY, PowerEvent, PowerEvents, PowerWatch, SLEEP_GAP, SystemClocks,
    WakeDetector,
};
pub use shell::{MenuWords, app_links, gpui_menus, install_hooks, install_menus, key_bindings};
pub use supervisor::{CommandSpawner, Forward, Process, Spawner, Supervisor};
pub use tray::{NativeTray, TRAY_POINTS, Tray, TrayLine, same_items, tray_bitmap};
