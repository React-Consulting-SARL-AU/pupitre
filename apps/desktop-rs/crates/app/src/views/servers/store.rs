use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use agent_client::reach::{REACH_TIMEOUT, reach_ssh};
use data::host_keys::{SystemSsh as HostKeySsh, forget_host_key, forget_orphan_pin};
use data::keys::read_public_key;
use data::servers::{Server, ServersConfig, ServersStore};
use data::ssh_config::{SshPaths, read_system_hosts};
use futures::StreamExt;
use futures::channel::mpsc;
use gpui::{App, AppContext, Context, Entity, EventEmitter, Global, Task};
use platform::ServerGrant;

use super::access::{
    Access, DemoSsh, KeyInstall, KeyInstallRun, KeyPhase, Knock, Reach, Runner, SystemSsh,
    demo_reach, install_key, knock, own_identities, probe_access,
};
use super::book::{Book, FileBook, RunBook};
use super::phrase::Phrase;
use super::setup::{
    Changes, Creation, Draft, add_server, change_server, remove_server, rename_server,
    shares_address,
};
use crate::runtime::sudo::SudoPasswords;
use crate::runtime::{Runtime, Source};
use crate::stores::servers::Servers;

pub enum Addition {
    Idle,
    Adding,
    Added {
        server: Box<Server>,
        public_key: Option<String>,
        copy_id: Option<String>,
    },
    Failed(Phrase),
}

/// Never holds the password: it reaches `ssh` once and is kept nowhere.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyInstallState {
    Idle,
    Working(KeyPhase),
    Done(KeyInstall),
    Failed(Phrase),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditState {
    Idle,
    Working(String),
    Refused {
        server_id: String,
        phrase: Phrase,
    },
    Done {
        server_id: String,
        host_key_dropped: bool,
    },
}

/// The list changed on disk: whoever drives the servers reads it again.
pub struct ListChanged;

/// Electron's `useServers` with the main process behind it: the list, the add, the key and the edits.
pub struct ServersArea {
    book: Box<dyn Book>,
    pub config: ServersConfig,
    pub addition: Addition,
    pub key_install: KeyInstallState,
    pub edit: EditState,
    pub revealed: HashMap<String, String>,
    pub system_hosts: Vec<String>,
    home: PathBuf,
    ssh: Arc<dyn Runner>,
    /// Bumped to orphan a pending key install: a removed server's `ssh` runs on until it times out.
    knock: u64,
    install: Option<Task<()>>,
}

impl EventEmitter<ListChanged> for ServersArea {}

struct Held(Entity<ServersArea>);

impl Global for Held {}

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis())
        .unwrap_or_default()
}

/// Never the Electron folder: a run that only reads it keeps its keys in a scratch folder of its own.
fn scratch() -> PathBuf {
    std::env::temp_dir().join(format!("pupitre-run-{}", std::process::id()))
}

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default()
}

/// The shell's list, for a run that writes nothing: its keys and pins were never in our hands.
fn run_config(cx: &App) -> ServersConfig {
    let servers = Servers::get(cx).read(cx);

    ServersConfig {
        active: servers.active().map(str::to_owned),
        dismissed: Vec::new(),
        servers: servers
            .list()
            .iter()
            .map(|server| Server {
                id: server.id.clone(),
                name: server.name.clone(),
                host: server.host.clone(),
                port: u32::from(server.port),
                user: server.user.clone(),
                origin: match server.origin {
                    crate::fleet::Origin::App => data::ssh_config::Origin::App,
                    crate::fleet::Origin::System => data::ssh_config::Origin::System,
                },
                slug: None,
                key_path: None,
                host_fingerprint: None,
                grant: None,
            })
            .collect(),
    }
}

impl ServersArea {
    pub fn new(book: Box<dyn Book>, ssh: Arc<dyn Runner>, home: PathBuf) -> Self {
        let system_hosts = std::fs::read_to_string(home.join(".ssh").join("config"))
            .map(|text| read_system_hosts(&text))
            .unwrap_or_default();

        Self {
            config: book.config(),
            book,
            addition: Addition::Idle,
            key_install: KeyInstallState::Idle,
            edit: EditState::Idle,
            revealed: HashMap::new(),
            system_hosts,
            home,
            ssh,
            knock: 0,
            install: None,
        }
    }

    /// Made on first use: our own folder is written, a demo or an Electron folder only for the run.
    pub fn get(cx: &mut App) -> Entity<Self> {
        if let Some(held) = cx.try_global::<Held>() {
            return held.0.clone();
        }

        let home = match Runtime::get(cx).source {
            Source::Demo => scratch(),
            Source::Own(_) | Source::Electron(_) => home(),
        };
        let book: Box<dyn Book> = match &Runtime::get(cx).source {
            Source::Own(folder) => match FileBook::open(folder.clone(), home.clone()) {
                Ok(book) => Box::new(book),
                Err(error) => {
                    log::error!("{}: {error}", folder.display());
                    Box::new(RunBook::new(run_config(cx), scratch()))
                }
            },
            Source::Demo | Source::Electron(_) => Box::new(RunBook::new(run_config(cx), scratch())),
        };
        let ssh: Arc<dyn Runner> = match Runtime::get(cx).source {
            Source::Demo => Arc::new(DemoSsh::default()),
            Source::Own(_) | Source::Electron(_) => Arc::new(SystemSsh {
                program: Runtime::get(cx).ssh.clone(),
                timeout: super::access::RUN_TIMEOUT,
            }),
        };
        let area = cx.new(|_| Self::new(book, ssh, home));

        cx.set_global(Held(area.clone()));
        area
    }

    pub fn servers(&self) -> &[Server] {
        &self.config.servers
    }

    pub fn active(&self) -> Option<&str> {
        self.config.active.as_deref()
    }

    pub fn server(&self, id: &str) -> Option<&Server> {
        self.config.servers.iter().find(|server| server.id == id)
    }

    fn reserved(&self) -> Vec<String> {
        self.system_hosts.clone()
    }

    fn written(&mut self, servers: Vec<Server>, cx: &mut Context<Self>) -> Result<(), Phrase> {
        let config = self.book.write(servers).map_err(|error| {
            log::error!("servers.json was not written: {error}");
            Phrase::ServerAdded
        })?;

        self.settle(config, cx);

        Ok(())
    }

    /// Drops the key install of a removed server, else the screen asks for a password nobody can use.
    fn settle(&mut self, config: ServersConfig, cx: &mut Context<Self>) {
        if let Addition::Added { server, .. } = &self.addition
            && !config.servers.iter().any(|one| one.id == server.id)
        {
            self.knock += 1;
            self.install = None;
            self.addition = Addition::Idle;
            self.key_install = KeyInstallState::Idle;
        }

        self.revealed
            .retain(|id, _| config.servers.iter().any(|server| &server.id == id));
        self.config = config;
        cx.emit(ListChanged);
        cx.notify();
    }

    /// The password, when one is given, installs the new key in the same gesture; a refused one creates nothing.
    pub fn add(&mut self, draft: Draft, password: Option<String>, cx: &mut Context<Self>) {
        if matches!(self.addition, Addition::Adding) {
            return;
        }

        self.addition = Addition::Adding;
        cx.notify();

        let servers = self.config.servers.clone();
        let keys_dir = self.book.paths().keys_dir.clone();
        let reserved = self.reserved();
        let made = cx.background_spawn(async move {
            add_server(&draft, &servers, &keys_dir, &reserved, now_ms())
        });

        cx.spawn(async move |this, cx| {
            let made = made.await;

            let _ = this.update(cx, |area, cx| area.added(made, password, cx));
        })
        .detach();
    }

    fn added(
        &mut self,
        made: Result<Creation, Phrase>,
        password: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let created = match made {
            Ok(created) => created,
            Err(phrase) => {
                self.addition = Addition::Failed(phrase);
                cx.notify();
                return;
            }
        };

        if let Err(phrase) = self.written(created.servers.clone(), cx) {
            self.addition = Addition::Failed(phrase);
            cx.notify();
            return;
        }

        let server = created.server.clone();

        self.addition = Addition::Added {
            server: Box::new(created.server),
            public_key: created.public_key.clone(),
            copy_id: created.copy_id,
        };
        self.key_install = KeyInstallState::Idle;

        if let (Some(password), Some(_)) = (password, created.public_key) {
            self.run_install(server, Some(password), true, cx);
        }

        cx.notify();
    }

    pub fn install_key(&mut self, id: &str, password: Option<String>, cx: &mut Context<Self>) {
        let Some(server) = self.server(id).cloned() else {
            return;
        };

        self.run_install(server, password, false, cx);
    }

    fn run_install(
        &mut self,
        server: Server,
        password: Option<String>,
        fresh_key: bool,
        cx: &mut Context<Self>,
    ) {
        self.knock += 1;

        let mine = self.knock;
        let from_add = fresh_key && password.is_some();
        let paths = self.book.paths().clone();
        let ssh = self.ssh.clone();
        let identities = own_identities(&self.home);
        let Some(public_key) = read_public_key(&paths.keys_dir, &server.id) else {
            self.key_install = KeyInstallState::Failed(Phrase::KeyUnreadable);
            cx.notify();
            return;
        };

        self.key_install = KeyInstallState::Working(KeyPhase::Reaching);
        cx.notify();

        let (phases, mut heard) = mpsc::unbounded();
        let held = server.clone();
        let work = cx.background_spawn(async move {
            install_key(
                &KeyInstallRun {
                    server: &held,
                    paths: &paths,
                    public_key: &public_key,
                    password: password.as_deref(),
                    fresh_key,
                    identities: &identities,
                },
                ssh.as_ref(),
                &|phase| {
                    let _ = phases.unbounded_send(phase);
                },
            )
        });

        self.install = Some(cx.spawn(async move |this, cx| {
            while let Some(phase) = heard.next().await {
                let _ = this.update(cx, |area, cx| {
                    if area.knock == mine && matches!(area.key_install, KeyInstallState::Working(_))
                    {
                        area.key_install = KeyInstallState::Working(phase);
                        cx.notify();
                    }
                });
            }

            let answer = work.await;

            let _ = this.update(cx, |area, cx| {
                if area.knock == mine {
                    area.installed(server, answer, from_add, cx);
                }
            });
        }));
    }

    /// A refused password from the add form undoes the addition, so the reader retypes it with nothing to clean up.
    fn installed(
        &mut self,
        server: Server,
        answer: Result<KeyInstall, Phrase>,
        from_add: bool,
        cx: &mut Context<Self>,
    ) {
        if from_add && matches!(answer, Ok(KeyInstall::Password { .. })) {
            self.remove(&server.id, cx);
            self.addition = Addition::Failed(Phrase::SetupPassword {
                user: server.user,
                host: server.host,
            });
            self.key_install = KeyInstallState::Idle;
            cx.notify();
            return;
        }

        self.key_install = match answer {
            Ok(done) => KeyInstallState::Done(done),
            Err(phrase) => KeyInstallState::Failed(phrase),
        };
        cx.notify();
    }

    pub fn forget_addition(&mut self, cx: &mut Context<Self>) {
        self.knock += 1;
        self.install = None;
        self.addition = Addition::Idle;
        self.key_install = KeyInstallState::Idle;
        cx.notify();
    }

    pub fn rename(&mut self, id: &str, name: &str, cx: &mut Context<Self>) {
        let servers = rename_server(&self.config.servers, id, name);

        if let Err(phrase) = self.written(servers, cx) {
            log::warn!("{id} was not renamed: {phrase:?}");
        }
    }

    /// A pin nobody reaches any more must go, or a machine rebuilt there is refused with no one to trust it.
    fn untrust_if_alone(&self, gone: &Server, left: &[Server], cx: &mut Context<Self>) {
        if gone.origin != data::ssh_config::Origin::App
            || shares_address(left, &gone.host, gone.port, None)
        {
            return;
        }

        let paths = self.book.paths().clone();
        let (host, port) = (gone.host.clone(), gone.port);

        cx.background_spawn(async move { forget_host_key(&HostKeySsh, &host, port, &paths) })
            .detach();
    }

    pub fn update(&mut self, id: &str, changes: &Changes, cx: &mut Context<Self>) {
        self.edit = EditState::Working(id.to_owned());

        let before = self.server(id).cloned();
        let changed = change_server(&self.config.servers, id, changes, &self.reserved());

        // The app's own sessions ride the identifier: one opened at the old address must not stand.
        if changed.is_ok() && changes.moves_connection() {
            Runtime::client(cx).close(id);
        }

        self.edit = match changed.map(|changed| {
            let dropped = changed.host_key_dropped;

            if let Some(before) = before.as_ref().filter(|_| dropped) {
                self.untrust_if_alone(before, &changed.servers, cx);
            }

            self.written(changed.servers, cx).map(|()| dropped)
        }) {
            Ok(Ok(host_key_dropped)) => EditState::Done {
                server_id: id.to_owned(),
                host_key_dropped,
            },
            Ok(Err(phrase)) | Err(phrase) => EditState::Refused {
                server_id: id.to_owned(),
                phrase,
            },
        };
        cx.notify();
    }

    pub fn forget_edit(&mut self, cx: &mut Context<Self>) {
        self.edit = EditState::Idle;
        cx.notify();
    }

    /// Nothing held for a removed server stays: its sudo password goes, and its channels with it.
    /// The merge cannot tell a removal from a first encounter, so a granted server's platform id is dismissed.
    pub fn remove(&mut self, id: &str, cx: &mut Context<Self>) {
        let going = self.server(id).cloned();
        let servers = remove_server(&self.config.servers, id, &self.book.paths().keys_dir);

        SudoPasswords::get(cx).forget(id, cx);

        let Some(going) = going else {
            return;
        };

        self.untrust_if_alone(&going, &servers, cx);

        let mut dismissed = self.config.dismissed.clone();

        if let Some(grant) = ServerGrant::read(&going)
            && !dismissed.contains(&grant.id)
        {
            dismissed.push(grant.id);
        }

        match self.book.write_all(servers, Some(dismissed)) {
            Ok(written) => self.settle(written, cx),
            Err(error) => log::warn!("{id} was not removed: {error}"),
        }
    }

    /// The platform's list merged into this one: written as the merge left it, hidden grants included.
    pub fn adopt(&mut self, config: ServersConfig, cx: &mut Context<Self>) {
        match self.book.write_all(config.servers, Some(config.dismissed)) {
            Ok(written) => self.settle(written, cx),
            Err(error) => log::error!("servers.json was not written: {error}"),
        }
    }

    /// A granted server the reader opened stops offering to be opened.
    pub fn note_opened(&mut self, id: &str, cx: &mut Context<Self>) {
        let servers = self
            .config
            .servers
            .iter()
            .cloned()
            .map(|mut server| {
                if server.id == id
                    && let Some(grant) = server.grant.as_mut()
                {
                    grant.insert("opened".to_owned(), true.into());
                }

                server
            })
            .collect();

        if let Err(phrase) = self.written(servers, cx) {
            log::warn!("{id} was not noted opened: {phrase:?}");
        }
    }

    /// A local removal leaves the platform's grant standing: without this, an accidental one would be final.
    pub fn restore_dismissed(&mut self, cx: &mut Context<Self>) {
        match self
            .book
            .write_all(self.config.servers.clone(), Some(Vec::new()))
        {
            Ok(written) => self.settle(written, cx),
            Err(error) => log::error!("servers.json was not written: {error}"),
        }
    }

    pub fn ssh_args(&self, id: &str) -> Option<Vec<String>> {
        self.server(id)
            .map(|server| data::ssh_config::ssh_args(&server.ssh(), self.book.paths()))
    }

    /// The agent's account name becomes a `User` line: checked so it cannot read as two words there.
    pub fn with_account(&mut self, id: &str, user: &str, cx: &mut Context<Self>) -> Option<String> {
        let fits = user.len() <= 32
            && user
                .chars()
                .next()
                .is_some_and(|first| first.is_ascii_lowercase() || first == '_')
            && user
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
        let owned = self
            .server(id)
            .is_some_and(|server| server.origin == data::ssh_config::Origin::App);

        if !(fits && owned) {
            return None;
        }

        let servers = self
            .config
            .servers
            .iter()
            .map(|server| {
                if server.id == id {
                    Server {
                        user: user.to_owned(),
                        ..server.clone()
                    }
                } else {
                    server.clone()
                }
            })
            .collect();

        self.written(servers, cx).ok().map(|()| user.to_owned())
    }

    pub fn activate(&mut self, id: &str, cx: &mut Context<Self>) {
        Servers::get(cx).update(cx, |servers, cx| servers.activate(id, cx));
        self.config.active = Some(id.to_owned());
        cx.notify();
    }

    pub fn toggle_public_key(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.revealed.remove(id).is_none()
            && let Some(key) = read_public_key(&self.book.paths().keys_dir, id)
        {
            self.revealed.insert(id.to_owned(), key);
        }

        cx.notify();
    }

    /// Where host keys are pinned, for work done off the interface thread; `None` for a run that writes nothing.
    pub fn host_file(&self) -> Option<(PathBuf, SshPaths)> {
        self.book
            .servers_file()
            .map(|file| (file, self.book.paths().clone()))
    }

    /// The file changed under another hand: a pin written or dropped.
    pub fn reread(&mut self, cx: &mut Context<Self>) {
        let config = self.book.reload();

        self.settle(config, cx);
    }

    /// The address from its banner, then the account with what this computer holds; only a stale pin is dropped.
    pub fn knock(&self, target: Knock, cx: &mut Context<Self>) -> Task<Reach> {
        let paths = self.book.paths().clone();
        let file = self.book.servers_file();
        let ssh = self.ssh.clone();
        let identities = own_identities(&self.home);
        let demo = Runtime::get(cx).source == Source::Demo;

        cx.background_spawn(async move {
            // A pin left by a removed server at this address would refuse a new machine there.
            let forget_stale_pin = |host: &str, port: u32| {
                file.as_ref()
                    .and_then(|file| ServersStore::open(file).ok())
                    .is_some_and(|store| forget_orphan_pin(&store, &HostKeySsh, &paths, host, port))
            };

            knock(
                &target,
                |host, port| {
                    if demo {
                        demo_reach(host, port)
                    } else {
                        reach_ssh(host, port, REACH_TIMEOUT)
                    }
                },
                |target| -> Access {
                    probe_access(target, &paths, ssh.as_ref(), &identities, &|| {
                        forget_stale_pin(&target.host, target.port)
                    })
                },
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use gpui::TestAppContext;

    use super::super::access::Ran;
    use super::super::setup::KeyChoice;
    use super::*;

    struct Answers(Mutex<Vec<Ran>>);

    impl Runner for Answers {
        fn run(&self, _: Vec<String>, _: &str, _: Vec<(String, String)>) -> Ran {
            self.0
                .lock()
                .ok()
                .and_then(|mut answers| answers.pop())
                .unwrap_or(Ran {
                    code: Some(0),
                    stderr: String::new(),
                })
        }
    }

    fn area(
        answers: Vec<(i32, &str)>,
        cx: &mut TestAppContext,
    ) -> (Entity<ServersArea>, tempfile::TempDir) {
        let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let book = RunBook::new(ServersConfig::default(), folder.path().to_path_buf());
        let ssh = Arc::new(Answers(Mutex::new(
            answers
                .into_iter()
                .rev()
                .map(|(code, stderr)| Ran {
                    code: Some(code),
                    stderr: stderr.into(),
                })
                .collect(),
        )));
        let home = folder.path().to_path_buf();

        cx.update(|cx| crate::testing::app(crate::i18n::Locale::En, cx));

        (
            cx.new(|_| ServersArea::new(Box::new(book), ssh, home)),
            folder,
        )
    }

    fn draft() -> Draft {
        Draft {
            name: "Atelier".into(),
            slug: String::new(),
            host: "203.0.113.10".into(),
            port: 22,
            user: "root".into(),
            key: KeyChoice::Generate,
        }
    }

    #[gpui::test]
    fn an_addition_without_a_password_installs_nothing(cx: &mut TestAppContext) {
        let (area, _folder) = area(Vec::new(), cx);

        area.update(cx, |area, cx| area.add(draft(), None, cx));
        cx.run_until_parked();

        area.read_with(cx, |area, _| {
            assert_eq!(area.servers().len(), 1);
            assert!(matches!(
                &area.addition,
                Addition::Added {
                    public_key: Some(_),
                    copy_id: Some(_),
                    ..
                }
            ));
            assert_eq!(area.key_install, KeyInstallState::Idle);
        });
    }

    #[gpui::test]
    fn the_key_is_installed_with_the_password_in_the_same_gesture(cx: &mut TestAppContext) {
        let (area, _folder) = area(vec![(0, ""), (0, "")], cx);

        area.update(cx, |area, cx| area.add(draft(), Some("hunter2".into()), cx));
        cx.run_until_parked();

        area.read_with(cx, |area, _| {
            assert_eq!(
                area.key_install,
                KeyInstallState::Done(KeyInstall::Opened { installed: true })
            );
        });
    }

    #[gpui::test]
    fn a_refused_password_creates_nothing_and_tells_the_form(cx: &mut TestAppContext) {
        let (area, _folder) = area(vec![(255, "Permission denied (publickey,password).")], cx);

        area.update(cx, |area, cx| area.add(draft(), Some("wrong".into()), cx));
        cx.run_until_parked();

        area.read_with(cx, |area, _| {
            assert!(area.servers().is_empty());
            assert!(matches!(
                &area.addition,
                Addition::Failed(Phrase::SetupPassword { .. })
            ));
        });
    }

    #[gpui::test]
    fn a_creation_refusal_comes_back_as_is(cx: &mut TestAppContext) {
        let (area, _folder) = area(Vec::new(), cx);
        let refused = Draft {
            host: "not a host".into(),
            ..draft()
        };

        area.update(cx, |area, cx| area.add(refused, None, cx));
        cx.run_until_parked();

        area.read_with(cx, |area, _| {
            assert!(matches!(
                &area.addition,
                Addition::Failed(Phrase::SetupHost { .. })
            ));
        });
    }

    #[gpui::test]
    fn removing_the_server_being_keyed_drops_its_key_install(cx: &mut TestAppContext) {
        let (area, _folder) = area(Vec::new(), cx);

        area.update(cx, |area, cx| area.add(draft(), None, cx));
        cx.run_until_parked();

        area.update(cx, |area, cx| {
            let id = area.servers()[0].id.clone();

            area.key_install = KeyInstallState::Working(KeyPhase::Authorizing);
            area.remove(&id, cx);
        });

        area.read_with(cx, |area, _| {
            assert!(matches!(area.addition, Addition::Idle));
            assert_eq!(area.key_install, KeyInstallState::Idle);
        });
    }

    #[gpui::test]
    fn an_edit_that_moves_the_address_says_the_pin_was_dropped(cx: &mut TestAppContext) {
        let (area, _folder) = area(Vec::new(), cx);

        area.update(cx, |area, cx| area.add(draft(), None, cx));
        cx.run_until_parked();

        area.update(cx, |area, cx| {
            let mut servers = area.servers().to_vec();

            servers[0].host_fingerprint = Some("SHA256:pin".into());
            let _ = area.written(servers, cx);

            let id = area.servers()[0].id.clone();
            let changes = Changes {
                host: Some("203.0.113.11".into()),
                ..Changes::default()
            };

            area.update(&id, &changes, cx);

            assert_eq!(
                area.edit,
                EditState::Done {
                    server_id: id,
                    host_key_dropped: true
                }
            );
        });
    }

    #[gpui::test]
    fn the_public_key_is_shown_then_hidden(cx: &mut TestAppContext) {
        let (area, _folder) = area(Vec::new(), cx);

        area.update(cx, |area, cx| area.add(draft(), None, cx));
        cx.run_until_parked();

        area.update(cx, |area, cx| {
            let id = area.servers()[0].id.clone();

            area.toggle_public_key(&id, cx);
            assert!(
                area.revealed
                    .get(&id)
                    .is_some_and(|key| key.starts_with("ssh-ed25519"))
            );

            area.toggle_public_key(&id, cx);
            assert!(area.revealed.is_empty());
        });
    }
}
