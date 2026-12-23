use gpui::{AnyElement, App, Window};

use crate::stores::navigation::View;
use crate::views::{
    access, activity, backups, dashboard, files, help, ports, project, project_add, services,
    settings, terminals,
};

/// Every view of the navigation, each drawn by its own folder: a screen agent only ever edits its folder.
pub fn screen(view: View, window: &mut Window, cx: &mut App) -> AnyElement {
    match view {
        View::Dashboard => dashboard::screen(window, cx),
        View::Project => project::screen(window, cx),
        View::ProjectAdd => project_add::screen(window, cx),
        View::Services => services::screen(window, cx),
        View::Activity => activity::screen(window, cx),
        View::Files => files::screen(window, cx),
        View::Backups => backups::screen(window, cx),
        View::Access => access::screen(window, cx),
        View::Ports => ports::screen(window, cx),
        View::Terminals => terminals::screen(window, cx),
        View::Settings => settings::screen(window, cx),
        View::Help => help::screen(window, cx),
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;
    use crate::i18n::Locale;
    use crate::testing::{shell_window, width_matrix};

    /// Every view of the router, in both languages: French words are the longest.
    #[gpui::test]
    fn every_screen_passes_the_width_matrix(cx: &mut TestAppContext) {
        let cx = shell_window(Locale::Fr, cx);
        let problems: Vec<String> = View::ALL
            .into_iter()
            .flat_map(|view| width_matrix(view, cx))
            .collect();

        for problem in &problems {
            eprintln!("width matrix: {problem}");
        }

        assert!(problems.is_empty(), "{} problems", problems.len());
    }
}
