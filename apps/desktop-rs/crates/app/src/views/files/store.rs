use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use contract::Event;
use contract::schema::{
    FsListResult, FsListResultEntriesItem as Entry, FsReadResult, FsReadResultMediaType as Media,
    FsStatResult, FsStatResultKind as Kind, FsWriteResult,
};
use gpui::{
    App, AppContext, Context, Entity, Global, Image, ImageFormat, SharedString, Subscription, Task,
};
use serde_json::{Value, json};

use crate::memory::{recall, remember};
use crate::views::files::bytes::{Receipt, base64_of, checked_bytes, text_of};
use crate::views::files::paths::{Sort, parent_of, under, within};
use crate::views::files::problem::Problem;
use crate::views::files::remote::{Shared, call, stat, work_root};
use crate::views::files::removals::{Gone, Removals};

pub const MEMORY_KEY: &str = "files";

#[derive(Debug)]
pub enum Listing {
    Idle,
    Reading {
        path: String,
    },
    Read {
        path: String,
        entries: Rc<Vec<Entry>>,
        truncated: bool,
    },
    Failed {
        path: String,
        problem: Problem,
    },
}

impl Listing {
    pub fn path(&self) -> Option<&str> {
        match self {
            Self::Idle => None,
            Self::Reading { path } | Self::Read { path, .. } | Self::Failed { path, .. } => {
                Some(path)
            }
        }
    }
}

#[derive(Debug)]
pub enum Preview {
    Idle,
    Reading {
        path: String,
    },
    Text {
        path: String,
        stat: FsStatResult,
        text: SharedString,
        sha256: String,
    },
    Image {
        path: String,
        stat: FsStatResult,
        image: Arc<Image>,
    },
    /// No problem when the media type alone ruled the file out, before any read.
    Unreadable {
        path: String,
        stat: FsStatResult,
        problem: Option<Problem>,
    },
    Failed {
        path: String,
        problem: Problem,
    },
}

impl Preview {
    pub fn path(&self) -> Option<&str> {
        match self {
            Self::Idle => None,
            Self::Reading { path }
            | Self::Text { path, .. }
            | Self::Image { path, .. }
            | Self::Unreadable { path, .. }
            | Self::Failed { path, .. } => Some(path),
        }
    }

    fn rename(&mut self, to: String) {
        match self {
            Self::Idle => {}
            Self::Reading { path }
            | Self::Text { path, .. }
            | Self::Image { path, .. }
            | Self::Unreadable { path, .. }
            | Self::Failed { path, .. } => *path = to,
        }
    }
}

#[derive(Debug)]
pub enum Write {
    Idle,
    Writing,
    Written {
        at: SystemTime,
    },
    /// The file changed since it was read, so the agent refused the write.
    Stale(Problem),
    Failed(Problem),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Rendered,
    Source,
}

/// A gesture held back by an edited buffer; `confirm_leave` runs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Leave {
    Browse(String),
    Back,
    Forward,
    Show(String),
    Close,
}

struct Parked {
    draft: Option<String>,
    listing: Listing,
    preview: Preview,
    view: View,
    write: Write,
}

/// Electron's `useFiles`: the folder on screen, the file beside it, and an edited buffer kept per server and root.
pub struct Files {
    remote: Shared,
    pub server: Option<String>,
    /// The server and absolute root last asked for, so a screen knows whether the browser shows its tree.
    pub asked: Option<(String, Option<String>)>,
    pub work_root: Option<String>,
    /// Relative to the agent's root.
    pub root: Option<String>,
    pub listing: Listing,
    pub preview: Preview,
    pub view: View,
    pub write: Write,
    /// None while the buffer still matches the file.
    pub draft: Option<String>,
    pub leaving: Option<Leave>,
    pub sort: Sort,
    pub hidden: bool,
    pub problem: Option<Problem>,
    /// The folders browsed before and after the one on screen, as back and forward walk them.
    behind: Vec<String>,
    ahead: Vec<String>,
    parked: HashMap<(String, String), Parked>,
    pub removals: Entity<Removals>,
    _removed: Subscription,
}

struct Held(Entity<Files>);

impl Global for Held {}

impl Files {
    pub fn new(remote: Shared, cx: &mut Context<Self>) -> Self {
        let removals = Removals::get(|_| remote.clone(), cx);
        let removed = cx.subscribe(&removals, |this, _, gone: &Gone, cx| this.gone(gone, cx));
        let kept = recall(cx, MEMORY_KEY);
        let sort = kept
            .as_ref()
            .and_then(|kept| kept["sort"].as_str())
            .and_then(Sort::parse)
            .unwrap_or(Sort::Name);
        let hidden = kept
            .as_ref()
            .and_then(|kept| kept["hidden"].as_bool())
            .unwrap_or(false);

        Self {
            remote,
            server: None,
            asked: None,
            work_root: None,
            root: None,
            listing: Listing::Idle,
            preview: Preview::Idle,
            view: View::Rendered,
            write: Write::Idle,
            draft: None,
            leaving: None,
            sort,
            hidden,
            problem: None,
            behind: Vec::new(),
            ahead: Vec::new(),
            parked: HashMap::new(),
            removals,
            _removed: removed,
        }
    }

    pub fn get(cx: &mut App, remote: impl FnOnce(&App) -> Shared) -> Entity<Self> {
        if let Some(held) = cx.try_global::<Held>() {
            return held.0.clone();
        }

        let remote = remote(cx);
        let files = cx.new(|cx| Self::new(remote, cx));

        cx.set_global(Held(files.clone()));
        files
    }

    fn clear(&mut self) {
        self.draft = None;
        self.leaving = None;
        self.listing = Listing::Idle;
        self.preview = Preview::Idle;
        self.problem = None;
        self.behind.clear();
        self.ahead.clear();
        self.view = View::Rendered;
        self.write = Write::Idle;
    }

    /// An edited buffer is parked per server and root, to be found again on return.
    fn leave(&mut self) {
        let (Some(server), Some(root), Some(_)) = (&self.server, &self.root, &self.draft) else {
            return;
        };

        let key = (server.clone(), root.clone());
        let write = match std::mem::replace(&mut self.write, Write::Idle) {
            Write::Writing => Write::Idle,
            other => other,
        };

        self.parked.insert(
            key,
            Parked {
                draft: self.draft.take(),
                listing: std::mem::replace(&mut self.listing, Listing::Idle),
                preview: std::mem::replace(&mut self.preview, Preview::Idle),
                view: self.view,
                write,
            },
        );
    }

    fn unpark(&mut self, server: &str, root: &str) {
        if let Some(kept) = self.parked.remove(&(server.to_owned(), root.to_owned())) {
            self.draft = kept.draft;
            self.listing = kept.listing;
            self.preview = kept.preview;
            self.view = kept.view;
            self.write = kept.write;
        }
    }

    /// No root binds the browser to the agent's root; a root outside the tree it opens is refused, never guessed.
    pub fn open(&mut self, server: String, absolute_root: Option<String>, cx: &mut Context<Self>) {
        self.asked = Some((server.clone(), absolute_root.clone()));

        if self.server.as_deref() != Some(server.as_str()) {
            self.leave();
            self.clear();
            self.server = Some(server.clone());
            self.work_root = None;
            self.root = None;
        }

        let known = self.work_root.clone();
        let remote = self.remote.clone();

        cx.spawn(async move |this, cx| {
            let named = match known {
                Some(known) => Ok(known),
                None => work_root(&remote, &server).await,
            };

            let _ = this.update(cx, |this, cx| match named {
                Ok(named) => this.opened(&server, named, absolute_root, cx),
                Err(error) if this.server.as_deref() == Some(server.as_str()) => {
                    this.listing = Listing::Failed {
                        path: String::new(),
                        problem: error.into(),
                    };
                    cx.notify();
                }
                Err(_) => {}
            });
        })
        .detach();

        cx.notify();
    }

    fn opened(
        &mut self,
        server: &str,
        named: String,
        absolute_root: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.server.as_deref() != Some(server) {
            return;
        }

        let root = match absolute_root {
            None => Some(String::new()),
            Some(absolute) => within(&named, &absolute),
        };

        self.work_root = Some(named);

        let Some(root) = root else {
            self.root = None;
            self.listing = Listing::Failed {
                path: String::new(),
                problem: Problem::Outside,
            };
            cx.notify();
            return;
        };

        if self.root.as_deref() != Some(root.as_str()) {
            self.leave();
            self.clear();
            self.unpark(server, &root);
            self.root = Some(root.clone());
        }

        if self.draft.is_some() {
            self.refresh(cx).detach();
        } else {
            self.browse(root, cx);
        }

        cx.notify();
    }

    fn guarded(&mut self, gesture: Leave, cx: &mut Context<Self>) -> bool {
        if self.draft.is_none() {
            return true;
        }

        self.leaving = Some(gesture);
        cx.notify();
        false
    }

    pub fn browse(&mut self, path: String, cx: &mut Context<Self>) {
        if !self.guarded(Leave::Browse(path.clone()), cx) {
            return;
        }

        if let Some(here) = self.listing.path().filter(|here| *here != path) {
            self.behind.push(here.to_owned());
            self.ahead.clear();
        }

        self.go(path, cx);
    }

    /// False when there is no folder behind, so the caller can walk its own history instead.
    pub fn back(&mut self, cx: &mut Context<Self>) -> bool {
        if self.behind.is_empty() {
            return false;
        }

        if self.guarded(Leave::Back, cx) {
            let path = self.behind.pop().unwrap_or_default();

            self.ahead.extend(self.listing.path().map(str::to_owned));
            self.go(path, cx);
        }

        true
    }

    pub fn forward(&mut self, cx: &mut Context<Self>) -> bool {
        if self.ahead.is_empty() {
            return false;
        }

        if self.guarded(Leave::Forward, cx) {
            let path = self.ahead.pop().unwrap_or_default();

            self.behind.extend(self.listing.path().map(str::to_owned));
            self.go(path, cx);
        }

        true
    }

    fn go(&mut self, path: String, cx: &mut Context<Self>) {
        self.listing = Listing::Reading { path: path.clone() };
        self.problem = None;
        self.list(path, cx).detach();
        cx.notify();
    }

    /// Lands only if the reader is still on this folder: a slow answer must not paint over another.
    fn list(&mut self, path: String, cx: &mut Context<Self>) -> Task<()> {
        let Some(server) = self.server.clone() else {
            return Task::ready(());
        };
        let remote = self.remote.clone();

        cx.spawn(async move |this, cx| {
            let answer: Result<FsListResult, _> =
                call(&remote, &server, "fs.list", json!({ "path": path })).await;

            let _ = this.update(cx, |this, cx| {
                if this.listing.path() != Some(path.as_str())
                    || this.server.as_deref() != Some(server.as_str())
                {
                    return;
                }

                this.listing = match answer {
                    Ok(read) => Listing::Read {
                        path,
                        entries: Rc::new(read.entries),
                        truncated: read.truncated,
                    },
                    Err(error) => Listing::Failed {
                        path,
                        problem: error.into(),
                    },
                };
                cx.notify();
            });
        })
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) -> Task<()> {
        match self.listing.path() {
            Some(path) => {
                let path = path.to_owned();
                self.list(path, cx)
            }
            None => Task::ready(()),
        }
    }

    fn shown(&self, path: &str) -> bool {
        self.preview.path() == Some(path)
    }

    pub fn show(&mut self, path: String, cx: &mut Context<Self>) {
        if !self.guarded(Leave::Show(path.clone()), cx) {
            return;
        }

        let Some(server) = self.server.clone() else {
            return;
        };

        self.draft = None;
        self.preview = Preview::Reading { path: path.clone() };
        self.view = View::Rendered;
        self.write = Write::Idle;
        cx.notify();

        let remote = self.remote.clone();

        cx.spawn(async move |this, cx| {
            let answer = stat(&remote, &server, &path, false).await;

            let _ = this.update(cx, |this, cx| this.stated(server, path, answer, cx));
        })
        .detach();
    }

    fn stated(
        &mut self,
        server: String,
        path: String,
        answer: Result<FsStatResult, agent_client::CallError>,
        cx: &mut Context<Self>,
    ) {
        if !self.shown(&path) {
            return;
        }

        match answer {
            Err(error) => {
                self.preview = Preview::Failed {
                    path,
                    problem: error.into(),
                };
            }
            Ok(stat) if stat.kind == Kind::Dir => {
                self.preview = Preview::Idle;
                self.browse(path, cx);
            }
            Ok(stat) if stat.media_type.is_none() => {
                self.preview = Preview::Unreadable {
                    path,
                    stat,
                    problem: None,
                };
            }
            Ok(stat) => self.read(server, path, stat, cx),
        }

        cx.notify();
    }

    fn read(&mut self, server: String, path: String, stat: FsStatResult, cx: &mut Context<Self>) {
        let remote = self.remote.clone();
        let chunks: Arc<Mutex<BTreeMap<u64, String>>> = Arc::default();
        let sink = chunks.clone();
        let events = Box::new(move |event: Event| {
            let seq = event.fields.get("seq").and_then(Value::as_u64);

            if let (Some(seq), Some(bytes)) = (seq, event.text("bytes")) {
                sink.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .insert(seq, bytes.to_owned());
            }
        });

        cx.spawn(async move |this, cx| {
            let answer = remote
                .request(&server, "fs.read", json!({ "path": path }), Some(events))
                .await
                .and_then(|value| {
                    serde_json::from_value::<FsReadResult>(value).map_err(|error| {
                        agent_client::CallError::Shape {
                            cmd: "fs.read".to_owned(),
                            detail: error.to_string(),
                        }
                    })
                });
            let chunks =
                std::mem::take(&mut *chunks.lock().unwrap_or_else(PoisonError::into_inner));

            let preview = {
                let path = path.clone();

                cx.background_executor()
                    .spawn(async move { arrived(path, stat, answer, &chunks) })
                    .await
            };

            let _ = this.update(cx, |this, cx| {
                if this.shown(&path) {
                    this.preview = preview;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        if self.draft.is_some() {
            self.leaving = Some(Leave::Close);
            cx.notify();
            return;
        }

        self.draft = None;
        self.leaving = None;
        self.preview = Preview::Idle;
        self.write = Write::Idle;
        cx.notify();
    }

    pub fn edit(&mut self, text: String, cx: &mut Context<Self>) {
        let Preview::Text { text: read, .. } = &self.preview else {
            return;
        };

        let draft = (read.as_ref() != text).then_some(text);

        if draft != self.draft {
            self.draft = draft;
            cx.notify();
        }
    }

    pub fn set_view(&mut self, view: View, cx: &mut Context<Self>) {
        self.view = view;
        cx.notify();
    }

    /// The read's digest rides the write, so the agent refuses if the file changed in between.
    pub fn save(&mut self, cx: &mut Context<Self>) {
        let (Preview::Text { path, sha256, .. }, Some(draft), Some(server)) =
            (&self.preview, &self.draft, &self.server)
        else {
            return;
        };

        if matches!(self.write, Write::Writing) {
            return;
        }

        let (path, read_sha, sent, server) =
            (path.clone(), sha256.clone(), draft.clone(), server.clone());
        let remote = self.remote.clone();
        let params = json!({
            "content": base64_of(sent.as_bytes()),
            "path": path,
            "sha256": read_sha,
        });

        self.write = Write::Writing;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let answer: Result<FsWriteResult, _> = call(&remote, &server, "fs.write", params).await;

            let error = match answer {
                Ok(written) => {
                    let _ = this.update(cx, |this, cx| this.saved(&path, sent, written, cx));
                    return;
                }
                Err(error) => error,
            };

            let on_server = stat(&remote, &server, &path, true).await;
            let changed = on_server.is_ok_and(|now| now.sha256.as_deref() != Some(&read_sha));

            let _ = this.update(cx, |this, cx| {
                if !matches!(&this.preview, Preview::Text { path: shown, .. } if *shown == path) {
                    return;
                }

                this.write = if changed {
                    Write::Stale(error.into())
                } else {
                    Write::Failed(error.into())
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn saved(&mut self, path: &str, sent: String, written: FsWriteResult, cx: &mut Context<Self>) {
        let Preview::Text {
            path: shown,
            stat,
            text,
            sha256,
        } = &mut self.preview
        else {
            return;
        };

        if shown != path {
            return;
        }

        if self.draft.as_deref() == Some(sent.as_str()) {
            self.draft = None;
        }

        *sha256 = written.sha256;
        stat.size_bytes = u64::from(written.size_bytes);
        *text = sent.into();
        self.write = Write::Written {
            at: SystemTime::now(),
        };
        cx.notify();
    }

    pub fn reread(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.preview.path().map(str::to_owned) else {
            return;
        };

        self.draft = None;
        self.leaving = None;
        self.show(path, cx);
    }

    pub fn confirm_leave(&mut self, cx: &mut Context<Self>) {
        let leaving = self.leaving.take();

        self.draft = None;
        self.write = Write::Idle;

        match leaving {
            Some(Leave::Browse(path)) => self.browse(path, cx),
            Some(Leave::Back) => {
                self.back(cx);
            }
            Some(Leave::Forward) => {
                self.forward(cx);
            }
            Some(Leave::Show(path)) => self.show(path, cx),
            Some(Leave::Close) => self.close(cx),
            None => {}
        }

        cx.notify();
    }

    pub fn stay(&mut self, cx: &mut Context<Self>) {
        self.leaving = None;
        cx.notify();
    }

    /// The refusal goes back to the field that asked, so it shows under it.
    pub fn rename(
        &mut self,
        path: String,
        name: &str,
        cx: &mut Context<Self>,
    ) -> Task<Option<Problem>> {
        let Some(server) = self.server.clone() else {
            return Task::ready(None);
        };
        let remote = self.remote.clone();
        let params = json!({ "path": path, "to": under(&parent_of(&path), name) });

        self.problem = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let answer: Result<Value, _> = call(&remote, &server, "fs.rename", params).await;

            let moved = match answer {
                Ok(moved) => moved["path"].as_str().unwrap_or_default().to_owned(),
                Err(error) => return Some(error.into()),
            };

            let reread = this
                .update(cx, |this, cx| {
                    if this.shown(&path) {
                        this.preview.rename(moved);
                    }

                    this.refresh(cx)
                })
                .ok()?;

            reread.await;
            None
        })
    }

    /// Handed to `Removals`, which outlives this folder, this page and this server.
    pub fn remove(&mut self, path: String, recursive: bool, cx: &mut Context<Self>) {
        let Some(server) = self.server.clone() else {
            return;
        };

        self.problem = None;
        self.removals.update(cx, |removals, cx| {
            removals.remove(&server, &path, recursive, cx);
        });
        cx.notify();
    }

    fn gone(&mut self, gone: &Gone, cx: &mut Context<Self>) {
        if self.server.as_ref() != Some(&gone.server) {
            return;
        }

        let below =
            |path: Option<&str>| path.is_some_and(|path| within(&gone.path, path).is_some());

        if below(self.preview.path()) {
            self.close(cx);
        }

        let parent = parent_of(&gone.path);

        if below(self.listing.path()) {
            self.browse(parent, cx);
        } else if self.listing.path() == Some(parent.as_str()) {
            self.refresh(cx).detach();
        }
    }

    pub fn make_folder(&mut self, name: &str, cx: &mut Context<Self>) -> Task<Option<Problem>> {
        self.make(name, false, cx)
    }

    pub fn make_file(&mut self, name: &str, cx: &mut Context<Self>) -> Task<Option<Problem>> {
        self.make(name, true, cx)
    }

    fn make(&mut self, name: &str, file: bool, cx: &mut Context<Self>) -> Task<Option<Problem>> {
        let (Some(folder), Some(server)) = (self.listing.path(), self.server.clone()) else {
            return Task::ready(None);
        };
        let path = under(folder, name);
        let remote = self.remote.clone();
        let (cmd, params) = if file {
            ("fs.write", json!({ "content": "", "path": path }))
        } else {
            ("fs.mkdir", json!({ "path": path }))
        };

        self.problem = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            if let Err(error) = call::<Value>(&remote, &server, cmd, params).await {
                return Some(error.into());
            }

            let reread = this.update(cx, |this, cx| this.refresh(cx)).ok()?;

            reread.await;

            if file {
                let _ = this.update(cx, |this, cx| {
                    if this.draft.is_none() {
                        this.show(path, cx);
                        this.view = View::Source;
                    }
                });
            }

            None
        })
    }

    pub fn set_sort(&mut self, sort: Sort, cx: &mut Context<Self>) {
        self.sort = sort;
        self.remember(cx);
    }

    pub fn set_hidden(&mut self, hidden: bool, cx: &mut Context<Self>) {
        self.hidden = hidden;
        self.remember(cx);
    }

    fn remember(&self, cx: &mut Context<Self>) {
        remember(
            cx,
            [(
                MEMORY_KEY,
                json!({ "hidden": self.hidden, "sort": self.sort.slug() }),
            )],
        );
        cx.notify();
    }

    pub fn dismiss(&mut self, cx: &mut Context<Self>) {
        self.problem = None;
        cx.notify();
    }
}

fn arrived(
    path: String,
    stat: FsStatResult,
    answer: Result<FsReadResult, agent_client::CallError>,
    chunks: &BTreeMap<u64, String>,
) -> Preview {
    let read = match answer {
        Ok(read) => read,
        Err(error) => {
            let problem = Problem::from(error);

            return if problem.bad_request() {
                Preview::Unreadable {
                    path,
                    stat,
                    problem: Some(problem),
                }
            } else {
                Preview::Failed { path, problem }
            };
        }
    };

    let receipt = Receipt {
        chunks: read.chunks,
        size_bytes: u64::from(read.size_bytes),
        sha256: &read.sha256,
    };

    let Some(bytes) = checked_bytes(chunks, &receipt) else {
        return Preview::Failed {
            path,
            problem: Problem::Broken,
        };
    };

    let format = match read.media_type {
        Media::TextPlain | Media::ImageSvgXml => {
            return Preview::Text {
                path,
                stat,
                text: text_of(&bytes).into(),
                sha256: read.sha256,
            };
        }
        Media::ImagePng => ImageFormat::Png,
        Media::ImageJpeg => ImageFormat::Jpeg,
        Media::ImageGif => ImageFormat::Gif,
        Media::ImageWebp => ImageFormat::Webp,
        Media::ImageAvif => {
            return Preview::Unreadable {
                path,
                stat,
                problem: None,
            };
        }
    };

    Preview::Image {
        path,
        stat,
        image: Arc::new(Image::from_bytes(format, bytes)),
    }
}
