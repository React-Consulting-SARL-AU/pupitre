pub mod context;
pub mod errno;
pub mod fmt;
pub mod json;
pub mod regex;
pub mod time;
pub mod utf8;

/// `runtime.GOARCH`: the name the platform and the release signature know this architecture by.
pub fn goarch() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_architecture_is_named_as_go_names_it() {
        assert!(["amd64", "arm64"].contains(&super::goarch()) || !["x86_64", "aarch64"].contains(&std::env::consts::ARCH));
    }
}
