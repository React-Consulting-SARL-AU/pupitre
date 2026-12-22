use std::io::Write;
use std::path::Path;
use std::sync::Mutex;

use contract::FileStage;
use gocompat::context::Context as Channel;
use sys::{Command, Entry, Node, Output, Sys};
use time::OffsetDateTime;

use super::*;

/// Isolates git from any system or global config, so a developer's ~/.gitconfig never changes a reading.
const GIT_ENV: [&str; 7] = [
    "GIT_AUTHOR_NAME=Pupitre",
    "GIT_AUTHOR_EMAIL=test@pupitre.studio",
    "GIT_COMMITTER_NAME=Pupitre",
    "GIT_COMMITTER_EMAIL=test@pupitre.studio",
    "GIT_CONFIG_NOSYSTEM=1",
    "GIT_CONFIG_GLOBAL=/dev/null",
    "LC_ALL=C",
];

/// The real machine minus the user switch: the tests run as whoever runs cargo test.
#[derive(Default)]
struct AsMe {
    commands: Option<Arc<Mutex<Vec<Command>>>>,
}

impl Sys for AsMe {
    fn run(&self, mut cmd: Command) -> sys::Result<Output> {
        if let Some(commands) = &self.commands {
            commands.lock().unwrap().push(Command { argv: cmd.argv.clone(), timeout: cmd.timeout, ..Command::default() });
        }

        cmd.user = String::new();
        cmd.env.push(format!("HOME={}", std::env::var("HOME").unwrap_or_default()));
        cmd.env.extend(GIT_ENV.iter().map(|pair| pair.to_string()));

        sys::Real.run(cmd)
    }

    fn stream(&self, mut cmd: Command, emit: &mut dyn FnMut(&str)) -> sys::Result<()> {
        cmd.user = String::new();
        cmd.env.extend(GIT_ENV.iter().map(|pair| pair.to_string()));

        sys::Real.stream(cmd, emit)
    }

    fn read_file(&self, path: &str) -> sys::Result<Vec<u8>> {
        sys::Real.read_file(path)
    }

    fn read_file_in(&self, root: &str, rel: &str) -> sys::Result<Vec<u8>> {
        sys::Real.read_file_in(root, rel)
    }

    fn list_in(&self, root: &str, rel: &str) -> sys::Result<Vec<Node>> {
        sys::Real.list_in(root, rel)
    }

    fn stat_in(&self, root: &str, rel: &str) -> sys::Result<Node> {
        sys::Real.stat_in(root, rel)
    }

    fn write_file_in(&self, root: &str, rel: &str, owner: &str, data: &[u8]) -> sys::Result<()> {
        sys::Real.write_file_in(root, rel, owner, data)
    }

    fn mkdir_in(&self, root: &str, rel: &str, _: &str) -> sys::Result<()> {
        sys::Real.mkdir_in(root, rel, "")
    }

    fn rename_in(&self, root: &str, from: &str, to: &str) -> sys::Result<()> {
        sys::Real.rename_in(root, from, to)
    }

    fn remove_in(&self, root: &str, rel: &str, recursive: bool) -> sys::Result<()> {
        sys::Real.remove_in(root, rel, recursive)
    }

    fn create_in(&self, root: &str, rel: &str, owner: &str) -> sys::Result<Box<dyn Write + Send>> {
        sys::Real.create_in(root, rel, owner)
    }

    fn read_dir(&self, path: &str) -> sys::Result<Vec<Entry>> {
        sys::Real.read_dir(path)
    }

    fn write_file(&self, path: &str, data: &[u8], mode: u32) -> sys::Result<()> {
        sys::Real.write_file(path, data, mode)
    }

    fn append_file(&self, path: &str, data: &[u8], owner: &str) -> sys::Result<()> {
        sys::Real.append_file(path, data, owner)
    }

    fn stat(&self, path: &str) -> sys::Result<(i64, OffsetDateTime)> {
        sys::Real.stat(path)
    }

    fn remove(&self, path: &str) -> sys::Result<()> {
        sys::Real.remove(path)
    }

    fn exists(&self, path: &str) -> sys::Result<bool> {
        sys::Real.exists(path)
    }

    fn chown(&self, _: &str, _: &str, _: &str) -> sys::Result<()> {
        Ok(())
    }

    fn owner(&self, path: &str) -> sys::Result<String> {
        sys::Real.owner(path)
    }

    fn mkdir_all(&self, path: &str, mode: u32) -> sys::Result<()> {
        sys::Real.mkdir_all(path, mode)
    }

    fn signal(&self, pid: i32, owner: &str, signal: i32) -> sys::Result<()> {
        sys::Real.signal(pid, owner, signal)
    }
}

struct FixtureRepo {
    _base: tempfile::TempDir,
    origin: String,
    projects: String,
    work: String,
    reader: Reader,
}

pub(super) fn join(dir: &str, name: &str) -> String {
    Path::new(dir).join(name).to_string_lossy().into_owned()
}

fn parent(path: &str) -> String {
    Path::new(path).parent().unwrap().to_string_lossy().into_owned()
}

fn run(dir: &str, argv: &[&str]) -> String {
    let out = std::process::Command::new(argv[0])
        .args(&argv[1..])
        .current_dir(dir)
        .envs(GIT_ENV.iter().map(|pair| pair.split_once('=').unwrap()))
        .output()
        .unwrap();

    assert!(out.status.success(), "{} in {dir}: {}", argv.join(" "), String::from_utf8_lossy(&out.stderr));

    String::from_utf8_lossy(&out.stdout).trim_end_matches('\n').to_string()
}

pub(super) fn write(path: &str, content: &str) {
    std::fs::create_dir_all(Path::new(path).parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

pub(super) fn temp_base() -> (tempfile::TempDir, String) {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap().to_string_lossy().into_owned();

    (temp, base)
}

fn reader_with(base: &str, projects: &str, sys: AsMe, git_timeout: Duration) -> Reader {
    Reader::new(Options {
        sys: Some(Arc::new(sys)),
        now: Some(modtest::clock(Duration::milliseconds(1))),
        registry: Some(Arc::new(Registry::new())),
        agent_version: "0.0.0-test".into(),
        paths: registry::Paths {
            conf: join(base, "projects.conf"),
            local: join(base, "projects.local.conf"),
            projects: projects.to_string(),
            ..registry::Paths::default()
        },
        tmux: tmux::Options { user: "root".into(), log_dir: join(base, "logs"), ..tmux::Options::default() },
        sleep: Some(quick()),
        git_timeout,
        ..Options::default()
    })
}

/// Remote one commit ahead, one unpushed commit, one tracked change and one untracked file.
fn git_fixture() -> FixtureRepo {
    let (temp, base) = temp_base();
    let origin = join(&base, "origin.git");
    let projects = join(&base, "projects");
    let work = join(&projects, "web");

    run(&base, &["git", "init", "--quiet", "--bare", "--initial-branch=main", &origin]);

    let seed = join(&base, "seed");
    run(&base, &["git", "clone", "--quiet", &origin, &seed]);
    write(&join(&seed, "README.md"), "flyleaf\n");
    write(&join(&seed, "src/app.ts"), "export const app = 1\n");
    run(&seed, &["git", "add", "-A"]);
    run(&seed, &["git", "commit", "--quiet", "-m", "premier jet"]);
    run(&seed, &["git", "push", "--quiet", "origin", "main"]);

    std::fs::create_dir_all(&projects).unwrap();
    run(&base, &["git", "clone", "--quiet", &origin, &work]);

    write(&join(&seed, "CHANGELOG.md"), "0.1.0\n");
    run(&seed, &["git", "add", "-A"]);
    run(&seed, &["git", "commit", "--quiet", "-m", "le journal des versions"]);
    run(&seed, &["git", "push", "--quiet", "origin", "main"]);

    write(&join(&work, "src/api.ts"), "export const api = 2\n");
    run(&work, &["git", "add", "-A"]);
    run(&work, &["git", "commit", "--quiet", "-m", "une route de plus"]);

    write(&join(&work, "src/app.ts"), "export const app = 42\nexport const extra = true\n");
    write(&join(&work, "notes.md"), "à trier\ndemain\n");

    write(
        &join(&base, "projects.conf"),
        &format!("web|web|{origin}|none|127.0.0.1|3000|web|sleep 1\nfresh|fresh|{origin}|none|127.0.0.1|3100|-|sleep 1\n"),
    );

    let reader = reader_with(&base, &projects, AsMe::default(), Duration::ZERO);

    FixtureRepo { _base: temp, origin, projects, work, reader }
}

impl FixtureRepo {
    fn publish(&self, branch: &str) {
        let seed = join(&parent(&self.origin), "seed");

        run(&seed, &["git", "checkout", "--quiet", "-b", branch]);
        run(&seed, &["git", "push", "--quiet", "-u", "origin", branch]);
        run(&seed, &["git", "checkout", "--quiet", "main"]);
    }

    fn bounded(&self, git_timeout: Duration) -> (Reader, Arc<Mutex<Vec<Command>>>) {
        let commands = Arc::new(Mutex::new(Vec::new()));
        let sys = AsMe { commands: Some(commands.clone()) };

        (reader_with(&parent(&self.projects), &self.projects, sys, git_timeout), commands)
    }
}

fn nothing(_: &str) {}

#[test]
fn git_status_tells_behind_ahead_and_dirty_apart() {
    let repo = git_fixture();

    let status = repo.reader.git_status("web").unwrap();

    assert!(status.repo && status.current == "main" && status.upstream == "origin/main", "unexpected head {status:?}");
    assert_eq!((status.behind, status.ahead), (1, 1));
    assert!(status.dirty, "a tracked file was changed: the repository is dirty");
    // One tracked change and one untracked file, where dirty only counts the tracked one.
    assert_eq!(status.changed, 2);
    assert!(status.subject == "le journal des versions" && status.last != 0, "the last commit read must be the upstream one: {status:?}");
    assert_eq!(status.problem, "", "a reachable remote leaves no problem");
}

#[test]
fn git_status_reports_an_unreachable_remote() {
    let repo = git_fixture();
    run(&repo.work, &["git", "remote", "set-url", "origin", &join(&repo.projects, "nowhere.git")]);

    let status = repo.reader.git_status("web").unwrap();

    assert!(!status.problem.is_empty(), "an unreachable remote must be reported in problem");
    assert!(!status.problem.contains('\n'), "problem is one line: {:?}", status.problem);
    assert!(status.repo && status.current == "main", "what git knows without the network is still read: {status:?}");
}

#[test]
fn diff_is_gits_own_patch_byte_for_byte() {
    let repo = git_fixture();

    let want = run(&repo.work, &["git", "diff", "--no-color", "--unified=3", "HEAD", "--", "./src/app.ts"]);

    let diff = repo.reader.diff("web", "src/app.ts").unwrap();

    assert_eq!(diff.patch.trim_end_matches('\n'), want, "the patch is git's own, uninterpreted");
    assert!(!diff.binary && diff.problem.is_empty(), "unexpected {diff:?}");
}

#[test]
fn diff_of_an_untracked_file_compares_against_nothing() {
    let repo = git_fixture();

    let diff = repo.reader.diff("web", "notes.md").unwrap();

    assert!(diff.patch.contains("+à trier") && diff.patch.contains("/dev/null"), "unexpected patch {:?}", diff.patch);
}

#[test]
fn diff_refuses_a_path_git_must_never_see() {
    let repo = git_fixture();

    for path in ["../etc/passwd", "/etc/passwd", r#"src/"app".ts"#] {
        let diff = repo.reader.diff("web", path).unwrap();

        assert!(!diff.problem.is_empty() && diff.patch.is_empty(), "{path:?} must be refused: {diff:?}");
    }
}

#[test]
fn working_tree_lists_every_stage_with_its_counts() {
    let repo = git_fixture();
    run(&repo.work, &["git", "add", "README.md"]);
    write(&join(&repo.work, "README.md"), "flyleaf\nune ligne de plus\n");
    run(&repo.work, &["git", "add", "README.md"]);

    let tree = repo.reader.working_tree("web").unwrap();

    assert!(tree.repo && tree.branch == "main" && tree.upstream == "origin/main", "unexpected head {tree:?}");

    let files = tree.files.unwrap();
    let stage = |path: &str| files.iter().find(|change| change.path == path).cloned().unwrap_or_default();

    let readme = stage("README.md");
    assert!(readme.stage == FileStage::Staged && readme.added == 1, "unexpected staged file {readme:?}");

    let app = stage("src/app.ts");
    assert!(app.stage == FileStage::Unstaged && app.added == 2 && app.removed == 1, "unexpected unstaged file {app:?}");

    let notes = stage("notes.md");
    assert!(notes.stage == FileStage::Untracked && notes.added == 2, "unexpected untracked file {notes:?}");

    assert!(files[0].stage == FileStage::Staged && files[files.len() - 1].stage == FileStage::Untracked, "staged first, untracked last");
}

#[test]
fn branches_lists_what_is_local_and_what_is_on_the_remote() {
    let repo = git_fixture();
    run(&repo.work, &["git", "branch", "feat/login"]);

    let branches = repo.reader.branches("web").unwrap();

    assert!(branches.repo && branches.current == "main" && branches.dirty, "unexpected {branches:?}");
    assert_eq!(branches.local.unwrap().join(","), "feat/login,main");
    assert_eq!(branches.remote.unwrap().join(","), "main");
}

#[test]
fn checkout_refuses_to_carry_uncommitted_work_away() {
    let repo = git_fixture();
    repo.publish("feat/login");

    assert!(repo.reader.checkout("web", "feat/login").is_err(), "a dirty repository must never be switched");

    run(&repo.work, &["git", "checkout", "--quiet", "--", "src/app.ts"]);
    std::fs::remove_file(join(&repo.work, "notes.md")).unwrap();

    assert_eq!(repo.reader.checkout("web", "feat/login").unwrap(), "feat/login");
    assert_eq!(run(&repo.work, &["git", "rev-parse", "--abbrev-ref", "HEAD"]), "feat/login");
    assert_eq!(
        run(&repo.work, &["git", "rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"]),
        "origin/feat/login",
        "a branch of the remote is tracked"
    );
}

#[test]
fn checkout_creates_a_branch_known_nowhere_from_head() {
    let repo = git_fixture();
    run(&repo.work, &["git", "checkout", "--quiet", "--", "src/app.ts"]);
    std::fs::remove_file(join(&repo.work, "notes.md")).unwrap();

    assert_eq!(repo.reader.checkout("web", "feat/new").unwrap(), "feat/new");
    assert_eq!(run(&repo.work, &["git", "rev-parse", "--abbrev-ref", "HEAD"]), "feat/new");
}

#[test]
fn checkout_refuses_a_branch_name_git_must_never_see() {
    let repo = git_fixture();

    assert!(repo.reader.checkout("web", "--orphan").is_err(), "an option must never pass for a branch name");
}

#[test]
fn sync_clones_what_is_missing_and_pulls_what_is_there() {
    let repo = git_fixture();

    let fresh = repo.reader.sync(&Channel::background(), "fresh", &mut nothing).unwrap();
    assert!(fresh.pulled && !fresh.installed, "a missing folder is cloned, and pkgmgr none installs nothing: {fresh:?}");
    assert!(Path::new(&join(&repo.projects, "fresh/.git")).exists(), "the repository must have been cloned");

    let web = repo.reader.sync(&Channel::background(), "web", &mut nothing).unwrap();
    assert!(web.pulled, "unexpected {web:?}");

    let after = repo.reader.git_status("web").unwrap();
    assert!(after.behind == 0 && after.ahead == 1, "the pull rebased the local commit onto the remote: {after:?}");
}

#[test]
fn pull_refuses_a_folder_that_holds_another_repository() {
    let repo = git_fixture();
    let base = parent(&repo.origin);
    let other = join(&base, "other.git");
    run(&base, &["git", "init", "--quiet", "--bare", "--initial-branch=main", &other]);

    write(&join(&base, "projects.conf"), &format!("web|web|{other}|none|127.0.0.1|3000|web|sleep 1\n"));

    let error = repo.reader.pull("web").expect_err("the folder holds origin.git, the row names other.git: the pull must refuse");
    let failure = error.downcast_ref::<protocol::Error>().expect("a protocol error");

    assert_eq!(failure.code, ErrorCode::BadRequest);
    assert!(
        failure.message.contains(&repo.origin) && failure.fix.contains(&other),
        "the refusal names what the folder holds and what the row expects: {:?} / {:?}",
        failure.message,
        failure.fix
    );
}

fn declared_on_the_clone(repo: &FixtureRepo) {
    write(&join(&parent(&repo.origin), "projects.conf"), "");

    let site = registry::Project { name: "site".into(), dir: "web".into(), repo: repo.origin.clone(), ..registry::Project::default() };
    let process = ProcessRequest {
        id: "web".into(),
        dir: registry::ROOT_DIR.into(),
        pkgmgr: "none".into(),
        host: "127.0.0.1".into(),
        port: 3000,
        cmd: "sleep 1".into(),
        ..ProcessRequest::default()
    };

    repo.reader.add(site, &[process]).unwrap();
}

#[test]
fn update_points_the_clone_at_the_moved_repository_and_keeps_its_work() {
    let repo = git_fixture();
    let base = parent(&repo.origin);
    let moved = join(&base, "moved.git");
    run(&base, &["git", "clone", "--quiet", "--bare", &repo.origin, &moved]);
    declared_on_the_clone(&repo);

    let updated = repo.reader.update("site", UpdatePatch { repo: Some(moved.clone()), ..UpdatePatch::default() }).unwrap();

    assert_eq!(updated.project.repo, moved);
    assert!(
        !updated.warnings.iter().any(|warning| warning.contains("origin")),
        "git changed origin without a word: {:?}",
        updated.warnings
    );
    assert_eq!(run(&repo.work, &["git", "remote", "get-url", "origin"]).trim(), moved, "the clone follows the moved repository");
    assert!(repo.reader.pull("site").unwrap().pulled, "the pull reads from the moved repository");
    assert!(Path::new(&join(&repo.work, "notes.md")).exists(), "the uncommitted work stays in the clone");
}

#[test]
fn update_moves_the_clone_with_its_work_and_its_worktrees() {
    let repo = git_fixture();
    declared_on_the_clone(&repo);
    let beside = join(&repo.projects, "web-hotfix");
    run(&repo.work, &["git", "worktree", "add", "--quiet", ".worktrees/feature", "-b", "feature"]);
    run(&repo.work, &["git", "worktree", "add", "--quiet", &beside, "-b", "hotfix"]);

    let moved = repo.reader.update("site", UpdatePatch { dir: Some("acme/web".into()), ..UpdatePatch::default() }).unwrap();

    let root = join(&repo.projects, "acme/web");
    assert!(!moved.warnings.iter().any(|warning| warning.contains("git")), "{:?}", moved.warnings);
    assert!(Path::new(&join(&root, "notes.md")).exists() && !Path::new(&repo.work).exists(), "the uncommitted work came along");
    assert!(repo.reader.pull("site").unwrap().pulled, "the clone still pulls");

    for tree in [join(&root, ".worktrees/feature"), beside] {
        run(&tree, &["git", "status", "--porcelain"]);
    }

    assert!(!run(&root, &["git", "worktree", "list", "--porcelain"]).contains("prunable"), "every worktree is found again");
}

#[test]
fn update_moves_a_project_that_is_itself_a_worktree() {
    let repo = git_fixture();
    write(&join(&parent(&repo.origin), "projects.conf"), "");
    let main = join(&repo.projects, "main");
    std::fs::rename(&repo.work, &main).unwrap();
    run(&main, &["git", "worktree", "add", "--quiet", &repo.work, "-b", "feature"]);
    declared_on_the_clone(&repo);

    repo.reader.update("site", UpdatePatch { dir: Some("acme/web".into()), ..UpdatePatch::default() }).unwrap();

    let listed = run(&main, &["git", "worktree", "list", "--porcelain"]);
    assert!(listed.contains("/acme/web") && !listed.contains("prunable"), "{listed}");
}

#[test]
fn update_gives_a_clone_without_origin_one() {
    let repo = git_fixture();
    let base = parent(&repo.origin);
    let moved = join(&base, "moved.git");
    run(&base, &["git", "clone", "--quiet", "--bare", &repo.origin, &moved]);
    run(&repo.work, &["git", "remote", "remove", "origin"]);
    declared_on_the_clone(&repo);

    repo.reader.update("site", UpdatePatch { repo: Some(moved.clone()), ..UpdatePatch::default() }).unwrap();

    assert_eq!(run(&repo.work, &["git", "remote", "get-url", "origin"]).trim(), moved);
}

#[test]
fn update_refuses_a_repository_git_must_never_see_before_writing() {
    let repo = git_fixture();
    declared_on_the_clone(&repo);

    for repository in ["", "--upload-pack=touch /tmp/owned", "https://example.org/a b.git"] {
        let refused = repo.reader.update("site", UpdatePatch { repo: Some(repository.into()), ..UpdatePatch::default() });

        assert_eq!(code(refused), ErrorCode::BadRequest, "{repository:?} must be refused");
    }

    assert_eq!(repo.reader.one("site").unwrap().repo, repo.origin, "nothing must have been written");
    assert_eq!(run(&repo.work, &["git", "remote", "get-url", "origin"]).trim(), repo.origin);
}

#[test]
fn pull_accepts_the_same_repository_written_otherwise() {
    let repo = git_fixture();

    write(&join(&parent(&repo.origin), "projects.conf"), &format!("web|web|file://{}/|none|127.0.0.1|3000|web|sleep 1\n", repo.origin));

    assert!(repo.reader.pull("web").unwrap().pulled);
}

#[test]
fn same_repository_folds_scheme_host_case_and_suffix() {
    for (a, b) in [
        ("https://github.com/ada/shop.git", "git@github.com:ada/shop"),
        ("ssh://git@github.com/ada/shop/", "https://GitHub.com/ada/shop.git"),
        ("/home/dev/repo.git", "/home/dev/repo"),
    ] {
        assert!(same_repository(a, b), "{a:?} and {b:?} name one repository");
    }

    assert!(!same_repository("https://github.com/ada/shop", "https://github.com/ada/store"), "two paths are two repositories");
}

#[test]
fn pull_clones_without_installing() {
    let repo = git_fixture();

    let pulled = repo.reader.pull("fresh").unwrap();

    assert!(pulled.pulled && pulled.state == contract::ProjectState::Stopped, "unexpected {pulled:?}");
    assert!(Path::new(&join(&repo.projects, "fresh/.git")).exists(), "the repository must have been cloned");
    assert!(!Path::new(&join(&repo.projects, "fresh/node_modules")).exists(), "a pull installs nothing");
}

#[test]
fn sync_clones_the_branch_the_registry_names() {
    let (_temp, base) = temp_base();
    let origin = join(&base, "origin.git");
    let projects = join(&base, "projects");

    run(&base, &["git", "init", "--quiet", "--bare", "--initial-branch=main", &origin]);

    let seed = join(&base, "seed");
    run(&base, &["git", "clone", "--quiet", &origin, &seed]);
    write(&join(&seed, "README.md"), "flyleaf\n");
    run(&seed, &["git", "add", "-A"]);
    run(&seed, &["git", "commit", "--quiet", "-m", "premier jet"]);
    run(&seed, &["git", "push", "--quiet", "origin", "main"]);

    run(&seed, &["git", "checkout", "--quiet", "-b", "release/2.0"]);
    write(&join(&seed, "VERSION"), "2.0\n");
    run(&seed, &["git", "add", "-A"]);
    run(&seed, &["git", "commit", "--quiet", "-m", "la deux"]);
    run(&seed, &["git", "push", "--quiet", "origin", "release/2.0"]);

    std::fs::create_dir_all(&projects).unwrap();

    write(&join(&base, "projects.conf"), &format!("two|two|{origin}|none|127.0.0.1|3000|-|sleep 1|-|release/2.0\n"));

    let reader = reader_with(&base, &projects, AsMe::default(), Duration::ZERO);

    reader.sync(&Channel::background(), "two", &mut nothing).unwrap();

    assert!(Path::new(&join(&projects, "two/VERSION")).exists(), "the branch's own file must be there");
    assert_eq!(reader.branches("two").unwrap().current, "release/2.0");
}

fn init_repo(dir: &str) {
    std::fs::create_dir_all(dir).unwrap();

    run(dir, &["git", "init", "--quiet", "--initial-branch=main"]);
    write(&join(dir, "README.md"), "flyleaf\n");
    run(dir, &["git", "add", "-A"]);
    run(dir, &["git", "commit", "--quiet", "-m", "premier jet"]);
}

pub(super) fn reader_at(base: &str, projects: &str) -> Reader {
    write(&join(base, "projects.conf"), "web|web|-|none|127.0.0.1|3000|web|sleep 1\n");

    reader_with(base, projects, AsMe::default(), Duration::ZERO)
}

#[test]
fn nothing_comes_out_of_a_repository_that_encloses_the_projects_root() {
    let (_temp, base) = temp_base();
    let projects = join(&base, "projects");

    init_repo(&base);
    std::fs::create_dir_all(join(&projects, "web")).unwrap();

    let reader = reader_at(&base, &projects);

    let status = reader.git_status("web").unwrap();
    assert!(!status.repo && status.root.is_empty(), "the repository is above the projects root: nothing may name it ({status:?})");

    let branches = reader.branches("web").unwrap();
    assert!(!branches.repo && branches.root.is_empty(), "unexpected {branches:?}");

    let tree = reader.working_tree("web").unwrap();
    assert!(!tree.repo && tree.root.is_empty(), "unexpected {tree:?}");

    assert!(reader.checkout("web", "main").is_err(), "a branch of a repository we cannot name must not be switched to");
}

#[test]
fn the_root_survives_a_projects_root_reached_by_a_symlink() {
    let (_temp, base) = temp_base();
    let projects = join(&base, "projects");

    init_repo(&join(&base, "srv/web"));
    std::os::unix::fs::symlink(join(&base, "srv"), &projects).unwrap();

    let status = reader_at(&base, &projects).git_status("web").unwrap();

    // The symlink makes git's physical path differ; the root keeps the name the project is known by.
    assert!(status.repo && status.root == join(&projects, "web"), "got root {:?}", status.root);
    assert_eq!(status.current, "main");
}

#[test]
fn a_repository_above_the_project_is_named_inside_the_projects_root() {
    let (_temp, base) = temp_base();
    let projects = join(&base, "projects");

    init_repo(&join(&base, "srv"));
    std::fs::create_dir_all(join(&base, "srv/web")).unwrap();
    std::os::unix::fs::symlink(join(&base, "srv"), &projects).unwrap();

    let status = reader_at(&base, &projects).git_status("web").unwrap();

    assert!(status.repo && status.root == projects, "the repository is the projects root itself, reached by a symlink: {status:?}");
}

#[test]
fn a_patch_past_its_cap_is_cut_while_git_writes() {
    let repo = git_fixture();
    write(&join(&repo.work, "dump.sql"), &"INSERT INTO flights VALUES (1, 'CDG', 'RAK');\n".repeat(20_000));

    let diff = repo.reader.diff("web", "dump.sql").unwrap();

    assert!(
        !diff.problem.is_empty() && diff.patch.len() == 400_000 && diff.patch.starts_with("diff --git"),
        "problem {:?}, {} bytes of patch",
        diff.problem,
        diff.patch.len()
    );
}

#[test]
fn every_git_read_has_its_own_short_bound() {
    let repo = git_fixture();
    let (reader, commands) = repo.bounded(Duration::seconds(7));

    reader.git_status("web").unwrap();
    reader.diff("web", "src/app.ts").unwrap();

    let mut read = 0;

    for command in commands.lock().unwrap().iter() {
        if command.argv.len() < 4 || command.argv[0] != "git" || command.argv[3] == "fetch" {
            continue;
        }

        read += 1;
        assert_eq!(command.timeout, Some(std::time::Duration::from_secs(7)), "{}: the reader's own bound", command.argv.join(" "));
    }

    assert!(read > 0, "no git read was seen");
}
