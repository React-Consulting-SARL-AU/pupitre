use crate::Context;

const OS_RELEASE_PATH: &str = "/etc/os-release";
const MEM_INFO_PATH: &str = "/proc/meminfo";

pub const DEFAULT_CODENAME: &str = "noble";

pub fn codename(ctx: &dyn Context) -> String {
    let Ok(raw) = ctx.sys().read_file(OS_RELEASE_PATH) else {
        return DEFAULT_CODENAME.to_string();
    };

    String::from_utf8_lossy(&raw)
        .split('\n')
        .filter_map(|line| line.strip_prefix("VERSION_CODENAME="))
        .map(|value| value.trim().trim_matches('"'))
        .find(|codename| !codename.is_empty())
        .unwrap_or(DEFAULT_CODENAME)
        .to_string()
}

/// None when meminfo is missing or does not say.
pub fn mem_total_kb(ctx: &dyn Context) -> Option<i64> {
    let raw = ctx.sys().read_file(MEM_INFO_PATH).ok()?;
    let text = String::from_utf8_lossy(&raw);

    let line = text.split('\n').find(|line| {
        let fields: Vec<&str> = line.split_whitespace().collect();

        fields.len() >= 2 && fields[0] == "MemTotal:"
    })?;

    line.split_whitespace().nth(1)?.parse().ok()
}

#[cfg(test)]
mod tests;
