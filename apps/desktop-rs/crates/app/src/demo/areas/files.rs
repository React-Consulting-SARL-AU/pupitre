//! The server's files under `dev`'s home, laid in the run's state folder and served from there, so a gesture sticks.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{Answer, Demo, Refused};
use crate::demo::events;

/// `projects/` is the project area's: its listing comes from the recorded projects.
const PROJECTS: &str = "projects";

/// One file of each kind the editor colours, so `--demo` shows what a real project looks like in it.
const SAMPLES: [(&str, &str); 19] = [
    (
        "shop/README.md",
        include_str!("../../../demo/files/README.md"),
    ),
    ("shop/.env", include_str!("../../../demo/files/env")),
    (
        "shop/Dockerfile",
        include_str!("../../../demo/files/Dockerfile"),
    ),
    (
        "shop/compose.yaml",
        include_str!("../../../demo/files/compose.yaml"),
    ),
    (
        "shop/config.toml",
        include_str!("../../../demo/files/config.toml"),
    ),
    (
        "shop/deploy.sh",
        include_str!("../../../demo/files/deploy.sh"),
    ),
    (
        "shop/schema.sql",
        include_str!("../../../demo/files/schema.sql"),
    ),
    (
        "shop/logo.svg",
        include_str!("../../../demo/files/logo.svg"),
    ),
    (
        "shop/web/index.html",
        include_str!("../../../demo/files/web/index.html"),
    ),
    (
        "shop/web/styles.css",
        include_str!("../../../demo/files/web/styles.css"),
    ),
    (
        "shop/web/package.json",
        include_str!("../../../demo/files/web/package.json"),
    ),
    (
        "shop/web/src/App.tsx",
        include_str!("../../../demo/files/web/src/App.tsx"),
    ),
    (
        "shop/web/src/api.ts",
        include_str!("../../../demo/files/web/src/api.ts"),
    ),
    (
        "shop/api/main.go",
        include_str!("../../../demo/files/api/main.go"),
    ),
    (
        "shop/api/report.py",
        include_str!("../../../demo/files/api/report.py"),
    ),
    (
        "shop/worker/src/main.rs",
        include_str!("../../../demo/files/worker/src/main.rs"),
    ),
    (
        "shop/store/index.php",
        include_str!("../../../demo/files/shop/index.php"),
    ),
    (
        "shop/android/OrderActivity.kt",
        include_str!("../../../demo/files/android/OrderActivity.kt"),
    ),
    (
        "shop/billing/Invoice.java",
        include_str!("../../../demo/files/billing/Invoice.java"),
    ),
];

const ICON: &[u8] = include_bytes!("../../../demo/files/icon.png");

/// Long enough to judge typing in a big file.
const LONG_FILE: &str = "shop/web/src/routes.generated.ts";
const LONG_LINES: usize = 10_000;

fn long_file() -> String {
    (0..LONG_LINES)
        .map(|line| {
            format!(
                "export const route{line} = {{ path: \"/orders/{line}\", cached: {} }};\n",
                line % 2 == 0
            )
        })
        .collect()
}

const SEEDED: [(&str, &str); 5] = [
    (
        ".bashrc",
        "export PATH=\"$HOME/.local/bin:$PATH\"\nalias ll='ls -la'\n",
    ),
    (".profile", "[ -f ~/.bashrc ] && . ~/.bashrc\n"),
    (
        "notes.md",
        "# Notes\n\n- Renew the certificate before March.\n- Ask about the backup bucket.\n",
    ),
    (
        "dumps/shop-2026-11-20.sql",
        "-- shop dump\nCREATE TABLE orders (id serial primary key);\n",
    ),
    (
        "logs/deploy.log",
        "2026-11-26T09:12:03Z deploy flyleaf-api 2.7.0 ok\n",
    ),
];

fn refused(code: &'static str, message: String, fix: Option<&str>) -> Answer {
    Err(Refused {
        code,
        message,
        fix: fix.map(str::to_owned),
    })
}

pub(super) fn home(demo: &Demo) -> PathBuf {
    let home = demo.state.join(demo.server).join("home");

    if !home.exists() {
        let texts = SEEDED
            .into_iter()
            .chain(SAMPLES)
            .map(|(path, text)| (path, text.as_bytes()));
        let long = long_file();
        let others = [
            ("shop/web/public/icon.png", ICON),
            (LONG_FILE, long.as_bytes()),
            (
                "backups/site-2026-11-20.tar.gz",
                &[0x1f, 0x8b, 0x08, 0x00][..],
            ),
        ];

        for (path, bytes) in texts.chain(others) {
            let file = home.join(path);

            if let Some(parent) = file.parent() {
                let _ = fs::create_dir_all(parent);
            }

            let _ = fs::write(file, bytes);
        }

        let _ = fs::create_dir_all(home.join(PROJECTS));
    }

    home
}

/// No climbing out: a `..`, an absolute path or a NUL is refused as the agent refuses it.
fn inside(home: &Path, path: &str) -> Result<PathBuf, Refused> {
    let clean =
        !path.starts_with('/') && !path.contains('\0') && path.split('/').all(|part| part != "..");

    if clean {
        Ok(home.join(path))
    } else {
        Err(Refused {
            code: "bad_request",
            message: format!("{path} is outside the home folder"),
            fix: None,
        })
    }
}

fn stamp(meta: &fs::Metadata) -> String {
    let ms = meta
        .modified()
        .ok()
        .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |elapsed| elapsed.as_millis() as i64);

    chrono::DateTime::from_timestamp_millis(ms)
        .map(|moment| moment.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
        .unwrap_or_default()
}

fn described(name: &str, meta: &fs::Metadata) -> Value {
    json!({
        "kind": if meta.is_dir() { "dir" } else { "file" },
        "mode": if meta.is_dir() { "0755" } else { "0644" },
        "modified_at": stamp(meta),
        "name": name,
        "size_bytes": if meta.is_dir() { 0 } else { meta.len() },
    })
}

fn media(path: &str) -> Option<&'static str> {
    let extension = path.rsplit_once('.').map(|(_, ext)| ext.to_lowercase());

    match extension.as_deref() {
        Some("png") => Some("image/png"),
        Some("svg") => Some("image/svg+xml"),
        Some("zip" | "gz" | "tar") => None,
        _ => Some("text/plain"),
    }
}

fn list(home: &Path, path: &str) -> Answer {
    let folder = inside(home, path)?;
    let Ok(read) = fs::read_dir(folder) else {
        return refused(
            "not_found",
            format!("no folder {path}"),
            Some("List its parent with fs.list."),
        );
    };
    let entries: Vec<Value> = read
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();

            entry.metadata().ok().map(|meta| described(&name, &meta))
        })
        .collect();

    Ok(json!({ "entries": entries, "path": path, "truncated": false }))
}

fn stat(home: &Path, path: &str) -> Answer {
    let file = inside(home, path)?;
    let Ok(meta) = fs::metadata(&file) else {
        return refused("not_found", format!("no entry {path}"), None);
    };
    let mut stat = described(path.rsplit('/').next().unwrap_or_default(), &meta);

    stat["path"] = json!(path);

    if let (false, Some(media)) = (meta.is_dir(), media(path)) {
        stat["media_type"] = json!(media);
    }

    Ok(stat)
}

fn done(result: std::io::Result<()>, path: &str, answer: Value) -> Answer {
    match result {
        Ok(()) => Ok(answer),
        Err(error) => refused("internal", format!("{path}: {error}"), None),
    }
}

fn rename(home: &Path, path: &str, to: &str) -> Answer {
    let from = inside(home, path)?;
    let target = inside(home, to)?;

    if target.exists() {
        return refused(
            "conflict",
            format!("{to} already exists"),
            Some("Pick another name."),
        );
    }

    done(fs::rename(from, target), path, json!({ "path": to }))
}

fn remove(home: &Path, path: &str, recursive: bool) -> Answer {
    let entry = inside(home, path)?;
    let held = fs::read_dir(&entry).map_or(0, Iterator::count);

    if entry.is_dir() && held > 0 && !recursive {
        return refused(
            "bad_request",
            format!("the folder is not empty: {path} holds {held} entries"),
            Some(
                "Call fs.remove again with recursive: true to delete the folder and what it holds.",
            ),
        );
    }

    let removed = if entry.is_dir() {
        fs::remove_dir_all(&entry)
    } else {
        fs::remove_file(&entry)
    };

    done(removed, path, json!({ "path": path, "removed": 1 }))
}

fn write(home: &Path, path: &str, content: &str) -> Answer {
    let file = inside(home, path)?;

    if content.is_empty() && file.exists() {
        return refused(
            "conflict",
            format!("{path} already exists"),
            Some("Pick another name."),
        );
    }

    let bytes = STANDARD.decode(content).unwrap_or_default();
    let size = bytes.len();
    let sha256 = fingerprint(&bytes);

    done(
        fs::write(file, bytes),
        path,
        json!({ "path": path, "sha256": sha256, "size_bytes": size }),
    )
}

fn fingerprint(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The bytes go out on `file` events, never in the result, as the agent sends them.
fn read(demo: &Demo, home: &Path, path: &str) -> Answer {
    let file = inside(home, path)?;
    let Some(media) = media(path) else {
        return refused(
            "bad_request",
            format!("{path} is neither text nor an image"),
            Some("Download it to open it."),
        );
    };
    let Ok(bytes) = fs::read(file) else {
        return refused("not_found", format!("no file {path}"), None);
    };
    let chunks = events::file(demo.events, &bytes);

    Ok(json!({
        "path": path,
        "media_type": media,
        "size_bytes": bytes.len(),
        "sha256": fingerprint(&bytes),
        "chunks": chunks,
    }))
}

pub fn answer(demo: &Demo, cmd: &str, params: &Value) -> Option<Answer> {
    let path = params["path"].as_str().unwrap_or_default();

    if !cmd.starts_with("fs.") || (cmd == "fs.list" && path.starts_with(PROJECTS)) {
        return None;
    }

    let home = home(demo);

    Some(match cmd {
        "fs.list" => list(&home, path),
        "fs.stat" => stat(&home, path),
        "fs.mkdir" => inside(&home, path)
            .and_then(|folder| done(fs::create_dir(folder), path, json!({ "path": path }))),
        "fs.rename" => rename(&home, path, params["to"].as_str().unwrap_or_default()),
        "fs.remove" => remove(&home, path, params["recursive"] == true),
        "fs.write" => write(&home, path, params["content"].as_str().unwrap_or_default()),
        "fs.read" => read(demo, &home, path),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::agent::recording;
    use crate::demo::events::Kept;

    fn answered(answer: Option<Answer>) -> Value {
        match answer {
            Some(Ok(value)) => value,
            Some(Err(refused)) => panic!("refused: {}", refused.message),
            None => panic!("not answered"),
        }
    }

    #[test]
    fn the_home_folder_answers_as_the_contract_says() {
        let recording = recording("demo-atelier").unwrap_or_else(|| panic!("no recording"));
        let state = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let kept = Kept::default();
        let demo = Demo {
            server: "demo-atelier",
            recording: &recording,
            state: state.path(),
            events: &kept,
        };

        let listed: contract::schema::FsListResult =
            serde_json::from_value(answered(answer(&demo, "fs.list", &json!({ "path": "" }))))
                .unwrap_or_else(|error| panic!("{error}"));

        assert!(listed.entries.iter().any(|entry| entry.name == "notes.md"));
        assert!(answer(&demo, "fs.list", &json!({ "path": "projects" })).is_none());

        let shop = answered(answer(&demo, "fs.list", &json!({ "path": "shop" })));
        let long = answered(answer(&demo, "fs.stat", &json!({ "path": LONG_FILE })));

        assert!(
            shop["entries"]
                .as_array()
                .is_some_and(|entries| entries.len() >= 10)
        );
        assert!(
            long["size_bytes"]
                .as_u64()
                .is_some_and(|size| size > 500_000)
        );

        let stat: contract::schema::FsStatResult = serde_json::from_value(answered(answer(
            &demo,
            "fs.stat",
            &json!({ "path": "notes.md" }),
        )))
        .unwrap_or_else(|error| panic!("{error}"));

        assert_eq!(
            stat.media_type.map(|media| media.as_str()),
            Some("text/plain")
        );

        let read: contract::schema::FsReadResult = serde_json::from_value(answered(answer(
            &demo,
            "fs.read",
            &json!({ "path": "notes.md" }),
        )))
        .unwrap_or_else(|error| panic!("{error}"));
        let sent = kept.0.borrow();
        let bytes = STANDARD
            .decode(sent[0]["bytes"].as_str().unwrap_or_default())
            .unwrap_or_default();

        assert_eq!(read.chunks, 1);
        assert_eq!(sent[0]["event"], "file");
        assert_eq!(read.sha256, fingerprint(&bytes));
        assert!(String::from_utf8_lossy(&bytes).starts_with("# Notes"));

        answered(answer(&demo, "fs.mkdir", &json!({ "path": "docs" })));
        answered(answer(
            &demo,
            "fs.rename",
            &json!({ "path": "docs", "to": "papers" }),
        ));
        assert!(matches!(
            answer(&demo, "fs.remove", &json!({ "path": "dumps" })),
            Some(Err(Refused {
                code: "bad_request",
                ..
            }))
        ));
        answered(answer(
            &demo,
            "fs.remove",
            &json!({ "path": "dumps", "recursive": true }),
        ));
        assert!(matches!(
            answer(&demo, "fs.list", &json!({ "path": "../.." })),
            Some(Err(Refused {
                code: "bad_request",
                ..
            }))
        ));
    }
}
