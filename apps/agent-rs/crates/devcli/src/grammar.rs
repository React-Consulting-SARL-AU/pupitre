use contract::SubCommand;
use i18n::t;

pub const COMMAND: &str = "dev";

/// The app replaces it with the projects the same answer carries.
pub const PROJECT_TOKEN: &str = "$project";

/// The app replaces it with the processes of the project typed before it.
pub const PROCESS_TOKEN: &str = "$process";

pub const BINARY: &str = "/usr/local/bin/pupitred";
pub const LINK: &str = "/usr/local/bin/dev";

pub const JSON_FLAG: &str = "--json";
pub const FOLLOW_FLAG: &str = "-f";

fn verb(name: &str, help: String, args: &[&[&str]]) -> SubCommand {
    let args = args.iter().map(|choices| choices.iter().map(|choice| choice.to_string()).collect()).collect();

    SubCommand { name: name.to_string(), help, args: Some(args) }
}

pub fn grammar() -> Vec<SubCommand> {
    let driving: &[&[&str]] = &[&[PROJECT_TOKEN, "all"], &[PROCESS_TOKEN, JSON_FLAG]];

    vec![
        verb("up", t!("devcli.up.help"), driving),
        verb("down", t!("devcli.down.help"), driving),
        verb("restart", t!("devcli.restart.help"), driving),
        verb("status", t!("devcli.status.help"), &[&[JSON_FLAG]]),
        verb("logs", t!("devcli.logs.help"), &[&[PROJECT_TOKEN], &[PROCESS_TOKEN], &[FOLLOW_FLAG, JSON_FLAG]]),
        verb("sync", t!("devcli.sync.help"), &[&[PROJECT_TOKEN], &[JSON_FLAG]]),
        verb("attach", t!("devcli.attach.help"), &[&[PROJECT_TOKEN], &[PROCESS_TOKEN, JSON_FLAG]]),
        verb("branch", t!("devcli.branch.help"), &[&[PROJECT_TOKEN], &[JSON_FLAG]]),
        verb("db", t!("devcli.db.help"), &[&["url", "shell", "dump", "import"], &["mysql", "postgres", "mongodb"], &[JSON_FLAG]]),
        verb("doctor", t!("devcli.doctor.help"), &[&[JSON_FLAG]]),
        verb("backup", t!("devcli.backup.help"), &[&["now", "status"], &[JSON_FLAG]]),
    ]
}

/// The terminal's forms: the grammar the app completes knows nothing of `-n` nor of a second positional.
fn form(verb: &str) -> &'static str {
    match verb {
        "up" | "down" | "restart" => "<project|all> [process]",
        "logs" => "<project> <process> [-f] [-n N]",
        "sync" => "<project>",
        "attach" => "<project> [process]",
        "branch" => "[project] [branch]",
        "db" => "<url|shell|dump|import> [engine]",
        "backup" => "<now|status>",
        _ => "",
    }
}

pub fn usage() -> String {
    let mut lines = format!("{}\n\n", t!("devcli.usage"));

    for verb in grammar() {
        let shape = format!("{} {}", verb.name, form(&verb.name));

        lines.push_str(&gocompat::sprintf!("  %-35s %s\n", shape.trim(), verb.help));
    }

    lines.push_str(&format!("\n{}\n", t!("devcli.usage.json")));

    lines
}
