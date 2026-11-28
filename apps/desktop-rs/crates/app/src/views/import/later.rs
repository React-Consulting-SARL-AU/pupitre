use data::first_launch::ImportPlan;
use gpui::{App, AppContext, Entity, Global};

use crate::runtime::folder::{app_data, import_on_demand};
use crate::runtime::{Runtime, home_env};
use crate::views::import::{ImportScreen, Imported};

/// The import asked from the settings, shown in place of the shell while it runs.
pub struct LaterImport(pub Entity<ImportScreen>);

impl Global for LaterImport {}

/// The Electron folder still has something to give; only our own folder ever imports.
pub fn later_import(cx: &App) -> Option<ImportPlan> {
    let own = Runtime::own_folder(cx)?;
    let support = app_data(&home_env(Runtime::home(cx)))?;

    import_on_demand(&own, &support)
}

/// Taken: the app starts again on what it brought. Declined: back to the settings.
pub fn start_later_import(cx: &mut App) {
    let (Some(plan), Some(own)) = (later_import(cx), Runtime::own_folder(cx)) else {
        return;
    };
    let screen = cx.new(|_| ImportScreen::new(plan, own));

    cx.subscribe(&screen, |screen, _: &Imported, cx| {
        if screen.read(cx).imported() {
            cx.restart();
        } else {
            cx.remove_global::<LaterImport>();
            cx.refresh_windows();
        }
    })
    .detach();

    cx.set_global(LaterImport(screen));
    cx.refresh_windows();
}
