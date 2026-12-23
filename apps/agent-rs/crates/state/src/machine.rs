use std::collections::BTreeMap;

use contract::Machine;
use sys::{Command, Context, file};

const HOSTNAME_PATH: &str = "/etc/hostname";
const OS_RELEASE_PATH: &str = "/etc/os-release";
const MEM_INFO_PATH: &str = "/proc/meminfo";
const LOAD_PATH: &str = "/proc/loadavg";
const UPTIME_PATH: &str = "/proc/uptime";

/// Read from /proc: spawning free, nproc and uptime alone costs more than collecting eleven projects.
pub fn machine(ctx: &dyn Context, version: &str) -> Machine {
    let (id, release) = os_release(ctx);
    let memory = meminfo(ctx);
    let (total, free) = disk(ctx);
    let kb = |key: &str| memory.get(key).copied().unwrap_or(0);

    Machine {
        hostname: hostname(ctx),
        os: id,
        version: release,
        arch: arch(ctx),
        cores: cores(ctx),
        uptime_s: uptime(ctx),
        load: load(ctx),
        cpu_percent: None,
        ram_total_mb: kb("MemTotal") / 1024,
        ram_used_mb: (kb("MemTotal") - kb("MemAvailable")) / 1024,
        swap_mb: (kb("SwapTotal") - kb("SwapFree")) / 1024,
        disk_total_gb: total,
        disk_free_gb: free,
        agent_version: version.to_string(),
        sudo: sudo::state(ctx),
    }
}

fn run(ctx: &dyn Context, argv: &[&str]) -> sys::Result<String> {
    ctx.sys().run(Command::new(argv)).map(|out| out.stdout)
}

fn hostname(ctx: &dyn Context) -> String {
    if let Ok(raw) = file::read(ctx, HOSTNAME_PATH) {
        let name = String::from_utf8_lossy(&raw).trim().to_string();
        if !name.is_empty() {
            return name;
        }
    }

    run(ctx, &["uname", "-n"]).unwrap_or_default().trim().to_string()
}

fn os_release(ctx: &dyn Context) -> (String, String) {
    let Ok(raw) = file::read(ctx, OS_RELEASE_PATH) else {
        return (String::new(), String::new());
    };

    let mut id = String::new();
    let mut version = String::new();

    for line in String::from_utf8_lossy(&raw).split('\n') {
        let Some((key, value)) = line.trim().split_once('=') else {
            continue;
        };

        match key {
            "ID" => id = value.trim_matches('"').to_string(),
            "VERSION_ID" => version = value.trim_matches('"').to_string(),
            _ => {}
        }
    }

    (id, version)
}

fn cores(ctx: &dyn Context) -> i64 {
    if let Ok(out) = run(ctx, &["nproc"])
        && let Ok(count) = out.trim().parse::<i64>()
        && count > 0
    {
        return count;
    }

    std::thread::available_parallelism().map_or(1, |count| count.get() as i64)
}

/// The binary exists only for amd64 and arm64; any other name uname gives would break the contract.
fn arch(ctx: &dyn Context) -> String {
    match run(ctx, &["uname", "-m"]).unwrap_or_default().trim() {
        "x86_64" | "amd64" => "amd64".to_string(),
        "aarch64" | "arm64" => "arm64".to_string(),
        _ => go_arch().to_string(),
    }
}

fn go_arch() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        other => other,
    }
}

fn meminfo(ctx: &dyn Context) -> BTreeMap<String, i64> {
    let mut values = BTreeMap::new();

    let Ok(raw) = file::read(ctx, MEM_INFO_PATH) else {
        return values;
    };

    for line in String::from_utf8_lossy(&raw).split('\n') {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 2 {
            continue;
        }

        if let Ok(kb) = fields[1].parse::<i64>() {
            values.insert(fields[0].trim_end_matches(':').to_string(), kb);
        }
    }

    values
}

fn load(ctx: &dyn Context) -> [f64; 3] {
    let mut averages = [0.0; 3];

    let Ok(raw) = file::read(ctx, LOAD_PATH) else {
        return averages;
    };

    for (at, field) in String::from_utf8_lossy(&raw).split_whitespace().take(3).enumerate() {
        averages[at] = field.parse().unwrap_or(0.0);
    }

    averages
}

fn uptime(ctx: &dyn Context) -> i64 {
    let Ok(raw) = file::read(ctx, UPTIME_PATH) else {
        return 0;
    };

    let text = String::from_utf8_lossy(&raw);
    let seconds: f64 = text.split_whitespace().next().and_then(|field| field.parse().ok()).unwrap_or(0.0);

    seconds as i64
}

fn disk(ctx: &dyn Context) -> (f64, f64) {
    let Ok(out) = run(ctx, &["df", "-P", "-B1", "/"]) else {
        return (0.0, 0.0);
    };

    let lines: Vec<&str> = out.trim().split('\n').collect();
    if lines.len() < 2 {
        return (0.0, 0.0);
    }

    let fields: Vec<&str> = lines[lines.len() - 1].split_whitespace().collect();
    if fields.len() < 4 {
        return (0.0, 0.0);
    }

    (gigabytes(fields[1]), gigabytes(fields[3]))
}

fn gigabytes(bytes: &str) -> f64 {
    let Ok(value) = bytes.parse::<f64>() else {
        return 0.0;
    };

    (value / (1024.0 * 1024.0 * 1024.0) * 10.0).round() / 10.0
}
