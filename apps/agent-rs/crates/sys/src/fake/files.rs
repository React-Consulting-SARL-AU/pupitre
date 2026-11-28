use time::OffsetDateTime;

use super::{FakeState, MODE_TYPE, base, errno, refused};
use crate::error::Sentinel;
use crate::real::path::{clean, dir, join};
use crate::{DEFAULT_MODE, Entry, Error, KEEP_MODE, NODE_DIR, NODE_FILE, NODE_LINK, NODE_SPECIAL, Node, Result};

const NET_TABLE: &str = "/proc/net/tcp";

fn not_exist(op: &str, path: &str) -> Error {
    refused(op, path, Sentinel::NotExist)
}

fn escapes(path: &str) -> Error {
    refused("openat", path, Sentinel::PathEscapes)
}

impl FakeState {
    pub fn read_file(&self, path: &str) -> Result<Vec<u8>> {
        match self.files.get(path) {
            Some(content) => Ok(content.clone()),
            None if path == NET_TABLE => Ok(self.net_table()),
            None => Err(not_exist("open", path)),
        }
    }

    pub fn read_tail(&self, path: &str, max: i64) -> Result<Vec<u8>> {
        let content = self.read_file(path)?;
        let from = content.len() as i64 - max;

        if from > 0 {
            return Ok(content[from as usize..].to_vec());
        }

        Ok(content)
    }

    /// A file shorter than offset was truncated, so it is read from its start.
    pub fn read_from(&self, path: &str, offset: i64) -> Result<Vec<u8>> {
        let content = self.read_file(path)?;
        let offset = if offset > content.len() as i64 { 0 } else { offset.max(0) };

        Ok(content[offset as usize..].to_vec())
    }

    /// Every port in `listen`, as the kernel lists a socket bound to the loopback.
    fn net_table(&self) -> Vec<u8> {
        let mut out = String::from("  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n");

        for (at, port) in self.listen.iter().enumerate() {
            out.push_str(&format!(
                "{at:4}: 0100007F:{port:04X} 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 {} 1 0000 100 0 0 10 0\n",
                10000 + at
            ));
        }

        out.into_bytes()
    }

    /// A link planted with ln is followed only while it stays under the root, as os.Root does.
    pub fn read_file_in(&self, root: &str, rel: &str) -> Result<Vec<u8>> {
        let path = inside(root, rel)?;
        let target = self.follow(root, &path)?;

        if self.modes.get(&target).is_some_and(|mode| mode & MODE_TYPE != 0) {
            return Err(refused("read", rel, Sentinel::NotRegular));
        }

        self.read_file(&target)
    }

    pub fn list_in(&self, root: &str, rel: &str) -> Result<Vec<Node>> {
        let path = inside(root, rel)?;

        Ok(self.read_dir(&path)?.into_iter().map(|entry| self.node(&entry.name, &join(&[&path, &entry.name]))).collect())
    }

    pub fn stat_in(&self, root: &str, rel: &str) -> Result<Node> {
        let path = inside(root, rel)?;

        if !self.links.contains_key(&path) && !self.known(&path) {
            return Err(not_exist("lstat", rel));
        }

        let mut node = self.node(base(&path), &path);
        if node.kind != NODE_LINK {
            return Ok(node);
        }

        let target = self.follow(root, &path)?;
        if !self.known(&target) {
            return Err(not_exist("stat", rel));
        }

        node.size_bytes = self.files.get(&target).map_or(0, Vec::len) as i64;
        node.modified_at = self.when(&target);
        node.mode = self.mode(&target) & !MODE_TYPE;

        Ok(node)
    }

    /// Written through a link that stays under the root: the target keeps its mode and owner, the link stays a link.
    pub fn write_file_in(&mut self, root: &str, rel: &str, owner: &str, data: &[u8]) -> Result<()> {
        let path = self.follow(root, &inside(root, rel)?)?;

        if !self.files.contains_key(&path) && !owner.is_empty() {
            self.owners.insert(path.clone(), format!("{owner}:{owner}"));
        }

        self.write_file(&path, data, self.mode(&path))?;
        self.times.insert(path, self.now);

        Ok(())
    }

    pub fn mkdir_in(&mut self, root: &str, rel: &str, owner: &str) -> Result<()> {
        let path = inside(root, rel)?;

        if self.files.contains_key(&path) {
            return Err(refused("mkdir", rel, Sentinel::Exist));
        }

        let mut created = Vec::new();
        let mut at = path.clone();

        while at != "/" && at != "." && !self.dirs.contains(&at) {
            let parent = dir(&at);
            created.push(at);
            at = parent;
        }

        self.mkdir_all(&path, 0o755)?;

        if !owner.is_empty() {
            for made in created {
                self.owners.insert(made, format!("{owner}:{owner}"));
            }
        }

        Ok(())
    }

    pub fn rename_in(&mut self, root: &str, from: &str, to: &str) -> Result<()> {
        let source = inside(root, from)?;
        let target = inside(root, to)?;

        if !self.links.contains_key(&source) && !self.known(&source) {
            return Err(not_exist("rename", from));
        }

        for known in self.tree(&source) {
            let moved = format!("{target}{}", &known[source.len()..]);
            self.rekey(&known, &moved);
        }

        self.mutate(format!("rename {source} -> {target}"));

        Ok(())
    }

    pub fn remove_in(&mut self, root: &str, rel: &str, recursive: bool) -> Result<()> {
        let path = inside(root, rel)?;

        if !recursive && self.has_child(&format!("{path}/")) {
            return Err(errno("remove", rel, libc::ENOTEMPTY));
        }

        for known in self.tree(&path) {
            self.forget(&known);
        }

        self.mutate(format!("remove {path}"));

        Ok(())
    }

    /// Replaces whatever stood at the name, a link included; the writer lays the content down.
    pub(super) fn prepare_create(&mut self, root: &str, rel: &str) -> Result<String> {
        let path = inside(root, rel)?;

        self.follow(root, &dir(&path))?;
        self.forget(&path);

        Ok(path)
    }

    fn follow(&self, root: &str, path: &str) -> Result<String> {
        let Some(target) = self.links.get(path) else {
            return Ok(path.to_string());
        };

        let target = if target.starts_with('/') { target.clone() } else { join(&[&dir(path), target]) };

        let base = root.trim_end_matches('/');
        if target != base && !target.starts_with(&format!("{base}/")) {
            return Err(escapes(path));
        }

        Ok(target)
    }

    fn node(&self, name: &str, path: &str) -> Node {
        let mut node = Node {
            name: name.to_string(),
            kind: NODE_FILE,
            size_bytes: self.files.get(path).map_or(0, Vec::len) as i64,
            modified_at: self.when(path),
            mode: self.mode(path) & !MODE_TYPE,
        };

        if self.links.contains_key(path) {
            node.kind = NODE_LINK;

            return node;
        }

        if !self.files.contains_key(path) && self.known(path) {
            node.kind = NODE_DIR;
        }

        if node.kind == NODE_FILE && self.modes.get(path).is_some_and(|mode| mode & MODE_TYPE != 0) {
            node.kind = NODE_SPECIAL;
        }

        node
    }

    fn mode(&self, path: &str) -> u32 {
        match self.modes.get(path) {
            Some(mode) => *mode,
            None if self.files.contains_key(path) => 0o644,
            None => 0o755,
        }
    }

    fn when(&self, path: &str) -> OffsetDateTime {
        self.times.get(path).copied().unwrap_or(self.now)
    }

    /// Deepest first, so a folder goes after what it held.
    fn tree(&self, path: &str) -> Vec<String> {
        let prefix = format!("{path}/");
        let mut found: Vec<String> = self
            .paths()
            .into_iter()
            .chain(self.links.keys().cloned())
            .filter(|known| known == path || known.starts_with(&prefix))
            .collect();

        found.sort_by_key(|known| std::cmp::Reverse(known.len()));

        found
    }

    fn rekey(&mut self, from: &str, to: &str) {
        if let Some(content) = self.files.get(from).cloned() {
            self.files.insert(to.to_string(), content);
        }

        if self.dirs.contains(from) {
            self.dirs.insert(to.to_string());
        }

        if let Some(target) = self.links.get(from).cloned() {
            self.links.insert(to.to_string(), target);
        }

        if let Some(mode) = self.modes.get(from).copied() {
            self.modes.insert(to.to_string(), mode);
        }

        if let Some(at) = self.times.get(from).copied() {
            self.times.insert(to.to_string(), at);
        }

        if let Some(owner) = self.owners.get(from).cloned() {
            self.owners.insert(to.to_string(), owner);
        }

        self.forget(from);
    }

    fn forget(&mut self, path: &str) {
        self.files.remove(path);
        self.dirs.remove(path);
        self.links.remove(path);
        self.modes.remove(path);
        self.times.remove(path);
        self.owners.remove(path);
    }

    pub fn append_file(&mut self, path: &str, data: &[u8], owner: &str) -> Result<()> {
        if !self.files.contains_key(path) {
            self.modes.insert(path.to_string(), 0o644);
            self.times.insert(path.to_string(), self.now);

            if !owner.is_empty() {
                self.owners.insert(path.to_string(), format!("{owner}:{owner}"));
            }
        }

        self.files.entry(path.to_string()).or_default().extend_from_slice(data);
        self.mutate(format!("append {path}"));

        Ok(())
    }

    pub fn stat(&self, path: &str) -> Result<(i64, OffsetDateTime)> {
        match self.files.get(path) {
            Some(content) if !self.links.contains_key(path) => Ok((content.len() as i64, self.when(path))),
            _ => Err(not_exist("stat", path)),
        }
    }

    /// The fake is a flat map of paths: a folder's entries are the names under its prefix, one level deep.
    pub fn read_dir(&self, path: &str) -> Result<Vec<Entry>> {
        let prefix = format!("{}/", path.trim_end_matches('/'));
        if !self.exists(path)? && !self.has_child(&prefix) {
            return Err(not_exist("open", path));
        }

        let mut entries: Vec<Entry> = Vec::new();

        for known in self.paths() {
            let Some(rest) = known.strip_prefix(&prefix) else {
                continue;
            };

            let (name, deeper) = match rest.split_once('/') {
                Some((name, _)) => (name, true),
                None => (rest, false),
            };

            if name.is_empty() || entries.iter().any(|entry| entry.name == name) {
                continue;
            }

            entries.push(Entry { name: name.to_string(), dir: deeper || self.dirs.contains(&format!("{prefix}{name}")) });
        }

        entries.sort_by(|a, b| a.name.cmp(&b.name));

        Ok(entries)
    }

    fn paths(&self) -> Vec<String> {
        self.files.keys().chain(self.dirs.iter()).cloned().collect()
    }

    fn has_child(&self, prefix: &str) -> bool {
        self.files.keys().chain(self.dirs.iter()).any(|path| path.starts_with(prefix))
    }

    /// KEEP_MODE leaves an existing file at its own mode and gives a new one the default.
    pub fn write_file(&mut self, path: &str, data: &[u8], mode: u32) -> Result<()> {
        let mode = match mode {
            KEEP_MODE if self.files.contains_key(path) => self.mode(path),
            KEEP_MODE => DEFAULT_MODE,
            mode => mode,
        };

        self.files.insert(path.to_string(), data.to_vec());
        self.modes.insert(path.to_string(), mode);
        self.times.entry(path.to_string()).or_insert(self.now);
        self.mutate(format!("write {path}"));

        Ok(())
    }

    pub fn remove(&mut self, path: &str) -> Result<()> {
        if self.files.remove(path).is_none() {
            return Ok(());
        }

        self.modes.remove(path);
        self.times.remove(path);
        self.mutate(format!("remove {path}"));

        Ok(())
    }

    pub fn exists(&self, path: &str) -> Result<bool> {
        Ok(self.files.contains_key(path) || self.dirs.contains(path))
    }

    pub fn chown(&mut self, path: &str, owner: &str, group: &str) -> Result<()> {
        if !self.known(path) {
            return Err(not_exist("chown", path));
        }

        self.owners.insert(path.to_string(), format!("{owner}:{group}"));
        self.mutate(format!("chown {path}"));

        Ok(())
    }

    /// A folder a seeded file lives in exists, even when no test declared it.
    pub(super) fn known(&self, path: &str) -> bool {
        self.files.contains_key(path) || self.dirs.contains(path) || self.has_child(&format!("{}/", path.trim_end_matches('/')))
    }

    pub fn mkdir_all(&mut self, path: &str, mode: u32) -> Result<()> {
        if self.dirs.contains(path) {
            return Ok(());
        }

        let mut at = path.to_string();
        while at != "/" && at != "." && !self.dirs.contains(&at) {
            let parent = dir(&at);
            self.dirs.insert(at);
            at = parent;
        }

        self.modes.insert(path.to_string(), mode);
        self.mutate(format!("mkdir {path}"));

        Ok(())
    }

    /// Unchowned paths belong to root, as everything the agent writes does.
    pub fn owner(&self, path: &str) -> Result<String> {
        if !self.known(path) {
            return Err(not_exist("lstat", path));
        }

        let owner = self.owners.get(path).and_then(|owner| owner.split(':').next()).unwrap_or_default();
        if owner.is_empty() {
            return Ok("root".to_string());
        }

        Ok(owner.to_string())
    }

    /// A stubborn process ignores SIGTERM, which is what force exists for.
    pub fn signal(&mut self, pid: i64, owner: &str, signal: i32) -> Result<()> {
        let Some(proc) = self.procs.get(&pid) else {
            return Err(errno("", "", libc::ESRCH));
        };

        if !owner.is_empty() && proc.user != owner {
            return Err(errno("", "", libc::EPERM));
        }

        if signal == 0 {
            return Ok(());
        }

        let name = match signal {
            libc::SIGTERM => "TERM".to_string(),
            libc::SIGKILL => "KILL".to_string(),
            libc::SIGHUP => "HUP".to_string(),
            libc::SIGINT => "INT".to_string(),
            other => other.to_string(),
        };

        self.signals.push(format!("{name} {pid}"));
        self.mutate(format!("signal {name} {pid}"));

        if signal == libc::SIGTERM && self.stubborn.contains(&pid) {
            return Ok(());
        }

        self.procs.remove(&pid);

        Ok(())
    }
}

/// Refuses as os.Root would: nothing is named from outside the root it belongs to.
fn inside(root: &str, rel: &str) -> Result<String> {
    let base = clean(root);
    let path = join(&[&base, rel]);

    if rel.starts_with('/') || (path != base && !path.starts_with(&format!("{}/", base.trim_end_matches('/')))) {
        return Err(escapes(rel));
    }

    Ok(path)
}
