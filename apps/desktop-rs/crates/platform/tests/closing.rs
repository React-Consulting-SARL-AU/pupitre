mod common;

use std::thread;
use std::time::{Duration, Instant};

use common::{Stall, stalling};
use pupitre_platform::{
    BackupStorage, Endpoints, PlatformClient, ProbeDeps, close_all, github_repos, probe_bucket,
};

const QUIT_AFTER: Duration = Duration::from_millis(300);
const QUIT_BOUND: Duration = Duration::from_secs(2);

fn endpoints(url: &str) -> Endpoints {
    Endpoints {
        github: url.to_owned(),
        neon: url.to_owned(),
        vercel: url.to_owned(),
        supabase: url.to_owned(),
        stripe: url.to_owned(),
        cloudflare: url.to_owned(),
    }
}

fn probe(url: &str) -> bool {
    let storage = BackupStorage {
        endpoint: url.to_owned(),
        region: "auto".to_owned(),
        bucket: "pupitre-backups".to_owned(),
        prefix: "pupitre".to_owned(),
        path_style: true,
        access_key_id: "AKIA-E2E".to_owned(),
    };
    let deps = ProbeDeps {
        now_ms: &|| 1_790_000_000_000,
        random: &|| "ab12".to_owned(),
    };

    probe_bucket(&storage, "secret", &deps).is_err()
}

// One test in this binary: closing is process-wide.
#[test]
fn quitting_ends_every_call_in_flight_and_refuses_the_next() {
    let calls: Vec<Box<dyn FnOnce() -> bool + Send>> = vec![
        Box::new(|| {
            PlatformClient::new(stalling(Stall::BeforeHeaders))
                .me("tok")
                .is_err()
        }),
        Box::new(|| {
            PlatformClient::new(stalling(Stall::AfterHeaders))
                .download_release("tok", "2.7.0", "amd64")
                .is_err()
        }),
        Box::new(|| github_repos(&endpoints(&stalling(Stall::AfterHeaders)), "tok").is_err()),
        Box::new(|| probe(&stalling(Stall::AfterHeaders))),
    ];
    let started = Instant::now();
    let running: Vec<_> = calls.into_iter().map(thread::spawn).collect();

    thread::sleep(QUIT_AFTER);
    close_all();

    for call in running {
        assert_eq!(call.join().ok(), Some(true));
    }

    assert!(started.elapsed() < QUIT_AFTER + QUIT_BOUND);

    let after = Instant::now();

    assert!(
        PlatformClient::new(stalling(Stall::BeforeHeaders))
            .me("tok")
            .is_err()
    );
    assert!(after.elapsed() < Duration::from_millis(100));
}
