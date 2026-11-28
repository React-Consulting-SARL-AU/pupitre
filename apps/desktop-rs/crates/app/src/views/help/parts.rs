use gpui::{AnyElement, App, IntoElement, SharedString};
use ui::{Button, ButtonSize, Callout, CalloutTone, CopyField, IconName};

use crate::i18n::{fill, t};
use crate::stores::navigation::{Navigation, View};
use crate::views::settings::ssh::SshLine;

/// What every section addresses: the server shown, the name `ssh` reaches it by, and a project's folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub server: SshLine,
    pub host: String,
    pub project_path: String,
}

/// With the include laid the server answers to its name; without, to its account and address.
pub fn target_of(
    servers: &[SshLine],
    shared: bool,
    active: Option<&str>,
    project_path: Option<String>,
    placeholder: &str,
) -> Option<Target> {
    let server = servers
        .iter()
        .find(|server| Some(server.id.as_str()) == active)
        .or_else(|| servers.first())?
        .clone();
    let host = if shared {
        server.ssh.clone()
    } else {
        format!("{}@{}", server.user, server.host)
    };

    Some(Target {
        server,
        host,
        project_path: project_path.unwrap_or_else(|| placeholder.to_owned()),
    })
}

/// Electron's `HelpModuleLine`.
pub fn module_line(module: &str, server: &str, installed: bool, cx: &App) -> AnyElement {
    let words = &t(cx).help;
    let values = [("module", module), ("server", server)];

    if installed {
        return Callout::new(CalloutTone::Ok, fill(words.module_installed, &values))
            .bare()
            .into_any_element();
    }

    Callout::new(CalloutTone::Warn, fill(words.module_missing, &values))
        .fix(Some(words.module_missing_fix))
        .action(
            Button::new(
                SharedString::from(format!("help-services-{module}")),
                words.module_open,
            )
            .icon(IconName::Boxes)
            .size(ButtonSize::Sm)
            .on_click(|_, _, cx| {
                Navigation::get(cx).update(cx, |navigation, cx| {
                    navigation.go_to(View::Services, cx);
                });
            }),
        )
        .bare()
        .into_any_element()
}

pub fn steps(target: &Target, tool: &str) -> String {
    [
        format!("ssh {}", target.host),
        format!("tmux new -A -s {tool}"),
        format!("cd {} && {tool}", target.project_path),
    ]
    .join("\n")
}

/// Electron's `HelpTerminalSteps`: three lines to paste, copied together.
pub fn terminal_steps(target: &Target, tool: &str, label: &'static str, cx: &App) -> AnyElement {
    let strings = t(cx);

    CopyField::new(
        SharedString::from(format!("help-steps-{tool}")),
        label,
        steps(target, tool),
        strings.help.copy_steps,
        strings.common.copied,
    )
    .help(strings.help.terminal_detail)
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(id: &str) -> SshLine {
        SshLine {
            id: id.to_owned(),
            name: id.to_uppercase(),
            ssh: format!("{id}-ssh"),
            user: "dev".to_owned(),
            host: "203.0.113.4".to_owned(),
            port: 2222,
        }
    }

    #[test]
    fn the_target_follows_the_active_server_and_the_include() {
        let servers = [line("a"), line("b")];
        let shared = target_of(&servers, true, Some("b"), None, "~/projects/my-project");
        let unshared = target_of(
            &servers,
            false,
            Some("gone"),
            Some("/home/dev/projects/x".to_owned()),
            "",
        );

        assert_eq!(
            shared.as_ref().map(|target| target.host.as_str()),
            Some("b-ssh")
        );
        assert_eq!(
            unshared
                .as_ref()
                .map(|target| (target.server.id.as_str(), target.host.as_str())),
            Some(("a", "dev@203.0.113.4"))
        );
        assert!(target_of(&[], true, None, None, "").is_none());

        let lines = steps(&unshared.unwrap_or_else(|| panic!("no target")), "codex");

        assert_eq!(
            lines,
            "ssh dev@203.0.113.4\ntmux new -A -s codex\ncd /home/dev/projects/x && codex"
        );
    }
}
