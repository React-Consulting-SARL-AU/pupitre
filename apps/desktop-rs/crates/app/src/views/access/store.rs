use agent_client::{Call, CallError};
use contract::schema::{
    AccessCreateResult, AccessListResult, AccessRevokeParams, AccessRevokeResult,
};
use gpui::{App, AppContext, Context, Entity, Global, Subscription, Task};

use crate::runtime::Runtime;
use crate::stores::load::Load;
use crate::stores::pending::{Gestures, Pending};
use crate::stores::servers::{Servers, Switched};

pub type AccessKey = AccessCreateResult;

/// Electron's `stores/access.ts`: the keys the server lists, and the last gesture's refusal, under its key.
pub struct Access {
    server: Option<String>,
    pub keys: Load<Vec<AccessKey>>,
    pub refused: Option<(String, CallError)>,
    pending: Pending,
    read: Option<Task<()>>,
    _switched: Subscription,
}

struct Held(Entity<Access>);

impl Global for Held {}

impl Gestures for Access {
    fn pending(&mut self) -> &mut Pending {
        &mut self.pending
    }
}

pub fn revoke_key(id: &str) -> String {
    format!("revoke:{id}")
}

/// A key that names no project opens every project, those added later included.
pub fn opens(key: &AccessKey, project: &str) -> bool {
    key.projects
        .as_ref()
        .is_none_or(|projects| projects.iter().any(|held| held == project))
}

impl Access {
    pub fn get(cx: &mut App) -> Entity<Self> {
        if let Some(held) = cx.try_global::<Held>() {
            return held.0.clone();
        }

        let servers = Servers::get(cx);
        let access = cx.new(|cx| {
            let switched = cx.subscribe(&servers, |access: &mut Self, _, _: &Switched, cx| {
                access.server = Servers::get(cx).read(cx).active().map(str::to_owned);
                access.keys = Load::Loading;
                access.refused = None;
                access.reread(cx);
            });
            let mut access = Self {
                server: Servers::get(cx).read(cx).active().map(str::to_owned),
                keys: Load::Loading,
                refused: None,
                pending: Pending::default(),
                read: None,
                _switched: switched,
            };

            access.reread(cx);
            access
        });

        cx.set_global(Held(access.clone()));
        access
    }

    /// A read keeps the rows on screen: only another server starts from the wait again.
    pub fn reread(&mut self, cx: &mut Context<Self>) {
        let Some(server) = self.server.clone() else {
            return;
        };
        let client = Runtime::client(cx);

        self.read = Some(cx.spawn(async move |this, cx| {
            let answer = client
                .call::<AccessListResult>(&server, "access.list", (), Call::new())
                .await;

            let _ = this.update(cx, |this, cx| this.take(&server, answer, cx));
        }));
    }

    pub fn take(
        &mut self,
        server: &str,
        answer: Result<AccessListResult, CallError>,
        cx: &mut Context<Self>,
    ) {
        if self.server.as_deref() != Some(server) {
            return;
        }

        self.keys = Load::from_answer(answer.map(|listed| listed.keys));
        cx.notify();
    }

    pub fn revoke(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(server) = self.server.clone() else {
            return;
        };
        let client = Runtime::client(cx);
        let params = AccessRevokeParams { id: id.clone() };
        let work = async move {
            client
                .call::<AccessRevokeResult>(&server, "access.revoke", params, Call::new())
                .await
        };

        self.refused = None;
        self.gesture(
            revoke_key(&id),
            cx,
            work,
            move |this, answer, cx| match answer {
                Ok(_) => this.reread(cx),
                Err(error) => this.refused = Some((id, error)),
            },
        );
    }

    pub fn is_pending(&self, key: &str) -> bool {
        self.pending.is(key)
    }
}

#[cfg(test)]
mod tests {
    use agent_client::Refusal;
    use gpui::TestAppContext;

    use super::*;
    use crate::i18n::Locale;
    use crate::testing;

    fn key(id: &str, projects: Option<&[&str]>) -> AccessKey {
        AccessKey {
            created_at: "2026-11-20T09:30:00Z".to_owned(),
            id: id.to_owned(),
            name: id.to_owned(),
            projects: projects
                .map(|projects| projects.iter().map(|&name| name.to_owned()).collect()),
        }
    }

    #[test]
    fn a_key_without_projects_opens_every_project() {
        assert!(opens(&key("all", None), "intranet"));
        assert!(opens(&key("one", Some(&["intranet"])), "intranet"));
        assert!(!opens(&key("other", Some(&["notes"])), "intranet"));
    }

    #[gpui::test]
    fn a_refused_list_is_kept_and_a_later_answer_replaces_it(cx: &mut TestAppContext) {
        let access = cx.update(|cx| {
            testing::app(Locale::En, cx);
            Access::get(cx)
        });

        cx.run_until_parked();

        access.update(cx, |access, cx| {
            let server = access.server.clone().unwrap_or_default();

            assert!(access.keys.refusal().is_some());

            access.take(
                &server,
                Ok(AccessListResult {
                    keys: vec![key("ci", None)],
                }),
                cx,
            );

            assert_eq!(access.keys.ready().map(Vec::len), Some(1));

            access.take(&server, Err(CallError::Refused(Refusal::Closed)), cx);
            assert!(access.keys.refusal().is_some());
        });
    }
}
