//! Electron's `shared/editors.ts` and `project-editors.tsx`: the project's folder opened in an editor on this
//! computer, reaching the server by the SSH name the app gave it.

use contract::Service;
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, div,
};
use ui::{ActiveTheme, ButtonVariant, ConfirmDialog, IconButton, IconName, TypeExt};

use crate::fleet::{Origin, Server};
use crate::i18n::{fill, t};
use crate::views::project::store::{GitReading, ProjectPage, SHARE};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorId {
    Jetbrains,
    Vscode,
    Cursor,
    Zed,
}

pub(crate) const EDITORS: &str = "project-editors";

pub struct RemoteEditor {
    pub id: EditorId,
    pub name: &'static str,
    pub module: &'static str,
    /// Cursor's mark is its agent module's logo, not the server module's.
    pub logo: &'static str,
    /// Gateway refuses a link that names neither the backend folder nor one to download.
    pub backend: bool,
}

/// VS Code and Cursor share the `editor.vscode` server; only the reader knows which app they run locally.
pub const REMOTE_EDITORS: [RemoteEditor; 4] = [
    RemoteEditor {
        id: EditorId::Jetbrains,
        name: "JetBrains Gateway",
        module: "editor.jetbrains",
        logo: "editor.jetbrains",
        backend: true,
    },
    RemoteEditor {
        id: EditorId::Vscode,
        name: "VS Code",
        module: "editor.vscode",
        logo: "editor.vscode",
        backend: false,
    },
    RemoteEditor {
        id: EditorId::Cursor,
        name: "Cursor",
        module: "editor.vscode",
        logo: "ai.cursor",
        backend: false,
    },
    RemoteEditor {
        id: EditorId::Zed,
        name: "Zed",
        module: "editor.zed",
        logo: "editor.zed",
        backend: false,
    },
];

pub fn editor_by_id(id: EditorId) -> &'static RemoteEditor {
    REMOTE_EDITORS
        .iter()
        .find(|editor| editor.id == id)
        .unwrap_or(&REMOTE_EDITORS[1])
}

/// The folder the server's editor backend was laid in, as the snapshot names it.
pub fn backend_of(services: &[Service], module: &str) -> Option<String> {
    services
        .iter()
        .find(|service| service.id == module)
        .and_then(|service| service.path.clone())
        .filter(|path| !path.is_empty())
}

pub fn editors_for(services: &[Service]) -> Vec<&'static RemoteEditor> {
    REMOTE_EDITORS
        .iter()
        .filter(|editor| {
            services.iter().any(|service| service.id == editor.module)
                && (!editor.backend || backend_of(services, editor.module).is_some())
        })
        .collect()
}

fn path_ok(path: &str) -> bool {
    let Some(rest) = path.strip_prefix('/') else {
        return false;
    };

    rest.len() <= 240
        && rest
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_.-/+@".contains(c))
        && !path.split('/').any(|segment| segment == "..")
}

pub(crate) fn encoded(value: &str) -> String {
    value
        .bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
                char::from(byte).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect()
}

/// The SSH alias carries account, port and keys; Gateway still insists on port and user in the link.
pub fn remote_editor_url(
    editor: &RemoteEditor,
    server: &Server,
    name: &str,
    path: &str,
    backend: Option<&str>,
) -> Option<String> {
    if !path_ok(path) || (editor.backend && backend.is_none()) {
        return None;
    }

    let (port, user) = match server.origin {
        Origin::System => (22, ""),
        Origin::App => (server.port, server.user.as_str()),
    };

    Some(match editor.id {
        EditorId::Jetbrains => format!(
            "jetbrains-gateway://connect#type=ssh&host={}&port={port}&user={}&projectPath={}&idePath={}&deploy=false",
            encoded(name),
            encoded(user),
            encoded(path),
            encoded(backend.unwrap_or_default()),
        ),
        EditorId::Vscode => format!("vscode://vscode-remote/ssh-remote+{name}{path}"),
        EditorId::Cursor => format!("cursor://vscode-remote/ssh-remote+{name}{path}"),
        EditorId::Zed => format!("zed://ssh/{name}{path}"),
    })
}

/// The editors laid on the server, beside the project's actions: held in place, disabled, until git named the folder.
pub fn editors(
    page: &ProjectPage,
    services: &[Service],
    _: &mut Window,
    cx: &mut Context<ProjectPage>,
) -> Option<AnyElement> {
    let (root, waiting) = match &page.git {
        GitReading::Read { git, .. } => (page.folder(git, cx), false),
        GitReading::Reading => (page.name.clone(), true),
        GitReading::Failed(_) => return None,
    };
    let shown = editors_for(services);

    if shown.is_empty() || root.is_empty() {
        return None;
    }

    let strings = &t(cx).project;
    let colors = cx.theme().colors;

    let buttons = shown.iter().map(|editor| {
        let entity = cx.entity();
        let id = editor.id;
        let label = fill(
            strings.editors_open,
            &[("editor", editor.name), ("root", &root)],
        );

        IconButton::logo(
            ElementId::Name(format!("editor-{}", editor.name).into()),
            editor.logo,
            IconName::FolderCode,
            label,
        )
        .disabled(waiting)
        .on_click(move |_, _, cx| {
            entity.update(cx, |page, cx| page.pick_editor(id, cx));
        })
    });

    let dialog = page.editor_asking.map(|id| {
        let editor = editor_by_id(id);
        let (cancel, confirm) = (cx.entity(), cx.entity());
        let file = page.share_first.clone().unwrap_or_default();

        ConfirmDialog::new(
            "editor-share",
            editor.name,
            fill(
                strings.editors_share_question,
                &[("editor", editor.name), ("file", &file), ("root", &root)],
            ),
            strings.editors_share_and_open,
            t(cx).common.cancel,
            true,
        )
        .confirm_variant(ButtonVariant::Inverse)
        .working(page.pending.is(SHARE))
        .on_cancel(move |_, cx| cancel.update(cx, |page, cx| page.ask_editor(None, cx)))
        .on_confirm(move |_, cx| confirm.update(cx, |page, cx| page.share_and_open(id, cx)))
    });

    Some(
        div()
            .id(EDITORS)
            .debug_selector(|| EDITORS.into())
            .aria_label(strings.editors_group)
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .child(
                div()
                    .mr_1()
                    .text_small()
                    .text_color(colors.ink_3)
                    .child(strings.editors_label),
            )
            .children(buttons)
            .children(dialog)
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn service(id: &str, path: Option<&str>) -> Service {
        serde_json::from_value(serde_json::json!({
            "id": id, "name": id, "state": "running", "path": path,
        }))
        .unwrap_or_else(|error| panic!("{error}"))
    }

    fn server(origin: Origin) -> Server {
        Server {
            id: "a1b2c3".into(),
            name: "Atelier".into(),
            host: "203.0.113.7".into(),
            port: 2222,
            user: "dev".into(),
            origin,
            slug: Some("atelier".into()),
            key_path: None,
            grant: None,
        }
    }

    #[test]
    fn cursor_carries_its_own_mark_beside_vs_code_on_the_same_server_module() {
        let vscode = editor_by_id(EditorId::Vscode);
        let cursor = editor_by_id(EditorId::Cursor);

        assert_eq!(cursor.module, vscode.module);
        assert_eq!(cursor.logo, "ai.cursor");
        assert_ne!(cursor.logo, vscode.logo);
    }

    #[test]
    fn an_editor_shows_once_its_module_is_laid_gateway_once_its_backend_is_named() {
        let laid = [
            service("editor.vscode", None),
            service("editor.jetbrains", None),
        ];
        let ids: Vec<EditorId> = editors_for(&laid).iter().map(|editor| editor.id).collect();

        assert_eq!(ids, [EditorId::Vscode, EditorId::Cursor]);

        let with_backend = [
            service("editor.jetbrains", Some("/opt/idea")),
            service("editor.zed", None),
        ];
        let ids: Vec<EditorId> = editors_for(&with_backend)
            .iter()
            .map(|editor| editor.id)
            .collect();

        assert_eq!(ids, [EditorId::Jetbrains, EditorId::Zed]);
    }

    #[test]
    fn each_editor_opens_the_folder_through_the_ssh_name() {
        let app = server(Origin::App);
        let folder = "/home/dev/projects/flyleaf/api";

        assert_eq!(
            remote_editor_url(
                editor_by_id(EditorId::Vscode),
                &app,
                "atelier",
                folder,
                None
            )
            .as_deref(),
            Some("vscode://vscode-remote/ssh-remote+atelier/home/dev/projects/flyleaf/api")
        );
        assert_eq!(
            remote_editor_url(
                editor_by_id(EditorId::Cursor),
                &app,
                "atelier",
                folder,
                None
            )
            .as_deref(),
            Some("cursor://vscode-remote/ssh-remote+atelier/home/dev/projects/flyleaf/api")
        );
        assert_eq!(
            remote_editor_url(editor_by_id(EditorId::Zed), &app, "atelier", folder, None)
                .as_deref(),
            Some("zed://ssh/atelier/home/dev/projects/flyleaf/api")
        );
        assert_eq!(
            remote_editor_url(
                editor_by_id(EditorId::Jetbrains),
                &app,
                "atelier",
                folder,
                Some("/home/dev/.cache/JetBrains/RemoteDev/dist/idea")
            )
            .as_deref(),
            Some(
                "jetbrains-gateway://connect#type=ssh&host=atelier&port=2222&user=dev&projectPath=%2Fhome%2Fdev%2Fprojects%2Fflyleaf%2Fapi&idePath=%2Fhome%2Fdev%2F.cache%2FJetBrains%2FRemoteDev%2Fdist%2Fidea&deploy=false"
            )
        );
    }

    #[test]
    fn a_system_host_is_reached_as_the_reader_configured_it() {
        let system = server(Origin::System);
        let url = remote_editor_url(
            editor_by_id(EditorId::Jetbrains),
            &system,
            "box",
            "/srv/app",
            Some("/opt/idea"),
        )
        .unwrap_or_default();

        assert!(url.contains("&port=22&user=&"), "{url}");
    }

    #[test]
    fn a_folder_that_could_smuggle_anything_opens_nothing() {
        let app = server(Origin::App);
        let vscode = editor_by_id(EditorId::Vscode);

        for path in [
            "relative/path",
            "/home/dev/../root",
            "/home/dev/a b",
            "/home/dev/a\nb",
            "/x?y",
        ] {
            assert_eq!(
                remote_editor_url(vscode, &app, "atelier", path, None),
                None,
                "{path}"
            );
        }

        assert_eq!(
            remote_editor_url(
                editor_by_id(EditorId::Jetbrains),
                &app,
                "atelier",
                "/srv",
                None
            ),
            None
        );
    }
}
