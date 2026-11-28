/// Go's path.Base: the last element, trailing slashes dropped, "." for nothing.
pub(crate) fn base(path: &str) -> &str {
    if path.is_empty() {
        return ".";
    }

    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        return "/";
    }

    trimmed.rsplit('/').next().unwrap_or(trimmed)
}

/// Go's path.Dir: everything up to the last slash, cleaned.
pub(crate) fn dir(path: &str) -> String {
    let parent = path.rfind('/').map_or("", |at| &path[..=at]);

    clean(parent)
}

/// Go's path.Clean, lexically: no empty or "." element, each ".." taking out the element before it.
fn clean(path: &str) -> String {
    let rooted = path.starts_with('/');
    let mut kept: Vec<&str> = Vec::new();

    for element in path.split('/') {
        match element {
            "" | "." => {}
            ".." if kept.last().is_some_and(|last| *last != "..") => {
                kept.pop();
            }
            ".." if rooted => {}
            _ => kept.push(element),
        }
    }

    let joined = kept.join("/");

    match (rooted, joined.is_empty()) {
        (true, _) => format!("/{joined}"),
        (false, true) => ".".into(),
        (false, false) => joined,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_and_dir_read_a_path_as_go_does() {
        for (path, want) in [("/a/b/2.1.0", "2.1.0"), ("/a/b/", "b"), ("", "."), ("/", "/"), ("name", "name")] {
            assert_eq!(base(path), want, "base({path:?})");
        }

        for (path, want) in [("/a/b/c", "/a/b"), ("c", "."), ("/c", "/"), ("a/b/../c", "a"), ("../x/y", "../x"), ("/a//b/", "/a/b")] {
            assert_eq!(dir(path), want, "dir({path:?})");
        }
    }
}
