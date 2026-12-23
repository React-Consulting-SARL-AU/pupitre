use gpui::{App, AppContext, Context, Entity, Global, Subscription};

use crate::runtime::Runtime;
use crate::stores::navigation::{Navigation, View, Went};
use crate::stores::servers::{Servers, Switched};
use crate::views::project_add::store::{ProjectAdd, Run};

/// The creations of this window: the one on screen, and those the reader left while they run or wait for him.
pub struct Attempts {
    current: Entity<ProjectAdd>,
    aside: Vec<Aside>,
}

struct Aside {
    form: Entity<ProjectAdd>,
    _watched: Subscription,
}

struct Held(Entity<Attempts>);

impl Global for Held {}

fn fresh(server: String, cx: &mut App) -> Entity<ProjectAdd> {
    let client = Runtime::client(cx);

    cx.new(|cx| ProjectAdd::new(client, server, cx))
}

impl Attempts {
    pub fn get(cx: &mut App) -> Option<Entity<Self>> {
        let server = Servers::get(cx).read(cx).active()?.to_owned();

        if let Some(held) = cx.try_global::<Held>() {
            return Some(held.0.clone());
        }

        let current = fresh(server, cx);
        let attempts = cx.new(|cx| {
            cx.subscribe(
                &Servers::get(cx),
                |attempts: &mut Self, _, _: &Switched, cx| attempts.follow_server(cx),
            )
            .detach();
            cx.subscribe(&Navigation::get(cx), |attempts: &mut Self, _, went, cx| {
                attempts.follow_reader(*went, cx)
            })
            .detach();

            Self {
                current,
                aside: Vec::new(),
            }
        });

        cx.set_global(Held(attempts.clone()));

        Some(attempts)
    }

    pub fn current(&self) -> Entity<ProjectAdd> {
        self.current.clone()
    }

    /// The other creations of the server on screen.
    pub fn others(&self, server: &str, cx: &App) -> Vec<Entity<ProjectAdd>> {
        self.aside
            .iter()
            .filter(|aside| aside.form.read(cx).server == server)
            .map(|aside| aside.form.clone())
            .collect()
    }

    fn follow_server(&mut self, cx: &mut Context<Self>) {
        let Some(server) = Servers::get(cx).read(cx).active().map(str::to_owned) else {
            return;
        };

        if self.current.read(cx).server != server {
            self.show(fresh(server, cx), cx);
        }
    }

    fn follow_reader(&mut self, went: Went, cx: &mut Context<Self>) {
        if went.view != View::ProjectAdd {
            self.current.update(cx, |form, _| form.quiet());
            self.aside
                .retain(|aside| !matches!(aside.form.read(cx).run, Run::Done { .. }));

            return;
        }

        match self.current.read(cx).run {
            Run::Done { .. } => self.another(cx),
            Run::Running if went.anew => self.another(cx),
            Run::Running => {}
            Run::Idle | Run::Failed { .. } => {
                self.current.update(cx, |form, cx| form.come_back(cx));
            }
        }
    }

    /// A form of its own for the next project; the one on screen goes on aside.
    pub fn another(&mut self, cx: &mut Context<Self>) {
        let server = self.current.read(cx).server.clone();

        self.show(fresh(server, cx), cx);
    }

    pub fn resume(&mut self, form: &Entity<ProjectAdd>, cx: &mut Context<Self>) {
        self.aside.retain(|aside| aside.form != *form);
        self.show(form.clone(), cx);
    }

    pub fn dismiss(&mut self, form: &Entity<ProjectAdd>, cx: &mut Context<Self>) {
        self.aside.retain(|aside| aside.form != *form);
        self.tell(cx);
    }

    fn show(&mut self, next: Entity<ProjectAdd>, cx: &mut Context<Self>) {
        let left = std::mem::replace(&mut self.current, next);
        let kept = {
            let form = left.read(cx);

            match form.run {
                Run::Running | Run::Failed { .. } => true,
                Run::Idle => form.touched(),
                Run::Done { .. } => false,
            }
        };

        if kept {
            self.aside.push(Aside {
                _watched: cx.observe(&left, |attempts, form, cx| {
                    form.update(cx, |form, _| form.quiet());
                    attempts.tell(cx);
                }),
                form: left,
            });
        }

        self.tell(cx);
    }

    fn tell(&self, cx: &mut Context<Self>) {
        self.current.update(cx, |_, cx| cx.notify());
        cx.notify();
    }
}
