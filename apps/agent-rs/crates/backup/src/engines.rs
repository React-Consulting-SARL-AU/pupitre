use contract::{
    BACKUP_DUMP_MONGO_ARCHIVE, BACKUP_DUMP_MYSQL_USERS, BACKUP_DUMP_PG_CUSTOM, BACKUP_DUMP_PG_ROLES, BACKUP_DUMP_RDB, BACKUP_DUMP_SQL,
    BACKUP_WHOLE_SERVER, BackupContentDatabase, database_item,
};
use db::stream::{Reader, Writer};
use modules::{Context, Result};

use crate::service::Service;

type List = fn(&Context) -> Result<Vec<String>>;
type Dump = fn(&Context, &str, Writer) -> Result<()>;
type Restore = fn(&Context, &str, i64, Reader) -> Result<()>;

pub(crate) struct Engine {
    pub(crate) name: &'static str,
    pub(crate) module: &'static str,
    pub(crate) format: &'static str,
    pub(crate) list: Option<List>,
    pub(crate) dump: Option<Dump>,
    pub(crate) restore: Option<Restore>,
    pub(crate) whole: Option<Whole>,
}

/// Belongs to no database, so it comes before them, in a backup as in a restore.
pub(crate) struct Whole {
    pub(crate) format: &'static str,
    pub(crate) dump: fn(&Context, Writer) -> Result<()>,
    pub(crate) restore: fn(&Context, Reader) -> Result<()>,
}

pub(crate) static ENGINES: [Engine; 4] = [
    Engine {
        name: "postgres",
        module: db::postgres::ID,
        format: BACKUP_DUMP_PG_CUSTOM,
        list: Some(db::postgres::databases),
        dump: Some(db::postgres::dump_to),
        restore: Some(db::postgres::restore_from),
        whole: Some(Whole { format: BACKUP_DUMP_PG_ROLES, dump: db::postgres::dump_roles, restore: db::postgres::restore_roles }),
    },
    Engine {
        name: "mysql",
        module: db::mysql::ID,
        format: BACKUP_DUMP_SQL,
        list: Some(db::mysql::databases),
        dump: Some(db::mysql::dump_to),
        restore: Some(db::mysql::restore_from),
        whole: Some(Whole { format: BACKUP_DUMP_MYSQL_USERS, dump: db::mysql::dump_users, restore: db::mysql::restore_users }),
    },
    Engine {
        name: "mongodb",
        module: db::mongodb::ID,
        format: BACKUP_DUMP_MONGO_ARCHIVE,
        list: Some(db::mongodb::databases),
        dump: Some(db::mongodb::dump_to),
        restore: Some(db::mongodb::restore_from),
        whole: None,
    },
    Engine {
        name: "redis",
        module: db::redis::ID,
        format: "",
        list: None,
        dump: None,
        restore: None,
        whole: Some(Whole { format: BACKUP_DUMP_RDB, dump: db::redis::snapshot, restore: db::redis::restore_snapshot }),
    },
];

pub(crate) struct Holding {
    pub(crate) engine: &'static Engine,
    pub(crate) sibling: Context,
    pub(crate) names: Vec<String>,
    pub(crate) error: Option<modules::Error>,
}

impl Holding {
    /// Includes the Redis snapshot; a name that cannot be carried is not an item.
    pub(crate) fn items(&self) -> Vec<BackupContentDatabase> {
        let mut items = Vec::new();

        if self.engine.list.is_none() && self.engine.whole.is_some() {
            items.push(item(self.engine.name, BACKUP_WHOLE_SERVER));
        }

        items.extend(self.names.iter().filter(|name| carriable(name)).map(|name| item(self.engine.name, name)));

        items
    }
}

fn item(engine: &str, name: &str) -> BackupContentDatabase {
    BackupContentDatabase { engine: engine.into(), name: name.into(), item: database_item(engine, name), included: false }
}

/// A name reaches an argv and a statement as is: one read as an option, or breaking a quote, is left out.
pub(crate) fn carriable(name: &str) -> bool {
    db::dumps::safe_name(name)
}

pub(crate) fn engine_named(name: &str) -> Option<&'static Engine> {
    ENGINES.iter().find(|candidate| candidate.name == name)
}

impl Service {
    pub(crate) fn installed(&self, ctx: &Context, id: &str) -> Option<Context> {
        let sibling = ctx.sibling(id)?;
        let module = self.options().engine.registry.get(id)?;

        module.check(&sibling).is_ok_and(|status| status.installed).then_some(sibling)
    }

    pub(crate) fn holdings(&self, ctx: &Context) -> Vec<Holding> {
        let remembered = modules::remembered(ctx.sys(), self.install_path()).unwrap_or_default();
        let mut found = Vec::new();

        for candidate in &ENGINES {
            if !remembered.modules.iter().any(|id| id == candidate.module) {
                continue;
            }

            let Some(sibling) = self.installed(ctx, candidate.module) else {
                continue;
            };

            let mut held = Holding { engine: candidate, sibling, names: Vec::new(), error: None };

            if let Some(list) = candidate.list {
                match list(&held.sibling) {
                    Ok(names) => held.names = names,
                    Err(error) => held.error = Some(error),
                }
            }

            found.push(held);
        }

        found
    }
}
