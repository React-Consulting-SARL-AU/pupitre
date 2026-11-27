//! Electron's `github.ts`: the GitHub account's repositories, read with the token the connections hold.
//! The token is never kept here: the list is remembered for a few minutes against its digest only.

use std::sync::Arc;
use std::time::{Duration, Instant};

use agent_client::CallError;
use contract::AgentError;
use gpui::{App, Global};
use platform::GithubRepo;
use sha2::{Digest, Sha256};

use crate::i18n::{Strings, fill};
use crate::views::install::managed::{Connected, provided};

const GITHUB: &str = "github";
const KEPT: Duration = Duration::from_secs(5 * 60);

/// Where the list is read; GitHub's API in the app, a fake in a test.
pub trait RepoSource: Send + Sync {
    /// The provider's own sentence on a refusal, never the token.
    fn repos(&self, token: &str) -> Result<Vec<GithubRepo>, String>;
}

/// GitHub as the connections reach it: the public API in the app, the demo's own answers in `--demo`.
struct Connections(Arc<dyn Connected>);

impl RepoSource for Connections {
    fn repos(&self, token: &str) -> Result<Vec<GithubRepo>, String> {
        self.0.repos(token)
    }
}

pub struct Sourced(pub Arc<dyn RepoSource>);

impl Global for Sourced {}

/// `None` before the connections are laid, when no token can be read either.
pub fn source(cx: &App) -> Option<Arc<dyn RepoSource>> {
    if let Some(held) = cx.try_global::<Sourced>() {
        return Some(held.0.clone());
    }

    provided(cx).map(|connected| Arc::new(Connections(connected)) as Arc<dyn RepoSource>)
}

/// The connected account's token, read at the gesture and handed straight to the call.
pub fn token(cx: &App) -> Option<String> {
    provided(cx)?.held(GITHUB).map(|held| held.token)
}

pub fn digest(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

/// Bound to the token that read it, so an account replaced in the settings reads the list again.
pub struct Kept {
    pub at: Instant,
    pub digest: [u8; 32],
    pub repos: Vec<GithubRepo>,
}

impl Kept {
    pub fn serves(&self, digest: &[u8; 32], now: Instant) -> bool {
        self.digest == *digest && now.duration_since(self.at) < KEPT
    }
}

/// `Absent` is not a failure: no GitHub account is connected yet.
pub enum Repos {
    Idle,
    Absent,
    Loading,
    Ready(Vec<GithubRepo>),
    Failed(CallError),
}

pub fn refused(strings: &Strings, reason: &str) -> CallError {
    let mut error = AgentError::new(
        "bad_request",
        fill(
            strings.install.connection_call,
            &[("kind", GITHUB), ("reason", reason)],
        ),
    );

    error.fix = Some(strings.install.connection_call_fix.to_owned());
    CallError::Agent(Box::new(error))
}

pub fn matching<'a>(repos: &'a [GithubRepo], filter: &str) -> Vec<&'a GithubRepo> {
    let wanted = filter.trim().to_lowercase();

    repos
        .iter()
        .filter(|repo| wanted.is_empty() || repo.full_name.to_lowercase().contains(&wanted))
        .collect()
}

#[cfg(test)]
pub(crate) mod fake {
    use std::sync::{Mutex, PoisonError};

    use super::*;

    /// Answers a fixed list, or GitHub's refusal, and counts the reads.
    pub struct FakeGithub {
        pub answer: Result<Vec<GithubRepo>, String>,
        pub reads: Mutex<Vec<[u8; 32]>>,
    }

    impl FakeGithub {
        pub fn listing(repos: Vec<GithubRepo>) -> Self {
            Self {
                answer: Ok(repos),
                reads: Mutex::new(Vec::new()),
            }
        }

        pub fn read_count(&self) -> usize {
            self.reads
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .len()
        }
    }

    impl RepoSource for FakeGithub {
        fn repos(&self, token: &str) -> Result<Vec<GithubRepo>, String> {
            self.reads
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(digest(token));
            self.answer.clone()
        }
    }

    pub fn repo(full_name: &str, private: bool) -> GithubRepo {
        let (owner, name) = full_name.split_once('/').unwrap_or(("", full_name));

        GithubRepo {
            full_name: full_name.into(),
            name: name.into(),
            owner: owner.into(),
            private,
            default_branch: "main".into(),
            pushed_at: "2026-11-25T10:00:00Z".into(),
            clone_url: format!("https://github.com/{full_name}.git"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::repo;
    use super::*;

    #[test]
    fn the_filter_matches_the_full_name_whatever_the_case() {
        let repos = [
            repo("flyleaf/api", false),
            repo("flyleaf/site", true),
            repo("me/notes", false),
        ];
        let names = |filter: &str| -> Vec<String> {
            matching(&repos, filter)
                .iter()
                .map(|repo| repo.full_name.clone())
                .collect()
        };

        assert_eq!(names(""), ["flyleaf/api", "flyleaf/site", "me/notes"]);
        assert_eq!(names(" FLYLEAF/s "), ["flyleaf/site"]);
        assert!(names("nothing").is_empty());
    }

    #[test]
    fn a_kept_list_serves_only_its_own_token_and_only_a_while() {
        let now = Instant::now();
        let kept = Kept {
            at: now,
            digest: digest("ghp_first"),
            repos: Vec::new(),
        };

        assert!(kept.serves(&digest("ghp_first"), now + Duration::from_secs(60)));
        assert!(!kept.serves(&digest("ghp_second"), now));
        assert!(!kept.serves(&digest("ghp_first"), now + KEPT));
    }
}
