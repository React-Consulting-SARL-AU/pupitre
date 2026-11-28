use contract::{FORMAT_PATH, FORMAT_PORT, FORMAT_TIMEZONE, FieldProblem, PROBLEM_FORMAT};
use i18n::t;

use crate::Context;
use crate::context::as_int;

const ZONEINFO: &str = "/usr/share/zoneinfo/";

/// The installed module's own port is not taken: a change to any other field keeps it.
pub fn port_taken(ctx: &Context, key: &str) -> Option<FieldProblem> {
    let port = ctx.int(key);
    if port <= 0 || port == as_int(&ctx.held(key)) || !sys::net::listening(ctx).has(port) {
        return None;
    }

    Some(problem(ctx, key, FORMAT_PORT, t!("field.port.taken", port.to_string())))
}

/// A path that exists but is not a directory: nothing could be cloned into it.
pub fn directory_occupied(ctx: &Context, key: &str) -> Option<FieldProblem> {
    let path = ctx.string(key).trim().to_string();
    if path.is_empty() {
        return None;
    }

    match ctx.sys().read_dir(&path) {
        Ok(_) => return None,
        Err(_) if !matches!(ctx.sys().exists(&path), Ok(true)) => return None,
        Err(_) => {}
    }

    Some(problem(ctx, key, FORMAT_PATH, t!("field.path.occupied", path.as_str())))
}

pub fn timezone_unknown(ctx: &Context, key: &str) -> Option<FieldProblem> {
    let zone = ctx.string(key).trim().to_string();
    if zone.is_empty() {
        return None;
    }

    if !matches!(ctx.sys().exists(&format!("{ZONEINFO}{zone}")), Ok(false)) {
        return None;
    }

    Some(problem(ctx, key, FORMAT_TIMEZONE, t!("field.timezone.unknown", zone.as_str())))
}

pub fn problems(found: impl IntoIterator<Item = Option<FieldProblem>>) -> Vec<FieldProblem> {
    found.into_iter().flatten().collect()
}

fn problem(ctx: &Context, key: &str, expected: &str, message: String) -> FieldProblem {
    FieldProblem {
        module: ctx.module().to_string(),
        field: key.to_string(),
        code: PROBLEM_FORMAT.to_string(),
        expected: expected.to_string(),
        message,
    }
}
