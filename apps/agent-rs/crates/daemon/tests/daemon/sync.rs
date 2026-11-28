use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use contract::{AgentStateKey, License};
use daemon::{DEFAULT_HOST_KEY_PATH, DEFAULT_KEYS_OWNER, Daemon, Options};
use gocompat::context::Context as Channel;
use keys::Target;
use sys::fake::SysContext;
use time::Duration as Span;

use crate::devices::{OTHER_SERVER, SERVER_ID, asked, desktop, device, laptop, phone};
use crate::support::{Bench, HOST_KEY, LAPTOP, NOON, OWN};

fn wait_until(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);

    while !done() {
        assert!(Instant::now() < deadline, "{what} within five seconds");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Runs the loop on its own thread until the returned stop is called.
pub fn running(agent: Daemon) -> impl FnOnce() {
    let (ctx, cancel) = Channel::background().with_cancel();
    let looping = std::thread::spawn(move || agent.run(&ctx));

    move || {
        cancel.cancel();
        looping.join().unwrap();
    }
}

#[test]
fn a_key_approved_by_a_trusted_device_opens_the_server() {
    let b = Bench::new(true);
    b.trusting(&[&laptop()]);
    b.platform.want(vec![asked(&laptop(), vec![]), asked(&desktop(), vec![laptop().approves(&desktop(), b.now() - Span::minutes(1))])]);

    let synced = b.sync(&b.agent());
    assert!(synced.keys_changed && synced.keys.len() == 2 && synced.pending.is_empty() && synced.target_version == "1.4.0", "{synced:?}");

    assert!(b.opens(&desktop()) && b.opens(&laptop()) && b.authorized().contains(OWN), "authorized_keys:\n{}", b.authorized());

    let trust = b.trust();
    assert!(
        trust.trusts(&desktop().fingerprint()) && trust.signers[1].via == keys::VIA_APPROVAL,
        "an admitted key becomes a signer: {trust:?}"
    );

    assert_ne!(synced.license, License::Restricted, "a read that just succeeded restricts the agent");
}

#[test]
fn a_key_without_approval_waits_and_the_platform_hears_it_at_once() {
    let b = Bench::new(true);
    b.trusting(&[&laptop()]);
    b.platform.want(vec![asked(&laptop(), vec![]), asked(&desktop(), vec![])]);

    let synced = b.sync(&b.agent());
    assert!(!b.opens(&desktop()) && b.opens(&laptop()), "authorized_keys:\n{}", b.authorized());
    assert_eq!(synced.pending, vec![desktop().fingerprint()]);

    let beats = b.platform.heartbeats();
    assert_eq!(beats.len(), 1, "{beats:?}");

    let keys = beats[0].keys.clone().expect("a keys beat");
    assert_eq!(keys.pending.as_deref(), Some(synced.pending.as_slice()));
    assert_eq!(keys.signers, Some(vec![laptop().fingerprint()]));

    contract::validate_value("KeysBeat", &keys).unwrap();
}

#[test]
fn the_same_pending_set_does_not_beat_again() {
    let b = Bench::new(true);
    b.trusting(&[&laptop()]);
    b.platform.want(vec![asked(&laptop(), vec![]), asked(&desktop(), vec![])]);

    let agent = b.agent();
    b.sync(&agent);
    b.sync(&agent);

    assert_eq!(b.platform.heartbeats().len(), 1, "one heartbeat");

    b.platform.want(vec![asked(&laptop(), vec![]), asked(&desktop(), vec![laptop().approves(&desktop(), b.now())])]);
    b.sync(&agent);

    let beats = b.platform.heartbeats();
    let keys = beats[1].keys.clone().unwrap();
    assert!(beats.len() == 2 && keys.pending.unwrap().is_empty() && keys.signers.unwrap().len() == 2, "{beats:?}");

    let raw = b.platform.lock().raw_beats[1].clone();
    assert!(raw.contains(r#""pending":[]"#), "an empty pending set must travel as a list, the platform refuses null: {raw}");
}

#[test]
fn a_chain_of_approvals_opens_in_one_read() {
    let b = Bench::new(true);
    b.trusting(&[&laptop()]);
    b.platform.want(vec![
        asked(&phone(), vec![desktop().approves(&phone(), b.now())]),
        asked(&desktop(), vec![laptop().approves(&desktop(), b.now())]),
        asked(&laptop(), vec![]),
    ]);

    let synced = b.sync(&b.agent());
    assert!(synced.keys.len() == 3 && synced.pending.is_empty() && b.opens(&phone()), "{synced:?}\n{}", b.authorized());
}

#[test]
fn an_approval_that_does_not_hold_leaves_the_key_pending() {
    let stranger = device(9);

    type Entry = Box<dyn Fn(&Bench) -> AgentStateKey>;

    let cases: Vec<(&str, Entry)> = vec![
        ("for another server", Box::new(|b| asked(&desktop(), vec![laptop().approves_on(OTHER_SERVER, &desktop(), b.now())]))),
        (
            "for another user",
            Box::new(|b| AgentStateKey {
                user_id: "someone-else".to_string(),
                ..asked(&desktop(), vec![laptop().approves(&desktop(), b.now())])
            }),
        ),
        ("signed by a key the server does not trust", Box::new(move |b| asked(&desktop(), vec![stranger.approves(&desktop(), b.now())]))),
        ("too old", Box::new(|b| asked(&desktop(), vec![laptop().approves(&desktop(), b.now() - Span::days(8))]))),
        ("from the future", Box::new(|b| asked(&desktop(), vec![laptop().approves(&desktop(), b.now() + Span::minutes(10))]))),
        ("for another key", Box::new(|b| asked(&desktop(), vec![laptop().approves(&phone(), b.now())]))),
    ];

    for (name, entry) in cases {
        let b = Bench::new(true);
        b.trusting(&[&laptop()]);
        b.platform.want(vec![asked(&laptop(), vec![]), entry(&b)]);

        let synced = b.sync(&b.agent());
        assert!(
            !b.opens(&desktop()) && synced.pending.len() == 1 && !b.trust().trusts(&desktop().fingerprint()),
            "{name}: {synced:?}\n{}",
            b.authorized()
        );
    }
}

#[test]
fn approvals_are_checked_against_the_stored_server_id() {
    let b = Bench::new(true);
    b.trusting(&[&laptop()]);
    platform::save_server_id(&b.fake, "", OTHER_SERVER).unwrap();

    b.platform.want(vec![asked(&laptop(), vec![]), asked(&desktop(), vec![laptop().approves(&desktop(), b.now())])]);

    let synced = b.sync(&b.agent());
    assert!(!b.opens(&desktop()) && synced.pending.len() == 1, "{synced:?}");

    assert_eq!(platform::load_server_id(&b.fake, ""), OTHER_SERVER, "the stored id moved");
    assert!(b.journal().contains("otherwise"), "the journal must say why:\n{}", b.journal());
}

#[test]
fn a_key_the_platform_stops_asking_for_leaves_the_server() {
    let b = Bench::new(true);
    b.trusting(&[&laptop(), &desktop()]);
    let agent = b.agent();

    b.platform.want(vec![asked(&laptop(), vec![])]);
    let synced = b.sync(&agent);
    assert!(
        synced.keys_changed && !b.opens(&desktop()) && b.opens(&laptop()) && b.authorized().contains(OWN),
        "authorized_keys:\n{}",
        b.authorized()
    );

    let trust = b.trust();
    assert!(!trust.trusts(&desktop().fingerprint()), "a removed key is still trusted");
    assert_eq!(trust.removed_at(&desktop().fingerprint()), Some(b.now()));

    b.platform.want(vec![asked(&laptop(), vec![]), asked(&desktop(), vec![laptop().approves(&desktop(), b.now() - Span::minutes(1))])]);
    b.sync(&agent);
    assert!(!b.opens(&desktop()), "an approval older than the removal brought the key back");

    b.advance(Span::hours(1));
    b.platform.want(vec![asked(&laptop(), vec![]), asked(&desktop(), vec![laptop().approves(&desktop(), b.now())])]);
    b.sync(&agent);
    assert!(b.opens(&desktop()), "an approval issued after the removal is refused");
}

#[test]
fn the_last_key_is_never_removed() {
    let b = Bench::new(true);
    b.trusting(&[&laptop()]);
    let (before, signers_before) = (b.authorized(), b.file(keys::DEFAULT_SIGNERS_PATH));
    let agent = b.agent();

    for entries in [vec![], vec![asked(&desktop(), vec![])]] {
        let count = entries.len();
        b.platform.want(entries);

        let synced = b.sync(&agent);
        assert!(
            !synced.keys_changed && b.authorized() == before && b.file(keys::DEFAULT_SIGNERS_PATH) == signers_before,
            "with {count} key(s) asked for:\n{}",
            b.authorized()
        );
    }

    assert!(b.journal().contains("last key is never removed"), "the journal must say why:\n{}", b.journal());
}

#[test]
fn a_platform_that_names_no_keys_moves_nothing() {
    let b = Bench::new(true);
    b.trusting(&[&laptop()]);
    let before = b.authorized();
    b.platform.allow(&[&desktop().line]);

    let agent = b.agent();
    b.sync(&agent);
    b.sync(&agent);

    assert_eq!(b.authorized(), before);
    assert_eq!(b.journal().matches("names no keys").count(), 1, "said once, not every thirty seconds:\n{}", b.journal());

    agent.beat(&Channel::background()).unwrap();
    assert!(b.platform.heartbeats()[0].keys.is_none(), "a heartbeat speaks of keys no state has named");
}

#[test]
fn a_key_with_options_or_of_another_type_is_ignored() {
    let b = Bench::new(true);
    b.trusting(&[&laptop()]);

    let with_options = AgentStateKey {
        public_key: format!(r#"command="/bin/sh" {}"#, desktop().line),
        ..asked(&desktop(), vec![laptop().approves(&desktop(), b.now())])
    };
    let rsa = AgentStateKey { public_key: "ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABAQC7".to_string(), ..asked(&desktop(), vec![]) };
    let commented = AgentStateKey { public_key: format!("{} jordan@desktop", desktop().line), ..asked(&desktop(), vec![]) };

    b.platform.want(vec![asked(&laptop(), vec![]), with_options, rsa, commented]);

    let synced = b.sync(&b.agent());
    assert!(
        synced.keys.len() == 1 && synced.pending.is_empty() && !b.authorized().contains("command=") && !b.opens(&desktop()),
        "{synced:?}\n{}",
        b.authorized()
    );

    assert_eq!(b.journal().matches("key ignored").count(), 3, "journal:\n{}", b.journal());
}

#[test]
fn a_kept_key_keeps_its_comment_and_loses_its_options() {
    let b = Bench::new(true);
    b.trusting(&[&laptop(), &desktop()]);

    let ctx = SysContext::new(&b.fake);
    let target = Target { path: keys::DEFAULT_PATH.to_string(), owner: String::new() };
    let listed = vec![
        keys::Key { comment: "jordan@laptop".to_string(), ..laptop().key() },
        keys::Key { options: r#"command="true""#.to_string(), ..desktop().key() },
    ];
    keys::sync(&ctx, &target, &listed).unwrap();

    b.platform.want(vec![asked(&laptop(), vec![]), asked(&desktop(), vec![])]);
    b.sync(&b.agent());

    assert!(
        b.authorized().contains(&format!("{} jordan@laptop", laptop().line)) && !b.authorized().contains("command=") && b.opens(&desktop()),
        "authorized_keys:\n{}",
        b.authorized()
    );
}

#[test]
fn keys_list_reads_the_block_with_its_fingerprints() {
    let b = Bench::new(true);
    b.trusting(&[&laptop(), &desktop()]);
    b.platform.want(vec![asked(&laptop(), vec![]), asked(&desktop(), vec![])]);

    let agent = b.agent();
    b.sync(&agent);

    let listed = agent.keys();
    assert_eq!(listed.len(), 2, "block = {listed:?}");

    for key in listed {
        assert!(key.fingerprint().starts_with("SHA256:"), "fingerprint = {}", key.fingerprint());
    }

    assert_eq!(agent.synced_at(), NOON);
}

#[test]
fn sync_refuses_without_a_server_token() {
    let b = Bench::new(false);

    let refused = b.agent().sync(&Channel::background()).unwrap_err();
    assert!(refused.no_token(), "err = {refused}");

    assert!(!b.authorized().contains("pupitre"), "a block was written without a token:\n{}", b.authorized());
}

#[test]
fn a_revoked_server_token_suspends_the_license_and_keeps_the_keys() {
    let b = Bench::new(true);
    b.trusting(&[&laptop()]);
    b.platform.want(vec![asked(&laptop(), vec![])]);
    let agent = b.agent();
    b.sync(&agent);

    b.platform.suspend(401);

    assert!(agent.sync(&Channel::background()).is_err(), "a refused token should surface");
    assert!(b.opens(&laptop()) && b.authorized().contains(OWN), "the keys must stay:\n{}", b.authorized());
    assert_eq!(b.recorded(), License::Restricted, "the license must be suspended on the spot");
    assert!(b.journal().contains("revoked"), "the journal must say why:\n{}", b.journal());
}

#[test]
fn a_network_failure_leaves_the_keys_and_the_license_in_place() {
    let b = Bench::new(true);
    b.trusting(&[&laptop()]);
    b.platform.want(vec![asked(&laptop(), vec![])]);
    let agent = b.agent();
    b.sync(&agent);

    b.platform.close();

    assert!(agent.sync(&Channel::background()).is_err(), "a platform out of reach should surface");
    assert!(b.opens(&laptop()), "the keys were dropped on a silence:\n{}", b.authorized());
    assert_eq!(b.recorded(), License::Valid, "the last answer of the platform still holds");
}

#[test]
fn a_refusal_without_the_token_code_is_not_a_revocation() {
    let b = Bench::new(true);
    b.platform.want(vec![]);
    let agent = b.agent();
    b.sync(&agent);

    b.platform.refuse_with(401, "unauthenticated");

    assert!(agent.sync(&Channel::background()).is_err(), "a refusal should surface");
    assert_eq!(b.recorded(), License::Valid, "the license moved on a refusal that names no token");
}

#[test]
fn a_refusal_on_a_token_that_was_just_rotated_is_not_a_revocation() {
    let b = Bench::new(true);
    b.platform.want(vec![]);
    let agent = b.agent();
    b.sync(&agent);

    let fake = b.fake.clone();
    b.platform.lock().refused = Some(Box::new(move || {
        fake.lock().files.insert(platform::DEFAULT_TOKEN_PATH.to_string(), b"jeton-tout-neuf\n".to_vec());
    }));
    b.platform.suspend(401);

    assert!(agent.sync(&Channel::background()).is_err(), "a refusal should surface");
    assert_eq!(b.recorded(), License::Valid, "the license must not move during a rotation");
}

#[test]
fn beat_sends_what_the_machine_is() {
    let b = Bench::new(true);

    b.agent().beat(&Channel::background()).unwrap();

    let beats = b.platform.heartbeats();
    assert_eq!(beats.len(), 1);

    let beat = &beats[0];
    assert!(beat.agent_version == "1.2.3" && beat.stack_version == "1.2.3", "{beat:?}");
    assert_eq!(beat.ssh_user, DEFAULT_KEYS_OWNER, "the heartbeat must name the account whose keys the agent holds");
}

#[test]
fn enroll_trades_the_token_and_writes_the_server_token() {
    let b = Bench::new(false);

    b.agent().enroll(&Channel::background(), " jeton-d-enrolement \n", "").unwrap();

    let traded = b.platform.traded();
    assert_eq!(traded.len(), 1);
    assert!(traded[0].token == "jeton-d-enrolement" && traded[0].host_public_key == HOST_KEY && traded[0].arch == "amd64", "{traded:?}");

    assert_eq!(platform::load_token(&b.fake, platform::DEFAULT_TOKEN_PATH).unwrap(), "jeton-de-serveur");
}

#[test]
fn enroll_lets_the_next_read_name_the_server_anew() {
    let b = Bench::new(true);
    platform::save_server_id(&b.fake, "", OTHER_SERVER).unwrap();
    let agent = b.agent();

    agent.enroll(&Channel::background(), "jeton-d-enrolement", &b.platform.url).unwrap();
    assert_eq!(platform::load_server_id(&b.fake, ""), "", "the id of before is kept");

    b.platform.want(vec![]);
    b.sync(&agent);

    assert_eq!(platform::load_server_id(&b.fake, ""), SERVER_ID);
}

#[test]
fn enroll_writes_the_platform_it_traded_with_before_the_token() {
    let b = Bench::new(false);
    let console = b.platform.url.clone();

    b.agent().enroll(&Channel::background(), "jeton-d-enrolement", &console).unwrap();

    assert_eq!(platform::load_base_url(&b.fake, platform::DEFAULT_BASE_URL_PATH), console);

    let writes = b.fake.lock().mutations.join("\n");
    let url = writes.find(&format!("write {}", platform::DEFAULT_BASE_URL_PATH));
    let token = writes.find(&format!("write {}", platform::DEFAULT_TOKEN_PATH));
    assert!(url.is_some() && token.is_some() && url < token, "the platform must be written before the token:\n{writes}");
}

#[test]
fn an_enrolment_that_names_no_platform_writes_none() {
    let b = Bench::new(false);

    b.agent().enroll(&Channel::background(), "jeton-d-enrolement", "").unwrap();

    assert_eq!(platform::load_base_url(&b.fake, platform::DEFAULT_BASE_URL_PATH), "", "nothing was named");
}

#[test]
fn enroll_refuses_an_empty_token_and_an_unreadable_host_key() {
    let b = Bench::new(false);

    assert!(b.agent().enroll(&Channel::background(), "  \n", "").is_err(), "an empty token was exchanged");

    b.fake.lock().files.remove(DEFAULT_HOST_KEY_PATH);
    let refused = b.agent().enroll(&Channel::background(), "jeton", "").unwrap_err();
    assert!(refused.to_string().contains("host key"), "err = {refused}");
}

#[test]
fn run_polls_until_it_is_stopped() {
    let b = Bench::new(true);
    b.trusting(&[&laptop()]);
    b.platform.want(vec![asked(&laptop(), vec![])]);

    let agent = Daemon::new(Options {
        now: Some(b.clock()),
        platform: platform::Client { base_url: b.platform.url.clone(), ..platform::Client::default() },
        license: Some(b.resolver()),
        agent_version: "1.2.3".to_string(),
        state_interval: Duration::from_millis(1),
        heartbeat_interval: Duration::from_millis(1),
        ..Options::new(Arc::new(b.fake.clone()))
    });

    let stop = running(agent);
    wait_until("three state reads", || b.platform.count() >= 3);

    b.platform.suspend(401);
    std::thread::sleep(Duration::from_millis(10));
    stop();

    assert!(b.opens(&laptop()) && b.authorized().contains(OWN), "a revoked server keeps its keys:\n{}", b.authorized());
}

#[test]
fn run_refreshes_once_at_start_and_journals_a_refusal() {
    let b = Bench::new(true);
    let refreshes = Arc::new(AtomicUsize::new(0));

    let counted = refreshes.clone();
    let options = Options {
        state_interval: Duration::from_millis(1),
        heartbeat_interval: Duration::from_millis(1),
        refresh: Some(Arc::new(move || {
            counted.fetch_add(1, Ordering::SeqCst);

            Err("another install holds the lock".into())
        })),
        ..b.options()
    };

    let stop = running(Daemon::new(options));
    wait_until("three state reads and the refusal journalled", || {
        b.platform.count() >= 3 && b.journal().contains("refresh : another install holds the lock")
    });
    stop();

    assert_eq!(refreshes.load(Ordering::SeqCst), 1, "refreshed once at start");
}

#[test]
fn parsed_keys_keep_their_comment() {
    let (parsed, refused) = keys::parse_all(&[LAPTOP]);

    assert!(refused.is_empty() && parsed[0].comment == "jordan@laptop", "{parsed:?}, {refused:?}");
}
