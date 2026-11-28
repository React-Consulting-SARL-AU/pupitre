use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use contract::{AgentStateKey, KeysBeat};
use keys::{Key, Target, Trust, Verifier};
use sys::lock::Held;
use time::OffsetDateTime;

use crate::{Daemon, Error, Result};

/// The daemon and a serve session both rewrite the signers and the block; the holder is done in milliseconds.
const KEYS_WAIT: Duration = Duration::from_secs(5);

/// The contract's bound on fingerprints of each kind in a heartbeat.
const BEAT_FINGERPRINTS: usize = 100;

pub(crate) struct Settled {
    pub kept: Vec<Key>,
    pub pending: Vec<String>,
    pub changed: bool,
    pub moved: bool,
}

struct Candidate<'a> {
    key: Key,
    entry: &'a AgentStateKey,
}

type Admitted = BTreeMap<String, Key>;

impl Daemon {
    /// The platform can close but never open: a key enters only if trusted or approved by a trusted key.
    pub(crate) fn settle(&self, wanted: Option<&[AgentStateKey]>) -> Result<Settled> {
        let mut state = self.keys_state();

        let Some(wanted) = wanted else {
            if !state.silent_platform {
                state.silent_platform = true;
                self.logf("the platform names no keys: the block and the signers stay as they are");
            }

            return Ok(Settled { kept: self.keys(), pending: Vec::new(), changed: false, moved: false });
        };

        state.silent_platform = false;

        let _held = self.lock_keys()?;

        let mut trust = keys::load_trust(self.options.sys.as_ref(), &self.options.signers_path)?;

        let now = (self.options.now)();
        let candidates = self.candidates(wanted);
        let (admitted, accepted) = self.admit(&candidates, &mut trust, now);
        let pending = pending_of(&candidates, &admitted);
        let moved = pending != state.pending;

        state.pending = pending.clone();
        state.pending_known = true;

        if admitted.is_empty() {
            if !state.last_key_held {
                state.last_key_held = true;
                self.logf(
                    "no key the platform asks for is trusted: the block and the signers stay as they are, the last key is never removed",
                );
            }

            return Ok(Settled { kept: self.keys(), pending, changed: false, moved });
        }

        state.last_key_held = false;

        let dropped = self.drop_unlisted(&mut trust, &candidates, now);
        if accepted || dropped {
            trust.save(self.journal.as_ref(), &self.options.signers_path, now)?;
        }

        let kept = self.with_comments(&admitted);

        let changed = keys::sync(self.journal.as_ref(), &self.target(), &kept)?;
        if changed {
            self.logf(&format!("{} authorized key(s) in {}", kept.len(), self.options.keys_path));
        }

        Ok(Settled { kept, pending, changed, moved })
    }

    /// An option, a comment or a key type an approval cannot name drops the entry.
    fn candidates<'a>(&self, wanted: &'a [AgentStateKey]) -> Vec<Candidate<'a>> {
        let mut read = Vec::with_capacity(wanted.len());

        for entry in wanted {
            match keys::parse_approved(&entry.public_key) {
                Ok(key) => read.push(Candidate { key, entry }),
                Err(_) => self.logf(&format!("key ignored, not a bare ed25519 or ecdsa key: {}", crate::summary(&entry.public_key))),
            }
        }

        read
    }

    /// Repeats until nothing moves: a key an approval just admitted may approve another in the same read.
    fn admit(&self, candidates: &[Candidate], trust: &mut Trust, now: OffsetDateTime) -> (Admitted, bool) {
        let mut admitted: Admitted =
            candidates.iter().filter(|c| trust.trusts(&c.key.fingerprint())).map(|c| (c.key.fingerprint(), c.key.clone())).collect();

        let server_id = platform::load_server_id(self.options.sys.as_ref(), &self.options.server_id_path);
        let removals = trust.clone();
        let removed = |fingerprint: &str| removals.removed_at(fingerprint);
        let mut accepted = false;
        let mut progress = true;

        while progress {
            progress = false;
            let verifier = Verifier { server_id: server_id.clone(), trusted: values(&admitted), removed: Some(&removed), now };

            for c in candidates {
                let fingerprint = c.key.fingerprint();
                if admitted.contains_key(&fingerprint) || !approved(&verifier, c) {
                    continue;
                }

                admitted.insert(fingerprint.clone(), c.key.clone());
                trust.add(&c.key, keys::VIA_APPROVAL, now);
                self.logf(&format!("key {fingerprint} admitted by an approval"));
                accepted = true;
                progress = true;
            }
        }

        (admitted, accepted)
    }

    /// The removal is remembered so an older approval cannot bring the key back.
    fn drop_unlisted(&self, trust: &mut Trust, candidates: &[Candidate], now: OffsetDateTime) -> bool {
        let listed: BTreeSet<String> = candidates.iter().map(|c| c.key.fingerprint()).collect();
        let mut dropped = false;

        for fingerprint in trust.fingerprints() {
            if !listed.contains(&fingerprint) && trust.drop(&fingerprint, now) {
                self.logf(&format!("key {fingerprint} no longer trusted: the platform no longer asks for it"));
                dropped = true;
            }
        }

        dropped
    }

    /// Options are never carried over from the block, only comments.
    fn with_comments(&self, admitted: &Admitted) -> Vec<Key> {
        let comments: BTreeMap<String, String> = self.keys().into_iter().map(|listed| (listed.blob, listed.comment)).collect();

        values(admitted).into_iter().map(|key| Key { comment: comments.get(&key.blob).cloned().unwrap_or_default(), ..key }).collect()
    }

    /// The root of trust, laid over the app's SSH session: whoever reaches a root serve already holds the dev account.
    pub fn trust(&self, public_key: &str) -> Result<()> {
        let key = keys::parse_approved(public_key)?;

        if (self.options.euid)() != 0 {
            return Err(Error::NotRoot);
        }

        let _state = self.keys_state();
        let _held = self.lock_keys()?;

        let mut trust = keys::load_trust(self.options.sys.as_ref(), &self.options.signers_path)?;

        let now = (self.options.now)();
        let forgiven = trust.forgive(&key.fingerprint());

        if trust.add(&key, keys::VIA_ONBOARDING, now) || forgiven {
            trust.save(self.journal.as_ref(), &self.options.signers_path, now)?;

            self.logf(&format!("key {} trusted, laid over SSH", key.fingerprint()));
        }

        let mut block = self.keys();
        if block.iter().any(|listed| listed.blob == key.blob) {
            return Ok(());
        }

        block.push(key);
        keys::sync(self.journal.as_ref(), &self.target(), &block)?;

        Ok(())
    }

    pub(crate) fn keys_beat(&self) -> Option<KeysBeat> {
        let (pending, known) = self.last_pending();
        if !known {
            return None;
        }

        let trust = keys::load_trust(self.options.sys.as_ref(), &self.options.signers_path).ok()?;

        Some(KeysBeat { signers: Some(capped(trust.fingerprints())), pending: Some(capped(pending)) })
    }

    pub(crate) fn signers(&self) -> BTreeSet<String> {
        keys::load_trust(self.options.sys.as_ref(), &self.options.signers_path)
            .map(|trust| trust.fingerprints().into_iter().collect())
            .unwrap_or_default()
    }

    pub(crate) fn last_pending(&self) -> (Vec<String>, bool) {
        let state = self.keys_state();

        (state.pending.clone(), state.pending_known)
    }

    pub(crate) fn lock_keys(&self) -> Result<Option<Held>> {
        if self.options.keys_lock.is_empty() {
            return Ok(None);
        }

        Ok(Some(sys::lock::hold(&self.options.keys_lock, KEYS_WAIT)?))
    }

    fn target(&self) -> Target {
        Target { path: self.options.keys_path.clone(), owner: self.options.keys_owner.clone() }
    }
}

fn approved(verifier: &Verifier, c: &Candidate) -> bool {
    c.entry.approvals.iter().flatten().any(|approval| verifier.admits(&c.key, &c.entry.user_id, approval).is_ok())
}

fn pending_of(candidates: &[Candidate], admitted: &Admitted) -> Vec<String> {
    let pending: BTreeSet<String> =
        candidates.iter().map(|c| c.key.fingerprint()).filter(|fingerprint| !admitted.contains_key(fingerprint)).collect();

    pending.into_iter().collect()
}

/// Sorted by blob, as the block lists them.
fn values(admitted: &Admitted) -> Vec<Key> {
    let mut listed: Vec<Key> = admitted.values().cloned().collect();
    listed.sort_by(|a, b| a.blob.cmp(&b.blob));

    listed
}

/// The platform refuses a heartbeat whose list is null, and caps each list.
fn capped(mut fingerprints: Vec<String>) -> Vec<String> {
    fingerprints.truncate(BEAT_FINGERPRINTS);

    fingerprints
}
