mod attention;
mod background;
mod deep_link;
mod desktop;
mod forward;
mod instance;
mod menu;
mod shell;
mod supervisor;
mod tray;

pub use attention::{Attention, AttentionSink};
pub use background::{
    BACKGROUND_ARGUMENT, BackgroundLaunch, BackgroundNeeds, Platform, TrayEntry, TrayForward,
    starts_in_background, tray_entries,
};
pub use deep_link::{AccountQuery, DeepLink, Directory, deep_link_argument, parse_deep_link};
pub use desktop::{
    Badge, Dock, DockBadge, LoginItem, Notifier, StartupState, SystemDock, SystemLoginItem,
    SystemNotifier, badge_label, set_startup,
};
pub use forward::{
    ForwardOptions, ForwardRefusal, LocalPort, LocalPorts, local_port_for, next_retry, remote_port,
    ssh_forward_args,
};
pub use instance::{Arrival, InstanceLock, Primary, arrival_of};
pub use menu::{AppMenu, MenuCommand, MenuEntry, MenuTitle, SystemRole, menu_template};
pub use shell::{MenuWords, app_links, gpui_menus, install_hooks, install_menus, key_bindings};
pub use supervisor::{CommandSpawner, Forward, Process, Spawner, Supervisor};
pub use tray::{NativeTray, TRAY_POINTS, Tray, TrayLine, tray_bitmap};
