#[cfg(any(target_os = "macos", target_os = "windows"))]
use crate::background::BACKGROUND_ARGUMENT;
use crate::identity::AppIdentity;

pub trait Notifier {
    fn notify(&self, title: &str, body: &str) -> Result<(), String>;
}

/// The sender is the identity's own name: a trial's notifications never read as the installed app's.
pub struct SystemNotifier {
    app_name: String,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    bundle_id: String,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    sender_set: std::sync::Once,
}

impl SystemNotifier {
    pub fn new(identity: &AppIdentity) -> Self {
        Self {
            app_name: identity.name.clone(),
            bundle_id: identity.bundle_id.clone(),
            sender_set: std::sync::Once::new(),
        }
    }
}

impl Notifier for SystemNotifier {
    fn notify(&self, title: &str, body: &str) -> Result<(), String> {
        // macOS ignores `appname` and shows the bundle the sender is set to, which can be set once per process.
        #[cfg(target_os = "macos")]
        self.sender_set.call_once(|| {
            let _ = notify_rust::set_application(&self.bundle_id);
        });

        notify_rust::Notification::new()
            .appname(&self.app_name)
            .summary(title)
            .body(body)
            .show()
            .map(drop)
            .map_err(|error| error.to_string())
    }
}

/// The count of sessions waiting: a number on the macOS dock icon, nothing elsewhere, as Electron does.
pub trait Badge {
    fn set(&self, count: usize);
}

pub fn badge_label(count: usize) -> Option<String> {
    (count > 0).then(|| count.to_string())
}

pub struct DockBadge;

#[cfg(target_os = "macos")]
impl Badge for DockBadge {
    fn set(&self, count: usize) {
        use objc2::MainThreadMarker;
        use objc2_app_kit::NSApplication;
        use objc2_foundation::NSString;

        let Some(main) = MainThreadMarker::new() else {
            return;
        };
        let label = badge_label(count).map(|label| NSString::from_str(&label));

        NSApplication::sharedApplication(main)
            .dockTile()
            .setBadgeLabel(label.as_deref());
    }
}

#[cfg(not(target_os = "macos"))]
impl Badge for DockBadge {
    fn set(&self, _: usize) {}
}

/// In the background the app leaves the macOS dock and the app switcher; elsewhere the tray is all there is.
pub trait Dock {
    fn set_visible(&self, visible: bool);
}

pub struct SystemDock;

#[cfg(target_os = "macos")]
impl Dock for SystemDock {
    fn set_visible(&self, visible: bool) {
        use objc2::MainThreadMarker;
        use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};

        let Some(main) = MainThreadMarker::new() else {
            return;
        };
        let policy = if visible {
            NSApplicationActivationPolicy::Regular
        } else {
            NSApplicationActivationPolicy::Accessory
        };

        NSApplication::sharedApplication(main).setActivationPolicy(policy);
    }
}

#[cfg(not(target_os = "macos"))]
impl Dock for SystemDock {
    fn set_visible(&self, _: bool) {}
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StartupState {
    pub enabled: bool,
    pub supported: bool,
}

/// Launch at login, with `--background` so a login start holds the MCP socket and kept forwards windowless.
pub trait LoginItem {
    fn supported(&self) -> bool;

    fn set(&self, enabled: bool) -> Result<(), String>;
}

/// The preference is the source of truth: what the system holds is only made to follow it.
pub fn set_startup(item: &dyn LoginItem, enabled: bool) -> Result<StartupState, String> {
    if item.supported() {
        item.set(enabled)?;
    }

    Ok(StartupState {
        enabled,
        supported: item.supported(),
    })
}

/// Named after the bundle id (`~/Library/LaunchAgents/<bundle id>.plist`), so a trial never replaces the app's.
#[cfg_attr(not(any(target_os = "macos", target_os = "windows")), allow(dead_code))]
pub struct SystemLoginItem {
    label: String,
    app_path: String,
}

impl SystemLoginItem {
    pub fn new(identity: &AppIdentity, app_path: impl Into<String>) -> Self {
        Self {
            label: identity.login_item_label().to_owned(),
            app_path: app_path.into(),
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
impl SystemLoginItem {
    fn launcher(&self) -> Result<auto_launch::AutoLaunch, String> {
        let mut builder = auto_launch::AutoLaunchBuilder::new();

        builder
            .set_app_name(&self.label)
            .set_app_path(&self.app_path)
            .set_args(&[BACKGROUND_ARGUMENT]);

        #[cfg(target_os = "macos")]
        builder.set_macos_launch_mode(auto_launch::MacOSLaunchMode::LaunchAgent);

        builder.build().map_err(|error| error.to_string())
    }
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
impl LoginItem for SystemLoginItem {
    fn supported(&self) -> bool {
        true
    }

    fn set(&self, enabled: bool) -> Result<(), String> {
        let launcher = self.launcher()?;
        let changed = if enabled {
            launcher.enable()
        } else {
            launcher.disable()
        };

        changed.map_err(|error| error.to_string())
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
impl LoginItem for SystemLoginItem {
    fn supported(&self) -> bool {
        false
    }

    fn set(&self, _: bool) -> Result<(), String> {
        Err("launch at login is not offered on this system".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    struct Fake {
        supported: bool,
        calls: RefCell<Vec<bool>>,
    }

    impl LoginItem for Fake {
        fn supported(&self) -> bool {
            self.supported
        }

        fn set(&self, enabled: bool) -> Result<(), String> {
            self.calls.borrow_mut().push(enabled);
            Ok(())
        }
    }

    #[test]
    fn an_unsupported_system_keeps_the_preference_and_touches_nothing() {
        let item = Fake {
            supported: false,
            calls: RefCell::new(Vec::new()),
        };

        assert_eq!(
            set_startup(&item, true),
            Ok(StartupState {
                enabled: true,
                supported: false
            })
        );
        assert!(item.calls.borrow().is_empty());
    }

    #[test]
    fn a_supported_system_follows_the_preference() {
        let item = Fake {
            supported: true,
            calls: RefCell::new(Vec::new()),
        };

        set_startup(&item, true).expect("on");
        set_startup(&item, false).expect("off");

        assert_eq!(item.calls.borrow().as_slice(), [true, false]);
    }

    #[test]
    fn the_badge_is_empty_without_waiting_sessions() {
        assert_eq!(badge_label(0), None);
        assert_eq!(badge_label(3).as_deref(), Some("3"));
    }
}
