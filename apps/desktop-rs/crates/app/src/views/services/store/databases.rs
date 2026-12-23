use agent_client::Call;
use contract::ServiceState;
use contract::schema::{
    DbDropParams, DbDropResult, DbDumpResult, DbImportParams, DbListParams, DbListResult,
    DbListResultDatabasesItem as Database, DbUrlParamsEngine,
};
use gpui::{App, Context};

use super::{DUMPS_DIR, DatabaseOutcome, ServicesStore, active, database_of_dump, engine_of};
use crate::runtime::Runtime;
use crate::stores::load::Load;
use crate::stores::pending::Gestures;
use crate::views::services::tabs::ServiceTab;
use crate::views::transfers;

const LIST: &str = "db.list";
const NAME_MAX: usize = 64;
const DAY_DIGITS: usize = 8;
const HOUR_DIGITS: usize = 4;

/// What a row of the list is doing, one gesture at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doing {
    Exporting,
    Deleting,
    OpeningShell,
}

impl Doing {
    fn command(self) -> &'static str {
        match self {
            Self::Exporting => "db.dump",
            Self::Deleting => "db.drop",
            Self::OpeningShell => "db.shell",
        }
    }
}

/// The agent's own rule: such a name reaches a file name and an argv, any other is only listed and deleted.
pub fn exportable(name: &str) -> bool {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';

    name.len() <= NAME_MAX && name.starts_with(word) && name.chars().all(|c| word(c) || c == '-')
}

/// The database an export was taken from: `shop_20260101-1200.sql` holds shop.
pub fn database_of_export(file: &str) -> Option<&str> {
    let (stem, _) = file.split_once('.')?;
    let (name, stamp) = stem.rsplit_once('_')?;
    let (day, hour) = stamp.split_once('-')?;
    let digits =
        |text: &str, count: usize| text.len() == count && text.chars().all(|c| c.is_ascii_digit());

    (exportable(name) && digits(day, DAY_DIGITS) && digits(hour, HOUR_DIGITS)).then_some(name)
}

pub(super) fn working_key(cmd: &str, server: &str, module: &str, name: &str) -> String {
    format!("{cmd}:{server}:{module}:{name}")
}

fn listing_key(server: &str, module: &str) -> String {
    format!("{LIST}:{server}:{module}")
}

fn listed_by(server: &str, cx: &App) -> bool {
    Runtime::client(cx)
        .session(server)
        .is_none_or(|hello| hello.allows(LIST))
}

/// An export goes back into the database it was taken from; an agent without the list only reads the file's name.
pub(super) fn import_of(
    server: &str,
    engine: DbUrlParamsEngine,
    file: &str,
    cx: &App,
) -> DbImportParams {
    match database_of_export(file).filter(|_| listed_by(server, cx)) {
        Some(database) => DbImportParams {
            engine,
            name: Some(file.to_owned()),
            into: Some(database.to_owned()),
        },
        None => DbImportParams {
            engine,
            name: Some(database_of_dump(file)),
            into: None,
        },
    }
}

impl ServicesStore {
    /// False on an agent older than the list: the page keeps the gestures it always had.
    pub fn lists_databases(&self, cx: &App) -> bool {
        active(cx).is_none_or(|server| listed_by(&server, cx))
    }

    pub fn databases(&self) -> Option<&Load<Vec<Database>>> {
        self.databases.as_ref()
    }

    pub fn is_listing(&self, cx: &App) -> bool {
        active(cx)
            .zip(self.open.as_deref())
            .is_some_and(|(server, module)| self.pending.is(&listing_key(&server, module)))
    }

    pub fn doing(&self, name: &str, cx: &App) -> Option<Doing> {
        let (server, module) = active(cx).zip(self.open.as_deref())?;

        [Doing::Exporting, Doing::Deleting, Doing::OpeningShell]
            .into_iter()
            .find(|doing| {
                self.pending
                    .is(&working_key(doing.command(), &server, module, name))
            })
    }

    pub fn deleting(&self) -> Option<&Database> {
        self.deleting.as_ref()
    }

    /// Opens the question on that database, with nothing left of an earlier refusal; `None` closes it.
    pub fn ask_deletion(&mut self, database: Option<Database>, cx: &mut Context<Self>) {
        if database.is_some() {
            self.problem = None;
        }

        self.deleting = database;
        cx.notify();
    }

    /// Where this visit's export of a database was written, which its deletion reminds of.
    pub fn exported(&self, name: &str) -> Option<&str> {
        self.exported.get(name).map(String::as_str)
    }

    pub fn database_of_file(&self, file: &str, cx: &App) -> String {
        database_of_export(file)
            .filter(|_| self.lists_databases(cx))
            .map_or_else(|| database_of_dump(file), str::to_owned)
    }

    fn is_on(&self, server: &str, module: &str, cx: &App) -> bool {
        self.open.as_deref() == Some(module) && active(cx).as_deref() == Some(server)
    }

    /// The list on screen follows what just changed on the server; elsewhere the tab reads it when it opens.
    pub(super) fn follow_databases(&mut self, cx: &mut Context<Self>) {
        if self.tab == ServiceTab::Database {
            self.read_databases(cx);
        }
    }

    pub fn read_databases(&mut self, cx: &mut Context<Self>) {
        let (Some(server), Some(module), Load::Ready(detail)) =
            (active(cx), self.open.clone(), &self.detail)
        else {
            return;
        };
        let Some(engine) = engine_of(&module).filter(|_| listed_by(&server, cx)) else {
            return;
        };

        if matches!(detail.state, ServiceState::Stopped | ServiceState::Failed) {
            self.databases = None;
            cx.notify();

            return;
        }

        let key = listing_key(&server, &module);

        if self.pending.is(&key) {
            self.databases_moved = true;

            return;
        }

        if !matches!(self.databases, Some(Load::Ready(_))) {
            self.databases = Some(Load::Loading);
        }

        self.databases_moved = false;

        let client = Runtime::client(cx);
        let target = server.clone();
        let work = async move {
            client
                .call::<DbListResult>(&target, LIST, DbListParams { engine }, Call::new())
                .await
        };

        self.gesture(key, cx, work, move |store, answer, cx| {
            if !store.is_on(&server, &module, cx) {
                return;
            }

            store.databases = Some(Load::from_answer(answer.map(|listed| listed.databases)));

            if store.databases_moved {
                store.read_databases(cx);
            }
        });
    }

    pub fn export_database(&mut self, name: &str, cx: &mut Context<Self>) {
        let (Some(module), Some((server, params))) = (
            self.open.clone(),
            self.engine_call(Some(name.to_owned()), cx),
        ) else {
            return;
        };
        let client = Runtime::client(cx);
        let (turns, target) = (self.turns.clone(), server.clone());
        let work = async move {
            let _turn = turns.lock().await;

            client
                .call::<DbDumpResult>(&target, "db.dump", params, Call::new())
                .await
        };
        let key = working_key("db.dump", &server, &module, name);
        let name = name.to_owned();

        self.problem = None;
        self.gesture(key, cx, work, move |store, answer, cx| {
            if !store.is_on(&server, &module, cx) {
                return;
            }

            match answer {
                Ok(dumped) => {
                    store.exported.insert(name, dumped.path.clone());
                    store.database = Some(DatabaseOutcome::Dump {
                        path: dumped.path,
                        bytes: dumped.size_bytes,
                    });

                    if store.dumps.is_some() {
                        store.read_dumps(cx);
                    }
                }
                Err(error) => store.problem = Some(error),
            }
        });
    }

    pub fn drop_database(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some((server, module)) = active(cx).zip(self.open.clone()) else {
            return;
        };
        let Some(engine) = engine_of(&module) else {
            return;
        };
        let client = Runtime::client(cx);
        let params = DbDropParams {
            engine,
            name: name.to_owned(),
        };
        let (turns, target) = (self.turns.clone(), server.clone());
        let work = async move {
            let _turn = turns.lock().await;

            client
                .call::<DbDropResult>(&target, "db.drop", params, Call::new())
                .await
        };

        self.deleting = None;
        self.problem = None;
        self.gesture(
            working_key("db.drop", &server, &module, name),
            cx,
            work,
            move |store, answer, cx| {
                if !store.is_on(&server, &module, cx) {
                    return;
                }

                match answer {
                    Ok(gone) => {
                        if let Some(Load::Ready(listed)) = &mut store.databases {
                            listed.retain(|database| database.name != gone.dropped);
                        }
                    }
                    Err(error) => store.problem = Some(error),
                }

                store.follow_databases(cx);
            },
        );
    }

    /// A dump of the server's folder, saved on this computer where the reader says.
    pub fn download_file(&mut self, file: &str, cx: &mut Context<Self>) {
        let Some(server) = active(cx) else {
            return;
        };

        transfers::pick_and_download(server, format!("{DUMPS_DIR}/{file}"), false, cx);
    }

    #[cfg(test)]
    pub fn answered_databases(&mut self, databases: Vec<Database>, cx: &mut Context<Self>) {
        self.databases = Some(Load::Ready(databases));
        cx.notify();
    }
}
