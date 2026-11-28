/// filepath.Clean.
pub fn clean(path: &str) -> String {
    if path.is_empty() {
        return ".".to_string();
    }

    let bytes = path.as_bytes();
    let rooted = bytes[0] == b'/';
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut read = 0;
    let mut dotdot = 0;

    if rooted {
        out.push(b'/');
        read = 1;
        dotdot = 1;
    }

    while read < bytes.len() {
        let rest = &bytes[read..];

        if rest[0] == b'/' || (rest[0] == b'.' && (rest.len() == 1 || rest[1] == b'/')) {
            read += 1;
        } else if rest.starts_with(b"..") && (rest.len() == 2 || rest[2] == b'/') {
            read += 2;

            if out.len() > dotdot {
                let mut write = out.len() - 1;
                while write > dotdot && out[write] != b'/' {
                    write -= 1;
                }

                out.truncate(write);
            } else if !rooted {
                if !out.is_empty() {
                    out.push(b'/');
                }

                out.extend_from_slice(b"..");
                dotdot = out.len();
            }
        } else {
            if (rooted && out.len() != 1) || (!rooted && !out.is_empty()) {
                out.push(b'/');
            }

            while read < bytes.len() && bytes[read] != b'/' {
                out.push(bytes[read]);
                read += 1;
            }
        }
    }

    if out.is_empty() {
        return ".".to_string();
    }

    String::from_utf8(out).unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned())
}

/// filepath.Join.
pub fn join(parts: &[&str]) -> String {
    let kept: Vec<&str> = parts.iter().copied().filter(|part| !part.is_empty()).collect();
    if kept.is_empty() {
        return String::new();
    }

    clean(&kept.join("/"))
}

/// filepath.Dir.
pub fn dir(path: &str) -> String {
    let cut = path.rfind('/').map_or(0, |at| at + 1);

    clean(&path[..cut])
}

/// filepath.Base.
pub fn base(path: &str) -> String {
    if path.is_empty() {
        return ".".to_string();
    }

    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        return "/".to_string();
    }

    trimmed.rsplit('/').next().unwrap_or(trimmed).to_string()
}

pub(crate) fn is_abs(path: &str) -> bool {
    path.starts_with('/')
}

/// os.joinPath, which names what an os.Root opens.
pub(crate) fn join_path(dir: &str, name: &str) -> String {
    if dir.ends_with('/') {
        return format!("{dir}{name}");
    }

    format!("{dir}/{name}")
}

/// The root itself is "." for os.Root, which reads no other name for it.
pub(crate) fn inside(rel: &str) -> String {
    if rel.is_empty() || rel == "/" {
        return ".".to_string();
    }

    clean(rel)
}

/// fs.ValidPath.
pub(crate) fn valid(name: &str) -> bool {
    if name == "." {
        return true;
    }

    name.split('/').all(|element| !element.is_empty() && element != "." && element != "..")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_clean_and_split_as_go_does() {
        for (raw, cleaned) in [
            ("", "."),
            ("a/b/../c", "a/c"),
            ("/../x", "/x"),
            ("../../a", "../../a"),
            ("a/../..", ".."),
            ("//a//b/./", "/a/b"),
            ("a/b/..", "a"),
            ("/", "/"),
        ] {
            assert_eq!(clean(raw), cleaned, "{raw}");
        }

        assert_eq!(join(&["", "a", "", "b/../c"]), "a/c");
        assert_eq!(join(&["", ""]), "");
        assert_eq!((dir("a/b"), dir("a"), dir("/a"), dir("/")), ("a".into(), ".".into(), "/".into(), "/".into()));
        assert_eq!((base("a/b/"), base("/"), base(""), base("x")), ("b".into(), "/".into(), ".".into(), "x".into()));
        assert_eq!((join_path("/", "home"), join_path("/home", "dev")), ("/home".into(), "/home/dev".into()));
        assert!(valid(".") && valid("a/b") && !valid("../a") && !valid("/a") && !valid("a/") && !valid(""));
        assert_eq!((inside(""), inside("/"), inside("a/./b")), (".".into(), ".".into(), "a/b".into()));
    }
}
