//! The backups the console knows, through the signed-in account: Electron's `backups-run.ts` platform calls.

use std::sync::Arc;

use platform::{Account, PlatformBackup};

use crate::fleet::SharedServers;
use crate::views::backups::console::Console;
use crate::views::backups::problem::Problem;

pub struct AccountConsole {
    account: Arc<Account>,
    servers: SharedServers,
}

impl AccountConsole {
    pub fn new(account: Arc<Account>, servers: SharedServers) -> Self {
        Self { account, servers }
    }
}

impl Console for AccountConsole {
    fn backups(&self, server: Option<&str>) -> Result<Vec<PlatformBackup>, Problem> {
        Ok(self.account.backups(server)?)
    }

    fn restored(&self, backup: &str, server: &str) -> Result<(), Problem> {
        Ok(self.account.backup_restored(backup, server)?)
    }

    /// The agent's hello names it once enrolled; before that, the grant noted at enrolment does.
    fn server_id(&self, server: &str, session: Option<String>) -> Option<String> {
        session.or_else(|| {
            self.servers
                .read()
                .ok()?
                .iter()
                .find(|held| held.id == server)?
                .platform_id()
                .map(str::to_owned)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::RwLock;

    use gpui::TestAppContext;

    use super::*;
    use crate::fleet::{Grant, Origin, Server};
    use crate::i18n::Locale;
    use crate::stores::account::AccountArea;

    #[gpui::test]
    fn the_console_id_falls_back_on_the_noted_grant(cx: &mut TestAppContext) {
        let account = cx.update(|cx| {
            crate::testing::app(Locale::En, cx);
            AccountArea::get(cx).read(cx).platform()
        });
        let server = Server {
            id: "cmabc".to_owned(),
            name: "Atelier".to_owned(),
            host: "203.0.113.4".to_owned(),
            port: 22,
            user: "dev".to_owned(),
            origin: Origin::App,
            slug: None,
            key_path: None,
            grant: Some(Grant {
                id: Some("srv_42".to_owned()),
                organization: None,
            }),
        };
        let servers: SharedServers = Arc::new(RwLock::new(vec![server]));
        let console = AccountConsole::new(account, servers);

        assert_eq!(
            console.server_id("cmabc", Some("srv_hello".to_owned())),
            Some("srv_hello".to_owned())
        );
        assert_eq!(console.server_id("cmabc", None), Some("srv_42".to_owned()));
        assert_eq!(console.server_id("cmzzz", None), None);
    }
}
