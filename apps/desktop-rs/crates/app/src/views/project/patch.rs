use std::rc::Rc;

use contract::schema::ProjectDiffResult;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    Meta,
    Hunk,
    Add,
    Remove,
    Context,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatchRow {
    pub kind: RowKind,
    pub text: String,
    pub before: Option<u64>,
    pub after: Option<u64>,
}

/// A diff as read, with its rows parsed once rather than on every frame.
pub struct ReadDiff {
    pub diff: ProjectDiffResult,
    pub rows: Rc<Vec<PatchRow>>,
}

impl ReadDiff {
    pub fn new(diff: ProjectDiffResult) -> Self {
        let rows = Rc::new(parse_patch(&diff.patch));

        Self { diff, rows }
    }
}

fn meta(text: &str) -> PatchRow {
    PatchRow {
        kind: RowKind::Meta,
        text: text.to_owned(),
        before: None,
        after: None,
    }
}

/// `@@ -12,7 +12,9 @@` gives where both sides start.
fn hunk_start(line: &str) -> Option<(u64, u64)> {
    let rest = line.strip_prefix("@@ -")?;
    let (before, rest) = rest.split_once(' ')?;
    let after = rest.strip_prefix('+')?.split_once(' ')?.0;
    let start = |side: &str| side.split(',').next()?.parse().ok();

    rest.split_once(" @@")?;

    Some((start(before)?, start(after)?))
}

pub fn parse_patch(patch: &str) -> Vec<PatchRow> {
    let mut rows = Vec::new();
    let (mut before, mut after) = (0, 0);
    let mut in_hunk = false;

    for line in patch.split('\n') {
        if let Some((from, to)) = hunk_start(line) {
            before = from;
            after = to;
            in_hunk = true;
            rows.push(PatchRow {
                kind: RowKind::Hunk,
                ..meta(line)
            });

            continue;
        }

        if !in_hunk {
            if !line.is_empty() {
                rows.push(meta(line));
            }

            continue;
        }

        if let Some(text) = line.strip_prefix('+') {
            rows.push(PatchRow {
                kind: RowKind::Add,
                text: text.to_owned(),
                before: None,
                after: Some(after),
            });
            after += 1;
        } else if let Some(text) = line.strip_prefix('-') {
            rows.push(PatchRow {
                kind: RowKind::Remove,
                text: text.to_owned(),
                before: Some(before),
                after: None,
            });
            before += 1;
        } else if line.starts_with('\\') {
            // "\ No newline at end of file" is git's own note, not a line of content.
            rows.push(meta(line));
        } else if !line.is_empty() || !rows.is_empty() {
            rows.push(PatchRow {
                kind: RowKind::Context,
                text: line.strip_prefix(' ').unwrap_or(line).to_owned(),
                before: Some(before),
                after: Some(after),
            });
            before += 1;
            after += 1;
        }
    }

    // A trailing empty context row is the split artefact, not a line of the file.
    if rows
        .last()
        .is_some_and(|last| last.kind == RowKind::Context && last.text.is_empty())
    {
        rows.pop();
    }

    rows
}

/// The file name first and the folder after it, so a deep folder never eats the word that tells rows apart.
pub fn split_path(path: &str) -> (&str, &str) {
    match path.rfind('/') {
        Some(cut) => (&path[..cut], &path[cut + 1..]),
        None => ("", path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_patch_numbers_both_sides_of_each_hunk() {
        let rows = parse_patch(
            "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -3,2 +3,3 @@ fn\n keep\n-old\n+new\n+more\n\\ No newline at end of file\n",
        );
        let kinds: Vec<RowKind> = rows.iter().map(|row| row.kind).collect();

        assert_eq!(
            kinds,
            vec![
                RowKind::Meta,
                RowKind::Meta,
                RowKind::Meta,
                RowKind::Hunk,
                RowKind::Context,
                RowKind::Remove,
                RowKind::Add,
                RowKind::Add,
                RowKind::Meta,
            ]
        );
        assert_eq!((rows[4].before, rows[4].after), (Some(3), Some(3)));
        assert_eq!(rows[5].before, Some(4));
        assert_eq!(rows[7].after, Some(5));
        assert_eq!(rows[6].text, "new");
    }

    #[test]
    fn a_path_splits_into_folder_and_name() {
        assert_eq!(split_path("src/lib/a.rs"), ("src/lib", "a.rs"));
        assert_eq!(split_path("README.md"), ("", "README.md"));
    }
}
