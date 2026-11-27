use std::fs::File;
use std::io::Read;
use std::time::Duration;

use contract::ErrorCode;
use i18n::t;
use sys::Context;

use crate::{Error, Options, windows};

const VIEW_PREFIX: &str = "pupitre-view-";
const VIEW_PLACEHOLDER: &str = "placeholder";

/// The viewer turns destroy-unattached on once attached: set any earlier, tmux ends the session on the spot.
const VIEW_ARRIVAL: Duration = Duration::from_secs(60);

/// A session of its own holding only the process's window, so each viewer sizes it and sees nothing else.
pub fn attach(ctx: &dyn Context, options: &Options, window: &str) -> Result<String, Error> {
    let options = options.resolved();

    let Some(pane) = windows(ctx, &options).remove(window) else {
        return Err(Error::Refused(
            protocol::Error::new(ErrorCode::ProjectNotFound, t!("tmux.window.none", window)).with_fix(t!("tmux.window.none.fix")),
        ));
    };

    sweep_views(ctx, &options);

    let session = view_name()?;

    // cat holds the placeholder open until it is killed, so it never ends the session first.
    sys::exec(
        ctx,
        options.tmux(&[
            "new-session",
            "-d",
            "-s",
            &session,
            "-n",
            VIEW_PLACEHOLDER,
            "cat",
            ";",
            "link-window",
            "-s",
            &pane.id,
            "-t",
            &format!("={session}:"),
            ";",
            "kill-window",
            "-t",
            &format!("={session}:={VIEW_PLACEHOLDER}"),
        ]),
    )?;

    Ok(session)
}

fn view_name() -> sys::Result<String> {
    let mut random = [0u8; 4];
    File::open("/dev/urandom")?.read_exact(&mut random)?;

    Ok(format!("{VIEW_PREFIX}{}", random.iter().map(|byte| format!("{byte:02x}")).collect::<String>()))
}

/// A viewer that never came, after a lost connection or a crash, would otherwise keep its session forever.
fn sweep_views(ctx: &dyn Context, options: &Options) {
    let Ok(out) = ctx.sys().run(options.tmux(&["list-sessions", "-F", "#{session_name}|#{session_attached}|#{session_created}"])) else {
        return;
    };

    let limit = (options.now() - VIEW_ARRIVAL).unix_timestamp();

    for line in out.stdout.split('\n') {
        let fields: Vec<&str> = line.split('|').collect();
        if fields.len() != 3 || !fields[0].starts_with(VIEW_PREFIX) || fields[1] != "0" {
            continue;
        }

        match fields[2].parse::<i64>() {
            Ok(created) if created <= limit => {}
            _ => continue,
        }

        let _ = ctx.sys().run(options.tmux(&["kill-session", "-t", &format!("={}", fields[0])]));
    }
}
