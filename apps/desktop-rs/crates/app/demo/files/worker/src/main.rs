use std::time::Duration;

/// How long a failed job waits before its next try.
const BACKOFF: [u64; 4] = [1, 5, 30, 120];

#[derive(Debug, Clone, PartialEq)]
enum Job {
    SendInvoice { order: u32 },
    Resize { path: String, width: u16 },
}

fn delay(attempt: usize) -> Duration {
    Duration::from_secs(BACKOFF[attempt.min(BACKOFF.len() - 1)])
}

fn run(job: &Job) -> Result<(), String> {
    match job {
        Job::SendInvoice { order } if *order > 0 => Ok(()),
        Job::SendInvoice { .. } => Err("no order".to_owned()),
        Job::Resize { path, width } => {
            println!("resizing {path} to {width}px");
            Ok(())
        }
    }
}

fn main() {
    let jobs = vec![
        Job::SendInvoice { order: 1042 },
        Job::Resize { path: "uploads/hero.png".into(), width: 1280 },
    ];

    for (attempt, job) in jobs.iter().enumerate() {
        if let Err(error) = run(job) {
            eprintln!("{job:?} failed: {error}, retrying in {:?}", delay(attempt));
        }
    }
}
