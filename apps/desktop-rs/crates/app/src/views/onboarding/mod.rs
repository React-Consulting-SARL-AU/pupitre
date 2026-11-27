mod agent_step;
mod banner;
mod choice_steps;
mod data_step;
pub mod delivery;
mod demo;
mod entry;
mod flow;
mod harden;
mod harden_step;
mod inspection_step;
mod machine;
mod organization_note;
mod rail;
pub mod restore;
mod restore_step;
mod restoring;
mod server_step;
mod store;

use gpui::{AnyElement, App, IntoElement, Window};

pub use entry::entry;
pub use flow::OnboardingFlow;
#[cfg(test)]
pub use machine::Event;
pub use store::Onboarding;
#[cfg(test)]
pub use store::{Hardening, Inspection};

/// The window's content while an onboarding runs; the shell shows it in place of itself.
pub fn flow(window: &mut Window, cx: &mut App) -> AnyElement {
    window
        .use_keyed_state("onboarding-flow", cx, |_, cx| OnboardingFlow::new(cx))
        .into_any_element()
}

#[cfg(test)]
mod restoring_tests;
#[cfg(all(test, target_os = "macos"))]
mod screenshots;
#[cfg(test)]
mod tests;
