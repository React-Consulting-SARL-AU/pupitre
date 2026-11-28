use std::fs;
use std::path::{Path, PathBuf};

/// The transcripts and fixtures the Go agent 2.7.0 recorded, kept in the layout its tree had: the agent is held to them.
pub fn testdata() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata")
}

/// The schema and the fixtures `bun run contracts:export` writes from `packages/shared`.
pub fn contract() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contract")
}

/// Every `*.jsonl` of a recorded folder, sorted, relative to `testdata()`.
pub fn transcripts(folder: &str) -> Vec<PathBuf> {
    let dir = testdata().join(folder);
    let Ok(entries) = fs::read_dir(&dir) else {
        panic!("no transcripts in {}", dir.display());
    };

    let mut paths: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "jsonl"))
        .collect();
    paths.sort();

    paths
}

/// A transcript: `> ` requests, `$ ` raw stdin lines, `< ` expected outputs, `@key value` directives, `#` comments.
#[derive(Debug, Default)]
pub struct Transcript {
    pub path: PathBuf,
    pub directives: Vec<(String, String)>,
    pub input: Vec<String>,
    pub expected: Vec<String>,
}

impl Transcript {
    pub fn read(path: &Path) -> Transcript {
        let raw = fs::read_to_string(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        let mut transcript = Transcript { path: path.to_path_buf(), ..Default::default() };

        for line in raw.split('\n') {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }

            if let Some(directive) = line.strip_prefix('@') {
                let (key, value) = directive.split_once(' ').unwrap_or((directive, ""));
                transcript.directives.push((key.to_string(), value.to_string()));
            } else if let Some(input) = line.strip_prefix("> ").or_else(|| line.strip_prefix("$ ")) {
                transcript.input.push(input.to_string());
            } else if let Some(output) = line.strip_prefix("< ") {
                transcript.expected.push(output.to_string());
            } else {
                panic!("{}: unexpected line {line:?}", path.display());
            }
        }

        transcript
    }

    pub fn directive(&self, key: &str) -> Option<&str> {
        self.directives.iter().rev().find(|(name, _)| name == key).map(|(_, value)| value.as_str())
    }

    pub fn name(&self) -> String {
        self.path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_recorded_transcripts_are_where_the_tests_read_them() {
        let paths = transcripts("internal/protocol/testdata");
        assert!(!paths.is_empty());

        let transcript = Transcript::read(paths.iter().find(|path| path.ends_with("restricted.jsonl")).unwrap());

        assert_eq!(transcript.directive("license"), Some("restricted"));
        assert!(!transcript.input.is_empty() && !transcript.expected.is_empty());
    }
}
