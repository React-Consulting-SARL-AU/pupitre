use agent_client::{Call, CallError};
use contract::Project;
use contract::schema::{
    AccessCreateParams, AccessCreateResult, AccessListResult, AccessRevokeParams,
    AccessRevokeResult,
};
use gpui::{App, AppContext, ClipboardItem, Context, Entity, Global, Subscription, Task};

use crate::i18n::Strings;
use crate::runtime::Runtime;
use crate::stores::load::Load;
use crate::stores::pending::{Gestures, Pending};
use crate::stores::servers::{Servers, Switched};
use crate::stores::snapshot::Snapshot;
use crate::views::access::held::{
    ACCESS_HEADER, ACCESS_KEY_NAME_MAX, HeldKeys, hash_of, new_key, with_key,
};
use crate::views::scaffold::said;

pub type AccessKey = AccessCreateResult;

pub const CREATE: &str = "create";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyForm {
    Link,
    Header,
    Key,
}

/// Our own refusals, worded when drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    Invalid,
    Unreadable,
    Elsewhere,
    Address,
    Device,
    Kept(String),
}

#[derive(Clone, Debug)]
pub enum Problem {
    Ours(Refused),
    Call(CallError),
}

impl Problem {
    pub fn worded(&self, strings: &Strings) -> (String, Option<String>) {
        let words = &strings.access;
        let pair = |message: &str, fix: &str| (message.to_owned(), Some(fix.to_owned()));

        match self {
            Self::Call(error) => {
                let (message, fix) = said(strings, error);

                (message.to_string(), fix.map(|fix| fix.to_string()))
            }
            Self::Ours(Refused::Invalid) => pair(words.refused_invalid, words.refused_invalid_fix),
            Self::Ours(Refused::Unreadable) => {
                pair(words.refused_unreadable, words.refused_unreadable_fix)
            }
            Self::Ours(Refused::Elsewhere) => {
                pair(words.refused_elsewhere, words.refused_elsewhere_fix)
            }
            Self::Ours(Refused::Address) => pair(words.refused_address, words.refused_address_fix),
            Self::Ours(Refused::Device) => pair(words.refused_device, words.refused_device_fix),
            Self::Ours(Refused::Kept(reason)) => (reason.clone(), None),
        }
    }
}

/// The last gesture's outcome, shown where it was made; `id` is `None` for a creation refused.
#[derive(Clone, Debug, Default)]
pub enum Gesture {
    #[default]
    Idle,
    Copied {
        id: String,
        form: CopyForm,
    },
    Failed {
        id: Option<String>,
        problem: Problem,
    },
}

/// Which listed keys this computer keeps, and which of them it opens addresses with.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub device: Option<String>,
    pub held: Vec<String>,
}

/// Electron's `stores/access.ts` over `main/access-run.ts`: the keys the server lists, the ones kept here.
pub struct Access {
    server: Option<String>,
    pub keys: Load<Vec<AccessKey>>,
    pub held: Held,
    pub refused: Option<(String, CallError)>,
    pub gesture: Gesture,
    pending: Pending,
    read: Option<Task<()>>,
    _switched: Subscription,
}

struct Kept(Entity<Access>);

impl Global for Kept {}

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

/// The names of a project that answer only to a key: the ones a copied link can point at.
pub fn guarded_hostnames(project: &Project) -> Vec<String> {
    project
        .processes
        .iter()
        .filter(|process| process.protected.or(project.protected).unwrap_or(false))
        .flat_map(|process| {
            process
                .routes
                .iter()
                .filter_map(|route| route.hostname.clone())
        })
        .collect()
}

pub fn hostnames_opened_by(key: &AccessKey, projects: &[Project]) -> Vec<String> {
    projects
        .iter()
        .filter(|project| opens(key, &project.name))
        .flat_map(guarded_hostnames)
        .collect()
}

/// A trimmed name of 1 to 80 characters, and either every project or at least one.
pub fn checked(name: &str, projects: Option<&[String]>) -> Option<String> {
    let name = name.trim();
    let named = !name.is_empty() && name.chars().count() <= ACCESS_KEY_NAME_MAX;

    (named && projects.is_none_or(|projects| !projects.is_empty())).then(|| name.to_owned())
}

/// What this computer's own key is named after: the machine's name, without its Bonjour suffix.
fn device_name() -> String {
    let host = std::process::Command::new("hostname")
        .output()
        .ok()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .unwrap_or_default();
    let host = host.strip_suffix(".local").unwrap_or(&host).to_owned();

    if host.is_empty() {
        "Pupitre".to_owned()
    } else {
        host
    }
}

/// Every address a screen opens goes through here, so a protected one opens signed in.
pub fn open_address(address: &str, cx: &mut App) {
    Access::get(cx).update(cx, |access, cx| access.open_address(address, cx));
}

/// A link of any kind: a public address goes through the gate's key, a local or plain one opens as it is.
pub fn open_link(link: &str, cx: &mut App) {
    if link.starts_with("https://") {
        open_address(link, cx);
    } else {
        cx.open_url(link);
    }
}

impl Access {
    pub fn get(cx: &mut App) -> Entity<Self> {
        if let Some(held) = cx.try_global::<Kept>() {
            return held.0.clone();
        }

        let servers = Servers::get(cx);
        let access = cx.new(|cx| {
            let switched = cx.subscribe(&servers, |access: &mut Self, _, _: &Switched, cx| {
                access.server = Servers::get(cx).read(cx).active().map(str::to_owned);
                access.keys = Load::Loading;
                access.held = Held::default();
                access.refused = None;
                access.gesture = Gesture::Idle;
                access.reread(cx);
            });
            let mut access = Self {
                server: Servers::get(cx).read(cx).active().map(str::to_owned),
                keys: Load::Loading,
                held: Held::default(),
                refused: None,
                gesture: Gesture::Idle,
                pending: Pending::default(),
                read: None,
                _switched: switched,
            };

            access.reread(cx);
            access
        });

        cx.set_global(Kept(access.clone()));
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

        if let Ok(listed) = &answer {
            let ids: Vec<String> = listed.keys.iter().map(|key| key.id.clone()).collect();
            let keys = HeldKeys::get(cx);

            keys.keep_only(server, &ids);
            self.held = Held {
                device: keys.device(server),
                held: keys.held(server),
            };
        }

        self.keys = Load::from_answer(answer.map(|listed| listed.keys));
        cx.notify();
    }

    pub fn settle(&mut self, cx: &mut Context<Self>) {
        self.gesture = Gesture::Idle;
        cx.notify();
    }

    /// `done` receives the key the server accepted, or nothing once the refusal is in `gesture`.
    pub fn create(
        &mut self,
        name: &str,
        projects: Option<Vec<String>>,
        done: impl FnOnce(Option<AccessKey>, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(server) = self.server.clone() else {
            return;
        };
        let Some(name) = checked(name, projects.as_deref()) else {
            self.gesture = Gesture::Failed {
                id: None,
                problem: Problem::Ours(Refused::Invalid),
            };
            cx.notify();
            return;
        };

        self.gesture = Gesture::Idle;

        let work = self.created(server, name, projects, false, cx);

        self.gesture(CREATE, cx, work, move |this, answer, cx| match answer {
            Ok(key) => {
                this.reread(cx);
                done(Some(key), cx);
            }
            Err(problem) => {
                this.gesture = Gesture::Failed { id: None, problem };
                done(None, cx);
            }
        });
    }

    /// Drawn and hashed here; the key is kept only once the server accepted its hash.
    fn created(
        &self,
        server: String,
        name: String,
        projects: Option<Vec<String>>,
        device: bool,
        cx: &mut Context<Self>,
    ) -> Task<Result<AccessKey, Problem>> {
        let client = Runtime::client(cx);
        let keys = HeldKeys::get(cx);
        let (id, key) = new_key();
        let params = AccessCreateParams {
            id: id.clone(),
            name,
            hash: hash_of(&key),
            projects,
        };

        cx.spawn(async move |_, _| {
            let created = client
                .call::<AccessCreateResult>(&server, "access.create", params, Call::new())
                .await
                .map_err(|error| match error {
                    CallError::Shape { .. } => Problem::Ours(Refused::Unreadable),
                    other => Problem::Call(other),
                })?;

            keys.keep(&server, &id, &key, device)
                .map_err(|reason| Problem::Ours(Refused::Kept(reason)))?;

            Ok(created)
        })
    }

    pub fn revoke(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(server) = self.server.clone() else {
            return;
        };
        let client = Runtime::client(cx);
        let keys = HeldKeys::get(cx);
        let params = AccessRevokeParams { id: id.clone() };
        let forgotten = id.clone();
        let work = async move {
            client
                .call::<AccessRevokeResult>(&server, "access.revoke", params, Call::new())
                .await
                .inspect(|_| keys.forget(&server, &forgotten))
        };

        self.refused = None;
        self.gesture = Gesture::Idle;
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

    /// A link only to a protected name of this server: any other address never receives a key.
    pub fn copy(
        &mut self,
        id: &str,
        form: CopyForm,
        hostname: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let Some(server) = self.server.clone() else {
            return;
        };
        let projects = Snapshot::get(cx).read(cx).projects(Some(&server)).to_vec();
        let guarded = |name: &str| {
            projects
                .iter()
                .any(|project| guarded_hostnames(project).iter().any(|held| held == name))
        };
        let text = match (HeldKeys::get(cx).key(&server, id), form, hostname) {
            (None, ..) => Err(Refused::Elsewhere),
            (Some(key), CopyForm::Key, _) => Ok(key),
            (Some(key), CopyForm::Header, _) => Ok(format!("{ACCESS_HEADER}: {key}")),
            (Some(key), CopyForm::Link, Some(name)) if guarded(name) => {
                Ok(with_key(&format!("https://{name}/"), &key))
            }
            (Some(_), CopyForm::Link, _) => Err(Refused::Address),
        };

        self.gesture = match text {
            Ok(text) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                Gesture::Copied {
                    id: id.to_owned(),
                    form,
                }
            }
            Err(refused) => Gesture::Failed {
                id: Some(id.to_owned()),
                problem: Problem::Ours(refused),
            },
        };
        cx.notify();
    }

    /// Electron's `openAddress`: a protected address opens signed in with this computer's key, drawn on first
    /// use; any other opens as it is.
    pub fn open_address(&mut self, address: &str, cx: &mut Context<Self>) {
        let Some(server) = self.server.clone() else {
            return;
        };
        let Some(host) = address
            .strip_prefix("https://")
            .and_then(|rest| rest.split(['/', '?', '#', ':']).next())
            .filter(|host| !host.is_empty())
            .map(str::to_owned)
        else {
            self.refused_open(Refused::Address, cx);
            return;
        };
        let guarded = Snapshot::get(cx)
            .read(cx)
            .projects(Some(&server))
            .iter()
            .any(|project| guarded_hostnames(project).contains(&host));

        if !guarded {
            cx.open_url(address);
            return;
        }

        if let Some(key) = HeldKeys::get(cx).device_key(&server) {
            cx.open_url(&with_key(address, &key));
            return;
        }

        let work = self.created(server.clone(), device_name(), None, true, cx);
        let address = address.to_owned();

        self.gesture(
            format!("open:{host}"),
            cx,
            work,
            move |this, answer, cx| match answer.ok().and(HeldKeys::get(cx).device_key(&server)) {
                Some(key) => cx.open_url(&with_key(&address, &key)),
                None => {
                    cx.open_url(&address);
                    this.refused_open(Refused::Device, cx);
                }
            },
        );
    }

    fn refused_open(&mut self, refused: Refused, cx: &mut Context<Self>) {
        self.gesture = Gesture::Failed {
            id: None,
            problem: Problem::Ours(refused),
        };
        cx.notify();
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

    #[test]
    fn a_name_is_trimmed_and_a_chosen_scope_needs_a_project() {
        assert_eq!(checked("  ci  ", None).as_deref(), Some("ci"));
        assert!(checked("   ", None).is_none());
        assert!(checked("ci", Some(&[])).is_none());
        assert!(checked(&"x".repeat(81), None).is_none());
    }

    #[gpui::test]
    fn a_refused_list_is_kept_and_a_later_answer_replaces_it(cx: &mut TestAppContext) {
        let access = cx.update(|cx| {
            testing::app(Locale::En, cx);
            Access::get(cx)
        });

        testing::settle(&cx.executor());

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

    #[gpui::test]
    fn a_key_created_elsewhere_cannot_be_copied_and_one_kept_here_can(cx: &mut TestAppContext) {
        let access = cx.update(|cx| {
            testing::app(Locale::En, cx);
            cx.set_global(HeldKeys::for_tests());
            Access::get(cx)
        });

        testing::settle(&cx.executor());

        access.update(cx, |access, cx| {
            let server = access.server.clone().unwrap_or_default();

            access.copy("elsewhere000", CopyForm::Key, None, cx);
            assert!(matches!(
                access.gesture,
                Gesture::Failed {
                    problem: Problem::Ours(Refused::Elsewhere),
                    ..
                }
            ));

            HeldKeys::get(cx)
                .keep(&server, "kept00000000", "ppk_kept00000000_secret", false)
                .unwrap_or_else(|error| panic!("{error}"));
            access.copy("kept00000000", CopyForm::Header, None, cx);
            assert!(matches!(
                access.gesture,
                Gesture::Copied {
                    form: CopyForm::Header,
                    ..
                }
            ));

            access.copy("kept00000000", CopyForm::Link, Some("evil.example"), cx);
            assert!(matches!(
                access.gesture,
                Gesture::Failed {
                    problem: Problem::Ours(Refused::Address),
                    ..
                }
            ));
        });

        let copied = cx.read_from_clipboard().and_then(|item| item.text());

        assert_eq!(
            copied.as_deref(),
            Some("Pupitre-Key: ppk_kept00000000_secret")
        );
    }
}
