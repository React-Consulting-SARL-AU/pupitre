use gpui::{
    AnyElement, AppContext, Context, Entity, IntoElement, ParentElement, Render, Styled,
    Subscription, Window, div,
};
use ui::scale::u;
use ui::{ActiveTheme, Button, ButtonVariant, IconName, TypeExt, WaitingNotice};

use super::agent_step::agent_step;
use super::banner::banner;
use super::choice_steps::ChoiceSteps;
use super::data_step::DataStep;
use super::harden_step::{done_step, harden_step};
use super::inspection_step::inspection_step;
use super::machine::{Step, planned_steps};
use super::rail::{Rail, step_words};
use super::restore_step::RestoreStep;
use super::server_step::ServerStep;
use super::store::{Inspection, Onboarding};
use crate::i18n::t;
use crate::stores::account::AccountArea;
use crate::stores::channels::Channels;
use crate::views::band::window_band;
use crate::views::install::duration::spoken;
use crate::views::scaffold::Screen;
use crate::views::servers::ServersArea;

/// The whole window while an onboarding runs: the rail of steps, then the step on screen.
pub struct OnboardingFlow {
    onboarding: Entity<Onboarding>,
    area: Entity<ServersArea>,
    server_step: Option<Entity<ServerStep>>,
    choice_steps: Option<Entity<ChoiceSteps>>,
    restore_step: Option<Entity<RestoreStep>>,
    data_step: Option<Entity<DataStep>>,
    _watched: Vec<Subscription>,
}

impl OnboardingFlow {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let onboarding = Onboarding::get(cx);
        let area = ServersArea::get(cx);
        let account = AccountArea::get(cx);
        let channels = Channels::get(cx);
        let watched = vec![
            cx.observe(&onboarding, |_, _, cx| cx.notify()),
            cx.observe(&area, |_, _, cx| cx.notify()),
            cx.observe(&account, |_, _, cx| cx.notify()),
            cx.observe(&channels, |_, _, cx| cx.notify()),
        ];

        Self {
            onboarding,
            area,
            server_step: None,
            choice_steps: None,
            restore_step: None,
            data_step: None,
            _watched: watched,
        }
    }

    fn server_step(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<ServerStep> {
        if let Some(step) = &self.server_step {
            return step.clone();
        }

        let onboarding = self.onboarding.clone();
        let step = cx.new(|cx| ServerStep::new(onboarding, window, cx));

        self.server_step = Some(step.clone());
        step
    }

    fn band(&self, step: Step, cx: &Context<Self>) -> impl IntoElement {
        let strings = t(cx);
        let words = &strings.onboarding;
        let colors = cx.theme().colors;
        let back = self.onboarding.clone();
        let quit = self.onboarding.clone();

        window_band()
            .gap_3()
            .px_4()
            .border_b_1()
            .border_color(colors.line)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .children(self.onboarding.read(cx).can_go_back().then(|| {
                        Button::new("onboarding-back", words.flow_back)
                            .icon(IconName::ArrowLeft)
                            .variant(ButtonVariant::Discreet)
                            .on_click(move |_, _, cx| {
                                back.update(cx, |onboarding, cx| onboarding.back(cx));
                            })
                    }))
                    .child(
                        Button::new("onboarding-quit", words.flow_quit)
                            .icon(IconName::X)
                            .variant(ButtonVariant::Discreet)
                            .on_click(move |_, _, cx| {
                                quit.update(cx, |onboarding, cx| onboarding.close(cx));
                            }),
                    ),
            )
            .child(
                div()
                    .text_label()
                    .text_color(colors.ink_3)
                    .child(step_words(strings, step)),
            )
    }

    fn body(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let strings = t(cx);
        let machine = self.onboarding.read(cx).machine.clone();
        let server = machine
            .server_id
            .as_deref()
            .and_then(|id| self.area.read(cx).server(id).cloned());

        if self.onboarding.read(cx).recovering {
            return Screen::new(
                "onboarding-recovering",
                strings.onboarding.resume_reading_title,
            )
            .column()
            .plain()
            .child(
                WaitingNotice::new(
                    "onboarding-recovering-waiting",
                    strings.onboarding.resume_reading_title,
                )
                .detail(strings.onboarding.resume_reading_detail)
                .elapsed(spoken(cx)),
            )
            .into_any_element();
        }

        let Some(server) = server.filter(|_| step != Step::Server) else {
            return self.server_step(window, cx).into_any_element();
        };

        self.server_step = None;

        let name: gpui::SharedString = server.name.clone().into();

        if matches!(step, Step::Catalog | Step::Config | Step::Install) {
            return self
                .choice_steps(&server.id, name, window, cx)
                .update(cx, |steps, cx| steps.shown(step, cx));
        }

        // Another onboarding starts from a catalogue read for it, not from this one's screens.
        self.choice_steps = None;

        if step != Step::Restore {
            self.restore_step = None;
        }

        if step != Step::Data {
            self.data_step = None;
        }

        match step {
            Step::Inspection => inspection_step(&self.onboarding, &server.id, name, cx),
            Step::Agent => agent_step(&self.onboarding, name, cx),
            Step::Restore => {
                let onboarding = self.onboarding.clone();
                let restore = self
                    .restore_step
                    .clone()
                    .filter(|held| held.read(cx).server == server.id)
                    .unwrap_or_else(|| {
                        cx.new(|cx| RestoreStep::new(onboarding, &server.id, name, window, cx))
                    });

                self.restore_step = Some(restore.clone());
                restore.into_any_element()
            }
            Step::Harden => harden_step(&self.onboarding, &server.id, name, window, cx),
            Step::Data => {
                let onboarding = self.onboarding.clone();
                let data = self
                    .data_step
                    .clone()
                    .filter(|held| held.read(cx).server == server.id)
                    .unwrap_or_else(|| {
                        cx.new(|cx| DataStep::new(onboarding, &server.id, name, window, cx))
                    });

                self.data_step = Some(data.clone());
                data.into_any_element()
            }
            Step::Done => done_step(&self.onboarding, &server.id, name, server.user.clone(), cx),
            Step::Server | Step::Catalog | Step::Config | Step::Install => {
                Screen::new("onboarding-step", step_words(strings, step))
                    .column()
                    .plain()
                    .eyebrow(name)
                    .into_any_element()
            }
        }
    }

    /// Kept across the three steps of one server, so the choice made under the catalogue survives them.
    fn choice_steps(
        &mut self,
        server_id: &str,
        name: gpui::SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<ChoiceSteps> {
        if let Some(steps) = self
            .choice_steps
            .as_ref()
            .filter(|steps| steps.read(cx).server == server_id)
        {
            return steps.clone();
        }

        let onboarding = self.onboarding.clone();
        let steps = cx.new(|cx| ChoiceSteps::new(onboarding, server_id, name, window, cx));

        self.choice_steps = Some(steps.clone());
        steps
    }
}

impl Render for OnboardingFlow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors;
        let onboarding = self.onboarding.read(cx);
        let Some(step) = onboarding.machine.step else {
            return div().into_any_element();
        };

        let machine = onboarding.machine.clone();
        let verdict = match (&onboarding.inspection, machine.server_id.as_deref()) {
            (Inspection::Done { server_id, probe }, Some(id)) if server_id == id => {
                Some(probe.verdict.clone())
            }
            _ => None,
        };
        let steps = planned_steps(&machine, verdict.as_ref());
        let named = machine.server_id.as_deref().and_then(|id| {
            self.area
                .read(cx)
                .server(id)
                .map(|server| (id.to_owned(), server.name.clone()))
        });
        let server_name = named.as_ref().map(|(_, name)| name.clone().into());
        let stage = (step == Step::Server)
            .then(|| self.server_step.as_ref().map(|step| step.read(cx).stage()))
            .flatten();
        let banner = banner(
            named
                .as_ref()
                .map(|(id, name)| (id.as_str(), name.as_str())),
            cx,
        );
        let body = self.body(step, window, cx);

        div()
            .flex()
            .size_full()
            .bg(colors.base)
            .font_ui()
            .child(Rail::new(step, steps, stage, server_name))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .child(self.band(step, cx))
                    .children(banner)
                    .child(div().flex_1().min_h_0().max_w(u(1100.)).child(body)),
            )
            .into_any_element()
    }
}
