//! Paths are relative to the agent's root, and the empty string names the root itself.

use std::cmp::Ordering;

use contract::schema::{FsListResultEntriesItem as Entry, FsStatResultKind as Kind};
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Name,
    Date,
}

impl Sort {
    pub const ALL: [Self; 2] = [Self::Name, Self::Date];

    pub fn slug(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Date => "date",
        }
    }

    pub fn parse(slug: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|sort| sort.slug() == slug)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Markdown,
    Svg,
}

pub fn under(path: &str, name: &str) -> String {
    match (path.is_empty(), name.is_empty()) {
        (true, _) => name.to_owned(),
        (false, true) => path.to_owned(),
        (false, false) => format!("{path}/{name}"),
    }
}

pub fn crumbs(path: &str) -> Vec<&str> {
    if path.is_empty() {
        Vec::new()
    } else {
        path.split('/').collect()
    }
}

pub fn parent_of(path: &str) -> String {
    let crumbs = crumbs(path);

    crumbs[..crumbs.len().saturating_sub(1)].join("/")
}

pub fn name_of(path: &str) -> &str {
    crumbs(path).last().copied().unwrap_or_default()
}

/// `path` relative to `root`, or nothing when it lies outside.
pub fn within(root: &str, path: &str) -> Option<String> {
    if root.is_empty() {
        return Some(path.to_owned());
    }

    if path == root {
        return Some(String::new());
    }

    path.strip_prefix(root)
        .and_then(|rest| rest.strip_prefix('/'))
        .map(str::to_owned)
}

pub fn absolute_of(root: &str, path: &str) -> String {
    if path.is_empty() {
        root.to_owned()
    } else {
        format!("{root}/{path}")
    }
}

pub fn dirname_of(absolute: &str) -> &str {
    match absolute.rfind('/') {
        Some(at) if at > 0 => &absolute[..at],
        _ => "/",
    }
}

pub fn is_hidden(name: &str) -> bool {
    name.starts_with('.')
}

fn folded(text: &str) -> String {
    text.nfd()
        .filter(|letter| !is_combining_mark(*letter))
        .flat_map(char::to_lowercase)
        .collect()
}

/// Numbers compare as numbers, as `localeCompare` with `numeric` does; both names come `folded`, without case or accent.
fn natural(left: &str, right: &str) -> Ordering {
    let (mut left, mut right) = (left.chars().peekable(), right.chars().peekable());

    loop {
        match (left.peek().copied(), right.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(a), Some(b)) if a.is_ascii_digit() && b.is_ascii_digit() => {
                let number = |chars: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut digits = String::new();

                    while let Some(digit) = chars.next_if(char::is_ascii_digit) {
                        digits.push(digit);
                    }

                    digits.trim_start_matches('0').to_owned()
                };
                let (a, b) = (number(&mut left), number(&mut right));
                let order = a.len().cmp(&b.len()).then_with(|| a.cmp(&b));

                if order != Ordering::Equal {
                    return order;
                }
            }
            (Some(a), Some(b)) => {
                if a != b {
                    return a.cmp(&b);
                }

                left.next();
                right.next();
            }
        }
    }
}

/// Folders first, then by name or by most recent; hidden entries only when asked.
pub fn sorted(entries: &[Entry], sort: Sort, hidden: bool) -> Vec<&Entry> {
    let mut kept: Vec<(String, &Entry)> = entries
        .iter()
        .filter(|entry| hidden || !is_hidden(&entry.name))
        .map(|entry| (folded(&entry.name), entry))
        .collect();

    kept.sort_by(|(left_name, left), (right_name, right)| {
        let folder = |entry: &Entry| entry.kind == Kind::Dir;
        let by_name = || natural(left_name, right_name);

        folder(right).cmp(&folder(left)).then_with(|| match sort {
            Sort::Name => by_name(),
            Sort::Date => right.modified_at.cmp(&left.modified_at).then_with(by_name),
        })
    });

    kept.into_iter().map(|(_, entry)| entry).collect()
}

pub fn concealed(entries: &[Entry]) -> usize {
    entries
        .iter()
        .filter(|entry| is_hidden(&entry.name))
        .count()
}

pub fn rendered_form(path: &str) -> Option<Form> {
    let name = name_of(path);
    let dot = name.rfind('.').filter(|at| *at > 0)?;

    match name[dot + 1..].to_lowercase().as_str() {
        "md" | "markdown" => Some(Form::Markdown),
        "svg" => Some(Form::Svg),
        _ => None,
    }
}

pub fn is_entry_name(value: &str) -> bool {
    !value.is_empty() && !value.contains(['/', '\0']) && value != "." && value != ".."
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, kind: Kind, modified_at: &str) -> Entry {
        Entry {
            kind,
            mode: "0644".to_owned(),
            modified_at: modified_at.to_owned(),
            name: name.to_owned(),
            size_bytes: 10,
        }
    }

    #[test]
    fn paths_join_and_split_from_the_root() {
        assert_eq!(under("", "projects"), "projects");
        assert_eq!(under("projects", "atlas"), "projects/atlas");
        assert_eq!(crumbs(""), Vec::<&str>::new());
        assert_eq!(parent_of("projects/atlas/src"), "projects/atlas");
        assert_eq!(parent_of("projects"), "");
        assert_eq!(name_of("projects/atlas/.env"), ".env");
        assert_eq!(absolute_of("/home/dev", ""), "/home/dev");
        assert_eq!(absolute_of("/home/dev", "projects"), "/home/dev/projects");
        assert_eq!(dirname_of("/home/dev/projects"), "/home/dev");
        assert_eq!(dirname_of("/projects"), "/");
    }

    #[test]
    fn a_path_is_within_its_root_or_refused() {
        assert_eq!(within("", "a/b"), Some("a/b".to_owned()));
        assert_eq!(within("projects", "projects"), Some(String::new()));
        assert_eq!(
            within("projects", "projects/atlas"),
            Some("atlas".to_owned())
        );
        assert_eq!(within("projects", "projectsX/atlas"), None);
        assert_eq!(within("projects", "home"), None);
    }

    #[test]
    fn folders_come_first_then_the_chosen_order() {
        let entries = vec![
            entry("b10.txt", Kind::File, "2026-09-03T00:00:00Z"),
            entry("b9.txt", Kind::File, "2026-09-01T00:00:00Z"),
            entry("src", Kind::Dir, "2026-08-01T00:00:00Z"),
            entry(".env", Kind::File, "2026-09-05T00:00:00Z"),
            entry("Éclair", Kind::File, "2026-09-02T00:00:00Z"),
        ];
        let names = |sort, hidden| {
            sorted(&entries, sort, hidden)
                .iter()
                .map(|entry| entry.name.clone())
                .collect::<Vec<_>>()
        };

        assert_eq!(
            names(Sort::Name, false),
            ["src", "b9.txt", "b10.txt", "Éclair"]
        );
        assert_eq!(
            names(Sort::Date, true),
            ["src", ".env", "b10.txt", "Éclair", "b9.txt"]
        );
        assert_eq!(concealed(&entries), 1);
    }

    #[test]
    fn markdown_and_svg_have_a_rendered_form() {
        assert_eq!(rendered_form("docs/README.MD"), Some(Form::Markdown));
        assert_eq!(rendered_form("logo.svg"), Some(Form::Svg));
        assert_eq!(rendered_form(".md"), None);
        assert_eq!(rendered_form("main.rs"), None);
    }

    #[test]
    fn a_name_holds_no_slash_and_is_neither_dot_nor_dot_dot() {
        assert!(is_entry_name("notes.md"));
        assert!(!is_entry_name("a/b"));
        assert!(!is_entry_name(".."));
        assert!(!is_entry_name(""));
    }

    #[test]
    fn a_sort_reads_back_from_its_slug() {
        assert_eq!(Sort::parse("date"), Some(Sort::Date));
        assert_eq!(Sort::parse("size"), None);
    }
}
