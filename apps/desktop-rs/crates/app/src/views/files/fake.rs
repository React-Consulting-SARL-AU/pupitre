//! An agent answering from a small tree, as the Electron store tests' `agentOf` did.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use agent_client::{CallError, EventSink};
use contract::schema::{FsListResultEntriesItem as Entry, FsStatResultKind as Kind};
use contract::{AgentError, Event};
use futures::FutureExt;
use futures::channel::oneshot;
use futures::future::LocalBoxFuture;
use serde_json::{Map, Value, json};

use crate::views::files::bytes::{base64_of, fingerprint};
use crate::views::files::paths::{name_of, under};
use crate::views::files::remote::{Remote, Shared};

pub const SERVER: &str = "srv-1";
pub const ENV: &str = "PORT=3000\n";

pub fn entry(name: &str, kind: Kind) -> Entry {
    Entry {
        kind,
        mode: "0644".to_owned(),
        modified_at: "2026-09-01T10:00:00Z".to_owned(),
        name: name.to_owned(),
        size_bytes: 10,
    }
}

pub fn refused(code: &str, message: &str, fix: Option<&str>) -> CallError {
    let mut error = AgentError::new(code, message);

    error.fix = fix.map(str::to_owned);
    CallError::Agent(Box::new(error))
}

type Answer = Result<Value, CallError>;
type Rule = Box<dyn Fn(&Value) -> Option<Answer>>;

#[derive(Default)]
pub struct Agent {
    pub tree: RefCell<BTreeMap<String, Vec<Entry>>>,
    pub calls: RefCell<Vec<(String, Value)>>,
    /// The digest `fs.stat { hash: true }` reports, when a test moves the file.
    pub on_server: RefCell<String>,
    /// What `fs.read` sends for a path; `ENV` for any other.
    pub texts: RefCell<BTreeMap<String, String>>,
    rules: RefCell<Vec<(String, Rule)>>,
    held: RefCell<Vec<(String, oneshot::Receiver<()>)>>,
}

impl Agent {
    pub fn new() -> Rc<Self> {
        let agent = Rc::new(Self::default());
        let tree = [
            (
                "",
                vec![entry("projects", Kind::Dir), entry(".bashrc", Kind::File)],
            ),
            ("projects", vec![entry("atlas", Kind::Dir)]),
            (
                "projects/atlas",
                vec![
                    entry("src", Kind::Dir),
                    entry(".env", Kind::File),
                    entry("logo.png", Kind::File),
                    entry("archive.zip", Kind::File),
                ],
            ),
            ("projects/atlas/src", vec![entry("index.ts", Kind::File)]),
        ];

        agent.tree.replace(
            tree.into_iter()
                .map(|(path, entries)| (path.to_owned(), entries))
                .collect(),
        );
        agent
    }

    pub fn shared(self: &Rc<Self>) -> Shared {
        self.clone()
    }

    /// The next `cmd` answers with what `rule` returns, while it returns something.
    pub fn answer(&self, cmd: &str, rule: impl Fn(&Value) -> Option<Answer> + 'static) {
        self.rules
            .borrow_mut()
            .push((cmd.to_owned(), Box::new(rule)));
    }

    /// The next `cmd` waits until the returned sender fires.
    pub fn hold(&self, cmd: &str) -> oneshot::Sender<()> {
        let (sender, receiver) = oneshot::channel();

        self.held.borrow_mut().push((cmd.to_owned(), receiver));
        sender
    }

    pub fn asked(&self, cmd: &str) -> Vec<Value> {
        self.calls
            .borrow()
            .iter()
            .filter(|(asked, _)| asked == cmd)
            .map(|(_, params)| params.clone())
            .collect()
    }

    fn ruled(&self, cmd: &str, params: &Value) -> Option<Answer> {
        self.rules
            .borrow()
            .iter()
            .filter(|(asked, _)| asked == cmd)
            .find_map(|(_, rule)| rule(params))
    }

    fn reply(&self, cmd: &str, params: &Value, events: Option<EventSink>) -> Answer {
        if let Some(answer) = self.ruled(cmd, params) {
            return answer;
        }

        let path = params["path"].as_str().unwrap_or_default().to_owned();

        match cmd {
            "completions" => Ok(json!({
                "command": "", "path": "", "paths": [], "projects": [], "sub": [],
                "root": "/home/dev/projects",
            })),
            "fs.list" => match self.tree.borrow().get(&path) {
                Some(entries) => {
                    Ok(json!({ "entries": entries, "path": path, "truncated": false }))
                }
                None => Err(refused(
                    "not_found",
                    &format!("missing: {path}"),
                    Some("List it with fs.list."),
                )),
            },
            "fs.stat" => Ok(self.stat(&path, params["hash"].as_bool() == Some(true))),
            "fs.read" => Ok(self.read(&path, events)),
            "fs.write" => Ok(json!({ "path": path, "sha256": "b".repeat(64), "size_bytes": 12 })),
            "fs.rename" => Ok(json!({ "path": params["to"] })),
            "fs.mkdir" => Ok(json!({ "path": path })),
            "fs.remove" => Ok(json!({ "path": path, "removed": 1 })),
            other => Err(refused("unknown_command", other, None)),
        }
    }

    fn stat(&self, path: &str, hash: bool) -> Value {
        let name = name_of(path);
        let folder = self.tree.borrow().contains_key(path);
        let mut stat = Map::new();

        stat.insert(
            "kind".to_owned(),
            json!(if folder { "dir" } else { "file" }),
        );
        stat.insert("mode".to_owned(), json!("0644"));
        stat.insert("modified_at".to_owned(), json!("2026-09-01T10:00:00Z"));
        stat.insert("path".to_owned(), json!(path));
        stat.insert("size_bytes".to_owned(), json!(10));

        if !folder && !name.ends_with(".zip") {
            let media = match name.rsplit_once('.').map(|(_, ext)| ext) {
                Some("png") => "image/png",
                Some("svg") => "image/svg+xml",
                _ => "text/plain",
            };

            stat.insert("media_type".to_owned(), json!(media));
        }

        if hash {
            stat.insert("sha256".to_owned(), json!(self.on_server.borrow().clone()));
        }

        Value::Object(stat)
    }

    fn read(&self, path: &str, events: Option<EventSink>) -> Value {
        let text = self
            .texts
            .borrow()
            .get(path)
            .cloned()
            .unwrap_or_else(|| ENV.to_owned());
        let bytes = text.as_bytes();

        if let Some(mut events) = events {
            let mut fields = Map::new();

            fields.insert("bytes".to_owned(), json!(base64_of(bytes)));
            fields.insert("seq".to_owned(), json!(0));
            events(Event {
                id: 3,
                event: "file".to_owned(),
                fields,
            });
        }

        let media = if path.ends_with(".svg") {
            "image/svg+xml"
        } else {
            "text/plain"
        };

        json!({
            "chunks": 1,
            "media_type": media,
            "path": path,
            "sha256": fingerprint(bytes),
            "size_bytes": bytes.len(),
        })
    }

    pub fn add(&self, folder: &str, added: Entry) {
        let path = under(folder, &added.name);

        if added.kind == Kind::Dir {
            self.tree.borrow_mut().entry(path).or_default();
        }

        self.tree
            .borrow_mut()
            .entry(folder.to_owned())
            .or_default()
            .push(added);
    }
}

impl Remote for Agent {
    fn request(
        &self,
        _server: &str,
        cmd: &str,
        params: Value,
        events: Option<EventSink>,
    ) -> LocalBoxFuture<'static, Result<Value, CallError>> {
        self.calls
            .borrow_mut()
            .push((cmd.to_owned(), params.clone()));

        let held = {
            let mut held = self.held.borrow_mut();
            let at = held.iter().position(|(asked, _)| asked == cmd);

            at.map(|at| held.remove(at).1)
        };
        let answer = self.reply(cmd, &params, events);

        async move {
            if let Some(held) = held {
                let _ = held.await;
            }

            answer
        }
        .boxed_local()
    }
}
