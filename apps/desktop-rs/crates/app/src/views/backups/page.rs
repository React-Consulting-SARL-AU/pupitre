use gpui::{Context, IntoElement, ParentElement, Render, Window, div};
use ui::{Button, ButtonVariant, IconName};

use crate::i18n::t;
use crate::stores::servers::Servers;
use crate::stores::snapshot::Snapshot;
use crate::views::backups::list::list_section;
use crate::views::backups::name_dialog::name_dialog;
use crate::views::backups::outcome::outcome_section;
use crate::views::backups::status::status_section;
use crate::views::backups::store::BackupsPage;
use crate::views::scaffold::Screen;

const DOCKER: &str = "runtime.docker";

impl Render for BackupsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let words = &t(cx).backups;
        let page = cx.entity();
        let configured = self.configured();
        let unread = self.status.ready().is_none();
        let eyebrow = Servers::get(cx)
            .read(cx)
            .list()
            .iter()
            .find(|server| server.id == self.server)
            .map(|server| server.name.clone())
            .unwrap_or_default();
        let docker = Snapshot::get(cx)
            .read(cx)
            .of(Some(&self.server))
            .is_some_and(|snapshot| snapshot.services.iter().any(|service| service.id == DOCKER));

        let mut screen = Screen::new("backups", words.title).eyebrow(eyebrow);

        if configured {
            let page = page.clone();

            screen = screen.action(
                Button::new("backup-run-now", words.run_now)
                    .icon(IconName::HardDriveUpload)
                    .variant(ButtonVariant::Inverse)
                    .loading(self.running())
                    .disabled(self.busy())
                    .on_click(move |_, _, cx| page.update(cx, |page, cx| page.ask_name(true, cx))),
            );
        }

        let status =
            (configured || unread).then(|| status_section(&page, &self.status, docker, cx));
        let list = self
            .list
            .as_ref()
            .filter(|_| !unread)
            .map(|list| list_section(&page, self, list, cx));
        let outcome = outcome_section(&page, self, cx);

        screen
            .children(outcome)
            .children(status)
            .children(list)
            .child(div().child(name_dialog(&page, self.naming, window, cx)))
    }
}
