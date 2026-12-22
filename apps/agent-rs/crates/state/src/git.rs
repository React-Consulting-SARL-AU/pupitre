use std::collections::BTreeMap;
use std::io::{self, Write};
use std::sync::{Arc, LazyLock, Mutex};

use contract::{
    BackupGitState, ErrorCode, FileChange, FileStage, ProjectBranches, ProjectDiff, ProjectGitStatus, ProjectPull, ProjectSync,
    ProjectWorkingTree,
};
use gocompat::context::Context as Channel;
use i18n::t;
use regex::Regex;
use sys::{Command, Output, file, user};

use crate::{Reader, Result, bad};

/// Past this nobody reads a patch line by line, and the app would freeze rendering it.
const PATCH_LIMIT: usize = 400_000;

const PROBLEM_LIMIT: usize = 160;
const SUBJECT_LIMIT: usize = 120;

/// Past this the remote is not answering, and the channel behind the fetch is waiting.
const FETCH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

static REPO_PATH_OK: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must(r"^[\w.\-/ +@#%,=()\[\]{}!~^&$:;]{1,300}$"));

static REPOSITORY_SCHEME: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must(r"^(?:[a-z][a-z0-9+.-]*://)?(?:[^@/]+@)?"));

/// git is stopped at the cap rather than read to its end.
#[derive(Clone, Default)]
struct Capped(Arc<Mutex<CappedBuffer>>);

#[derive(Default)]
struct CappedBuffer {
    bytes: Vec<u8>,
    limit: usize,
    cut: bool,
}

impl Write for Capped {
    fn write(&mut self, chunk: &[u8]) -> io::Result<usize> {
        let mut buffer = self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let room = buffer.limit - buffer.bytes.len();

        if chunk.len() <= room {
            buffer.bytes.extend_from_slice(chunk);

            return Ok(chunk.len());
        }

        buffer.bytes.extend_from_slice(&chunk[..room]);
        buffer.cut = true;

        Err(io::Error::other("output past its cap"))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Reader {
    fn git_command(&self, dir: &str, argv: &[&str]) -> Command {
        let owner = self.options.tmux.resolved().user;
        let mut full = vec!["git", "-C", dir];
        full.extend_from_slice(argv);

        Command { user: owner.clone(), dir: dir.to_string(), env: git_env(&owner), ..Command::new(&full) }
    }

    fn fetch_command(&self, dir: &str, argv: &[&str]) -> Command {
        Command { timeout: Some(FETCH_TIMEOUT), ..self.git_command(dir, argv) }
    }

    /// Unlogged: a 400 KB patch has nothing to do in /var/log/pupitre.log; the output stands even when git refused.
    fn git(&self, dir: &str, argv: &[&str]) -> (String, bool) {
        let (out, ok) = match self.ctx().sys().run(self.read_command(dir, argv)) {
            Ok(out) => (out, true),
            Err(error) => (error.output().cloned().unwrap_or_default(), false),
        };

        (out.stdout.trim_end_matches('\n').to_string(), ok)
    }

    /// Bounded by the reader's own timeout, not the half hour a clone or a pull may take.
    fn read_command(&self, dir: &str, argv: &[&str]) -> Command {
        Command { timeout: Some(self.options.git_timeout.unsigned_abs()), ..self.git_command(dir, argv) }
    }

    fn git_capped(&self, dir: &str, limit: usize, argv: &[&str]) -> (String, bool) {
        let capped = Capped(Arc::new(Mutex::new(CappedBuffer { limit, ..CappedBuffer::default() })));
        let command = Command { output: Some(Box::new(capped.clone())), ..self.read_command(dir, argv) };

        let _ = self.ctx().sys().run(command);

        let buffer = capped.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());

        (gocompat::utf8::lossy(&buffer.bytes).into_owned(), buffer.cut)
    }

    fn git_write(&self, dir: &str, argv: &[&str]) -> std::result::Result<Output, Output> {
        sys::exec(self.ctx(), self.git_command(dir, argv)).map_err(|error| error.output().cloned().unwrap_or_default())
    }

    fn repo(&self, name: &str) -> Result<(registry::Project, String)> {
        let project = self.project(name)?;
        let root = project.root_path(&self.projects_root());

        Ok((project, root))
    }

    /// Projects often share one repository, and only git knows where its root really is.
    fn top(&self, name: &str) -> Result<(registry::Project, String)> {
        let (project, root) = self.repo(name)?;

        let Some((physical, cdup)) = self.toplevel(&root).filter(|(physical, _)| !physical.is_empty()) else {
            return Ok((project, String::new()));
        };

        if cdup.is_empty() {
            return Ok((project, root));
        }

        let top = registry::under(&self.projects_root(), &format!("{}/{cdup}", project.dir));
        if top.is_empty() {
            return Ok((project, String::new()));
        }

        // Physical and declared paths are never compared: git itself confirms the kept name leads to the same root.
        match self.toplevel(&top) {
            Some((confirmed, _)) if confirmed == physical => Ok((project, top)),
            _ => Ok((project, String::new())),
        }
    }

    /// cdup, unlike git's physical toplevel, lets the root be named without leaving the projects root.
    fn toplevel(&self, dir: &str) -> Option<(String, String)> {
        let (out, ok) = self.git(dir, &["rev-parse", "--show-toplevel", "--show-cdup"]);
        if !ok {
            return None;
        }

        let (top, cdup) = out.split_once('\n').unwrap_or((&out, ""));

        Some((top.trim().to_string(), cdup.trim().to_string()))
    }

    pub fn branches(&self, name: &str) -> Result<ProjectBranches> {
        let mut branches = ProjectBranches { local: Some(Vec::new()), remote: Some(Vec::new()), ..ProjectBranches::default() };

        let (_, top) = self.top(name)?;
        if top.is_empty() {
            return Ok(branches);
        }

        branches.repo = true;
        branches.current = self.git(&top, &["rev-parse", "--abbrev-ref", "HEAD"]).0;
        branches.dirty = self.dirty(&top);
        branches.local = Some(self.refs(&top, "refs/heads", ""));
        branches.remote = Some(self.refs(&top, "refs/remotes/origin", "origin/"));
        branches.root = top;

        Ok(branches)
    }

    /// refs/remotes/origin/HEAD shortens to "origin", which is not a branch.
    fn refs(&self, top: &str, namespace: &str, prefix: &str) -> Vec<String> {
        let (out, ok) = self.git(top, &["for-each-ref", "--format=%(refname:short)", namespace]);
        if !ok {
            return Vec::new();
        }

        out.split('\n')
            .map(|line| {
                let line = line.trim();
                line.strip_prefix(prefix).unwrap_or(line)
            })
            .filter(|name| !name.is_empty() && *name != "origin" && *name != "HEAD")
            .map(str::to_string)
            .collect()
    }

    pub fn checkout(&self, name: &str, branch: &str) -> Result<String> {
        if !registry::BRANCH.is_match(branch) {
            return Err(bad(t!("state.branch.invalid", branch), t!("state.branch.invalid.fix")));
        }

        let (_, top) = self.top(name)?;
        if top.is_empty() {
            return Err(not_a_repo(name));
        }

        // git would refuse too, less clearly: a switch never carries uncommitted work away.
        if self.dirty(&top) {
            return Err(bad(t!("state.tree.dirty", name), t!("state.tree.dirty.fix")));
        }

        let _ = sys::exec(self.ctx(), self.fetch_command(&top, &["fetch", "--quiet", "origin"]));

        // A branch known nowhere is created from HEAD: the app's branch form names one on purpose.
        let tracked = format!("origin/{branch}");
        let argv: Vec<&str> = if self.has_ref(&top, &format!("refs/heads/{branch}")) {
            vec!["checkout", "--quiet", branch]
        } else if self.has_ref(&top, &format!("refs/remotes/origin/{branch}")) {
            vec!["checkout", "--quiet", "-b", branch, "--track", &tracked]
        } else {
            vec!["checkout", "--quiet", "-b", branch]
        };

        if self.git_write(&top, &argv).is_err() {
            return Err(protocol::Error::new(ErrorCode::Internal, t!("state.checkout.failed", name, branch))
                .with_fix(t!("state.git.read.fix", &top))
                .into());
        }

        Ok(self.git(&top, &["rev-parse", "--abbrev-ref", "HEAD"]).0)
    }

    pub fn git_status(&self, name: &str) -> Result<ProjectGitStatus> {
        let mut status = ProjectGitStatus::default();

        let (_, top) = self.top(name)?;
        if top.is_empty() {
            return Ok(status);
        }

        status.repo = true;
        status.root = top.clone();
        status.problem = self.fetch(&top);
        status.current = self.git(&top, &["rev-parse", "--abbrev-ref", "HEAD"]).0;
        status.upstream = self.git(&top, &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"]).0;

        if !status.upstream.is_empty() {
            let upstream = status.upstream.clone();
            status.behind = self.count(&top, &format!("HEAD..{upstream}"));
            status.ahead = self.count(&top, &format!("{upstream}..HEAD"));
            status.last = number(&self.line(&top, &["log", "-1", "--format=%ct", &upstream]));
            status.subject = cut(&self.line(&top, &["log", "-1", "--format=%s", &upstream]), SUBJECT_LIMIT);
        }

        status.dirty = self.dirty(&top);
        // Untracked files count for the badge, not for dirty: they never block a fast-forward.
        status.changed = self.porcelain(&top, "--untracked-files=all").len() as i64;

        Ok(status)
    }

    /// Never fetches: a backup reads the machine, not the network.
    pub fn held(&self, name: &str) -> Option<BackupGitState> {
        let (project, top) = self.top(name).ok()?;
        if top.is_empty() {
            return None;
        }

        Some(BackupGitState {
            repo: project.contract(&self.projects_root()).repo,
            branch: self.git(&top, &["rev-parse", "--abbrev-ref", "HEAD"]).0,
            dirty: self.porcelain(&top, "--untracked-files=all").len() as i64,
            ahead: number(&self.line(&top, &["rev-list", "--count", "HEAD", "--not", "--remotes"])),
        })
    }

    fn fetch(&self, top: &str) -> String {
        let Err(error) = sys::exec(self.ctx(), self.fetch_command(top, &["fetch", "--quiet", "--prune"])) else {
            return String::new();
        };

        let stderr = error.output().map(|out| out.stderr.clone()).unwrap_or_default();
        let mut problem = stderr.replace('\n', " ").trim().to_string();
        if problem.is_empty() {
            problem = t!("state.remote.unreachable");
        }

        cut(&problem, PROBLEM_LIMIT)
    }

    pub fn working_tree(&self, name: &str) -> Result<ProjectWorkingTree> {
        let mut tree = ProjectWorkingTree { files: Some(Vec::new()), ..ProjectWorkingTree::default() };

        let (_, top) = self.top(name)?;
        if top.is_empty() {
            return Ok(tree);
        }

        tree.repo = true;
        tree.root = top.clone();
        tree.branch = self.git(&top, &["rev-parse", "--abbrev-ref", "HEAD"]).0;
        tree.upstream = self.git(&top, &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"]).0;

        if !tree.upstream.is_empty() {
            tree.ahead = self.count(&top, &format!("{}..HEAD", tree.upstream));
            tree.behind = self.count(&top, &format!("HEAD..{}", tree.upstream));
        }

        let mut files = BTreeMap::new();

        for line in self.porcelain(&top, "--untracked-files=all") {
            let change = parse_status_line(&line);
            if !change.path.is_empty() {
                files.insert(change.path.clone(), change);
            }
        }

        self.count_lines(&top, &mut files);

        tree.files = Some(ordered(files));

        Ok(tree)
    }

    fn count_lines(&self, top: &str, files: &mut BTreeMap<String, FileChange>) {
        for numstat in [&["diff", "--numstat"][..], &["diff", "--cached", "--numstat"][..]] {
            let (out, ok) = self.git(top, numstat);
            if !ok {
                continue;
            }

            for line in out.split('\n') {
                apply_numstat(files, line);
            }
        }

        // An untracked file has no HEAD version; --no-index against /dev/null gives it comparable numbers.
        for (path, change) in files.iter_mut() {
            if change.stage != FileStage::Untracked {
                continue;
            }

            let (out, _) = self.git(top, &["diff", "--numstat", "--no-index", "--", "/dev/null", &format!("./{path}")]);

            match out.split_once('\t') {
                None => {}
                Some(("-", _)) => change.binary = true,
                Some((added, _)) => change.added = number(added),
            }
        }
    }

    pub fn diff(&self, name: &str, path: &str) -> Result<ProjectDiff> {
        let mut diff = ProjectDiff { path: path.to_string(), ..ProjectDiff::default() };

        if !valid_repo_path(path) {
            diff.problem = t!("state.diff.path.refused");

            return Ok(diff);
        }

        let (_, top) = self.top(name)?;
        if top.is_empty() {
            diff.problem = t!("state.repo.root.missing");

            return Ok(diff);
        }

        let relative = format!("./{path}");
        let mut argv = vec!["diff", "--no-color", "--unified=3", "HEAD", "--", &relative];
        if !self.git(&top, &["ls-files", "--error-unmatch", "--", path]).1 {
            // git diff --no-index exits 1 when the files differ, the normal case here: only the output matters.
            argv = vec!["diff", "--no-color", "--no-index", "--", "/dev/null", &relative];
        }

        let (patch, cut) = self.git_capped(&top, PATCH_LIMIT, &argv);

        if binary_patch(&patch) {
            diff.binary = true;

            return Ok(diff);
        }

        diff.patch = patch;

        if cut {
            diff.problem = t!("state.diff.truncated");
        }

        Ok(diff)
    }

    pub fn pull(&self, name: &str) -> Result<ProjectPull> {
        self.with_install_lock(|| self.pull_of(name))
    }

    fn pull_of(&self, name: &str) -> Result<ProjectPull> {
        let (project, root) = self.repo(name)?;
        let pulled = self.pull_into(&project, &root)?;

        Ok(ProjectPull { pulled, state: self.one(name)?.state })
    }

    pub fn sync(&self, channel: &Channel, name: &str, emit: &mut dyn FnMut(&str)) -> Result<ProjectSync> {
        self.with_install_lock(|| {
            let pulled = self.pull_of(name)?;
            let installed = self.install_unlocked(channel, name, "", emit)?;
            let current = self.one(name)?;

            Ok(ProjectSync { pulled: pulled.pulled, installed: !installed.is_empty(), state: current.state })
        })
    }

    fn pull_into(&self, project: &registry::Project, root: &str) -> Result<bool> {
        let ctx = self.ctx();

        if !ctx.sys().exists(&format!("{root}/.git")).unwrap_or(false) {
            if project.repo.is_empty() || project.repo == "-" {
                return Ok(false);
            }

            let owner = &self.options.tmux.user;
            file::ensure_owned(ctx, root, owner, owner, 0o755)?;

            let mut argv = vec!["clone", "--recurse-submodules"];
            if !project.branch.is_empty() {
                argv.extend(["--branch", &project.branch]);
            }

            argv.extend(["--", &project.repo, root]);

            if let Err(out) = self.git_write(&self.projects_root(), &argv) {
                return Err(protocol::Error::new(ErrorCode::Internal, t!("state.project.clone.failed", &project.name, &project.repo))
                    .with_fix(clone_fix(&out))
                    .into());
            }

            self.pin(project)?;

            return Ok(true);
        }

        if let Some(held) = self.other_repository(project, root) {
            return Err(bad(t!("state.project.repo.other", &project.name, held), t!("state.project.repo.other.fix", root, &project.repo)));
        }

        if let Err(out) = self.git_write(root, &["pull", "--rebase", "--autostash"]) {
            return Err(protocol::Error::new(ErrorCode::Internal, t!("state.pull.failed", &project.name, root))
                .with_fix(pull_fix(&out, root))
                .into());
        }

        Ok(true)
    }

    /// A moved repository keeps its clone, its branches and its uncommitted work: only origin follows.
    pub(crate) fn point_origin(&self, project: &registry::Project) -> Result<()> {
        let root = project.root_path(&self.projects_root());
        if !self.ctx().sys().exists(&format!("{root}/.git")).unwrap_or(false) {
            return Ok(());
        }

        let verb = if self.git(&root, &["remote", "get-url", "origin"]).1 { "set-url" } else { "add" };

        self.git_write(&root, &["remote", verb, "origin", &project.repo]).map(|_| ()).map_err(|out| last_said(&out).into())
    }

    /// A clone and its worktrees know each other by absolute path, those inside the folder as those beside it.
    pub(crate) fn repair_worktrees(&self, from: &registry::Project, to: &registry::Project) -> Result<()> {
        let projects = self.projects_root();
        let root = to.root_path(&projects);

        let linked = self.ctx().sys().stat(&format!("{root}/.git")).is_ok();
        if linked {
            return self.git_write(&root, &["worktree", "repair"]).map(|_| ()).map_err(|out| last_said(&out).into());
        }

        if !self.ctx().sys().exists(&format!("{root}/.git/worktrees")).unwrap_or(false) {
            return Ok(());
        }

        let old = from.root_path(&projects);
        let (listed, _) = self.git(&root, &["worktree", "list", "--porcelain"]);

        let trees: Vec<String> = listed
            .lines()
            .filter_map(|line| line.strip_prefix("worktree "))
            .map(|path| match path.strip_prefix(&old) {
                Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("{root}{rest}"),
                _ => path.to_string(),
            })
            .filter(|path| *path != root && self.ctx().sys().exists(&format!("{path}/.git")).unwrap_or(false))
            .collect();

        if trees.is_empty() {
            return Ok(());
        }

        let mut argv = vec!["worktree", "repair"];
        argv.extend(trees.iter().map(String::as_str));

        self.git_write(&root, &argv).map(|_| ()).map_err(|out| last_said(&out).into())
    }

    /// A folder kept from an earlier project may hold a clone of something else.
    pub(crate) fn other_repository(&self, project: &registry::Project, root: &str) -> Option<String> {
        if project.repo.is_empty() || project.repo == "-" {
            return None;
        }

        let (held, ok) = self.git(root, &["remote", "get-url", "origin"]);
        let held = held.trim();
        if !ok || held.is_empty() {
            return None;
        }

        (!same_repository(held, &project.repo)).then(|| held.to_string())
    }

    fn dirty(&self, top: &str) -> bool {
        !self.porcelain(top, "--untracked-files=no").is_empty()
    }

    fn porcelain(&self, top: &str, untracked: &str) -> Vec<String> {
        let (out, ok) = self.git(top, &["status", "--porcelain=v1", untracked]);
        if !ok {
            return Vec::new();
        }

        out.split('\n').filter(|line| !line.trim().is_empty()).map(str::to_string).collect()
    }

    fn has_ref(&self, top: &str, reference: &str) -> bool {
        self.git(top, &["show-ref", "--verify", "--quiet", reference]).1
    }

    fn count(&self, top: &str, span: &str) -> i64 {
        number(&self.line(top, &["rev-list", "--count", span]))
    }

    fn line(&self, top: &str, argv: &[&str]) -> String {
        let (out, ok) = self.git(top, argv);
        if !ok {
            return String::new();
        }

        out.split('\n').next().unwrap_or_default().trim().to_string()
    }
}

/// Scheme, account, host case, trailing slash and .git suffix are ways to write the same repository twice.
pub fn same_repository(a: &str, b: &str) -> bool {
    repository_key(a) == repository_key(b)
}

fn repository_key(address: &str) -> String {
    let address = REPOSITORY_SCHEME.replace_all(address.trim(), "").replacen(':', "/", 1);
    let address = address.strip_suffix('/').unwrap_or(&address);
    let address = address.strip_suffix(".git").unwrap_or(address);

    match address.split_once('/') {
        Some((host, path)) => format!("{}/{path}", host.to_lowercase()),
        None => address.to_lowercase(),
    }
}

/// A trickling remote holds the channel like a silent one: connection and transfer are bounded, through env not argv.
pub(crate) fn git_env(owner: &str) -> Vec<String> {
    [
        format!("HOME={}", user::home(owner)).as_str(),
        "LC_ALL=C",
        // A remote asking for a password would hang the protocol call for ever.
        "GIT_TERMINAL_PROMPT=0",
        "GIT_SSH_COMMAND=ssh -o BatchMode=yes -o ConnectTimeout=10",
        "GIT_OPTIONAL_LOCKS=0",
        "GIT_CONFIG_COUNT=2",
        "GIT_CONFIG_KEY_0=http.lowSpeedLimit",
        "GIT_CONFIG_VALUE_0=1000",
        "GIT_CONFIG_KEY_1=http.lowSpeedTime",
        "GIT_CONFIG_VALUE_1=30",
    ]
    .map(str::to_string)
    .to_vec()
}

/// The SSH hint only stands when git said nothing at all.
pub(crate) fn clone_fix(out: &Output) -> String {
    let said = last_said(out);
    if !said.is_empty() {
        return t!("state.git.said", said);
    }

    t!("state.repo.unreadable.fix")
}

fn pull_fix(out: &Output, root: &str) -> String {
    let said = last_said(out);
    if !said.is_empty() {
        return t!("state.git.said", said);
    }

    t!("state.git.read.fix", root)
}

fn last_said(out: &Output) -> String {
    let stderr = out.stderr.trim();

    cut(stderr.rsplit('\n').next().unwrap_or_default().trim(), PROBLEM_LIMIT)
}

/// git status quotes a path with unusual characters; the counts come back under the unquoted name.
fn parse_status_line(line: &str) -> FileChange {
    if line.len() < 4 || !line.is_char_boundary(2) || !line.is_char_boundary(3) {
        return FileChange::default();
    }

    let code = &line[..2];
    let target = &line[3..];
    let mut change = FileChange { code: code.to_string(), stage: stage_of(code), ..FileChange::default() };

    if let Some((from, to)) = target.split_once(" -> ") {
        change.path = unquote(to);
        change.from = unquote(from);

        return change;
    }

    change.path = unquote(target);

    change
}

/// A file changed in both index and working tree shows as staged, since that is what a commit would take.
fn stage_of(code: &str) -> FileStage {
    let first = code.as_bytes()[0];

    if code == "??" {
        return FileStage::Untracked;
    }

    if first != b' ' && first != b'?' {
        return FileStage::Staged;
    }

    FileStage::Unstaged
}

fn apply_numstat(files: &mut BTreeMap<String, FileChange>, line: &str) {
    let columns: Vec<&str> = line.trim().splitn(3, '\t').collect();
    if columns.len() < 3 {
        return;
    }

    let Some(change) = files.get_mut(&unquote(columns[2])) else {
        return;
    };

    if columns[0] == "-" {
        change.binary = true;
        change.added = 0;
        change.removed = 0;

        return;
    }

    if change.binary {
        return;
    }

    change.added += number(columns[0]);
    change.removed += number(columns[1]);
}

fn ordered(files: BTreeMap<String, FileChange>) -> Vec<FileChange> {
    let rank = |stage: FileStage| match stage {
        FileStage::Staged => 0,
        FileStage::Unstaged => 1,
        FileStage::Untracked => 2,
    };

    let mut changes: Vec<FileChange> = files.into_values().collect();
    changes.sort_by(|a, b| rank(a.stage).cmp(&rank(b.stage)).then_with(|| a.path.cmp(&b.path)));

    changes
}

fn binary_patch(patch: &str) -> bool {
    patch.split('\n').any(|line| line == "GIT binary patch" || (line.starts_with("Binary files ") && line.ends_with(" differ")))
}

/// The path came from a list we produced, but it left the machine, so it is re-checked, never trusted.
fn valid_repo_path(path: &str) -> bool {
    REPO_PATH_OK.is_match(path) && !path.contains("..") && !path.starts_with('/') && !path.contains('"')
}

fn unquote(path: &str) -> String {
    if path.len() < 2 || !path.starts_with('"') || !path.ends_with('"') {
        if path == "\"" {
            return String::new();
        }

        return path.to_string();
    }

    go_unquote(&path[1..path.len() - 1]).unwrap_or_else(|| path.trim_matches('"').to_string())
}

/// strconv.Unquote of a double-quoted string's body: git writes octal bytes for what is not plain ASCII.
fn go_unquote(body: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(body.len());
    let mut chars = body.chars();

    while let Some(character) = chars.next() {
        match character {
            '"' | '\n' => return None,
            '\\' => match chars.next()? {
                'a' => bytes.push(7),
                'b' => bytes.push(8),
                'f' => bytes.push(12),
                'n' => bytes.push(b'\n'),
                'r' => bytes.push(b'\r'),
                't' => bytes.push(b'\t'),
                'v' => bytes.push(11),
                '\\' => bytes.push(b'\\'),
                '"' => bytes.push(b'"'),
                digit @ '0'..='7' => {
                    let mut value = digit.to_digit(8)?;
                    for _ in 0..2 {
                        value = value * 8 + chars.next()?.to_digit(8)?;
                    }

                    bytes.push(u8::try_from(value).ok()?);
                }
                'x' => {
                    let high = chars.next()?.to_digit(16)?;
                    let low = chars.next()?.to_digit(16)?;
                    bytes.push((high * 16 + low) as u8);
                }
                kind @ ('u' | 'U') => {
                    let width = if kind == 'u' { 4 } else { 8 };
                    let mut value = 0;
                    for _ in 0..width {
                        value = value * 16 + chars.next()?.to_digit(16)?;
                    }

                    let mut encoded = [0; 4];
                    bytes.extend_from_slice(char::from_u32(value)?.encode_utf8(&mut encoded).as_bytes());
                }
                _ => return None,
            },
            other => {
                let mut encoded = [0; 4];
                bytes.extend_from_slice(other.encode_utf8(&mut encoded).as_bytes());
            }
        }
    }

    Some(gocompat::utf8::lossy(&bytes).into_owned())
}

fn number(text: &str) -> i64 {
    text.trim().parse().unwrap_or(0)
}

/// Cut on a byte as Go does; a rune split in two is replaced when the text is encoded.
fn cut(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        return text.to_string();
    }

    gocompat::utf8::lossy(&text.as_bytes()[..limit]).into_owned()
}

fn not_a_repo(name: &str) -> modules::Error {
    protocol::Error::new(ErrorCode::ProjectNotFound, t!("state.project.notInGit", name)).with_fix(t!("state.project.sync.fix", name)).into()
}
