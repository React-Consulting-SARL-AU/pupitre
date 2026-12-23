use gpui::{AnyElement, App, InteractiveElement, IntoElement, ParentElement, Styled, div};
use ui::{
    Button, ButtonVariant, Callout, CalloutTone, GateScreen, IconName, PhaseState, WaitingNotice,
};

use crate::i18n::{fill, t};
use crate::stores::restarts::{self, Restart};
use crate::views::install::duration::spoken;

pub const RESTARTING: &str = "shell-restarting";

/// What every page of a server gives way to while it restarts on our request.
pub fn restarting(server: &str, name: &str, restart: &Restart, cx: &App) -> AnyElement {
    let words = &t(cx).shell;
    let named = [("name", name)];
    let (stops, starts) = if restart.down {
        (PhaseState::Done, PhaseState::Running)
    } else {
        (PhaseState::Running, PhaseState::Ahead)
    };

    let waiting = WaitingNotice::new(format!("restarting-{server}"), words.restarting_waiting)
        .phase(words.restarting_stops, stops)
        .phase(words.restarting_starts, starts)
        .since(restart.since)
        .elapsed(spoken(cx));

    let screen = GateScreen::new(
        "restarting",
        words.restarting_eyebrow,
        fill(words.restarting_title, &named),
    )
    .lead(words.restarting_lead)
    .child(waiting);

    let screen = if restart.overdue {
        let (checked, stopped) = (server.to_owned(), server.to_owned());
        let (said, fix) = if restart.down {
            (words.restarting_late, words.restarting_late_fix)
        } else {
            (words.restarting_ignored, words.restarting_ignored_fix)
        };

        screen
            .child(Callout::new(CalloutTone::Warn, fill(said, &named)).fix(Some(fix)))
            .action(
                Button::new("restarting-check", words.restarting_check)
                    .icon(IconName::RotateCw)
                    .on_click(move |_, _, cx| restarts::check_now(&checked, cx)),
            )
            .action(
                Button::new("restarting-stop", words.restarting_stop_waiting)
                    .variant(ButtonVariant::Discreet)
                    .on_click(move |_, _, cx| restarts::stop_waiting(&stopped, cx)),
            )
    } else {
        screen
    };

    div()
        .debug_selector(|| RESTARTING.into())
        .size_full()
        .child(screen)
        .into_any_element()
}
