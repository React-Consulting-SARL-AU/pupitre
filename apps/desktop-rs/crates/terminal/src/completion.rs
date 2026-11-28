use std::collections::{HashMap, HashSet};

use contract::schema::CompletionsResult;
use gpui::Keystroke;

const PATH_COMMANDS: [&str; 17] = [
    "cd", "ls", "cat", "less", "tail", "head", "vim", "vi", "nano", "bat", "rm", "cp", "mv",
    "mkdir", "source", "code", "zed",
];
const SEPARATORS: [&str; 4] = ["||", "&&", "|", ";"];
const MAXIMUM: usize = 10;
pub const HISTORY_KEPT: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CandidateKind {
    Command,
    Argument,
    Path,
    History,
}

impl CandidateKind {
    /// The mark the Electron list draws before each row.
    pub fn mark(self) -> &'static str {
        match self {
            Self::Command => "$",
            Self::Argument => "·",
            Self::Path => "/",
            Self::History => "↺",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// Replaces the current token, or the whole line for history.
    pub text: String,
    pub kind: CandidateKind,
    pub help: Option<String>,
}

/// The helps the app's language gives its own suggestions.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Words {
    pub agent_command: String,
    pub project: String,
    pub process: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sources {
    pub catalog: Option<CompletionsResult>,
    pub projects: Vec<String>,
    pub processes: HashMap<String, Vec<String>>,
    pub history: Vec<String>,
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CompletionState {
    pub line: String,
    pub token: String,
    pub candidates: Vec<Candidate>,
    /// `None` until the arrows enter the list: nothing is chosen for the reader.
    pub selection: Option<usize>,
    /// Inline suggestion: the rest of the latest history entry starting like the line.
    pub ghost: String,
    /// Set by Escape; nothing shows until the line changes.
    pub closed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Split {
    pub tokens: Vec<String>,
    pub token: String,
    pub position: usize,
}

/// Only the segment after the last `&&`, `||`, `|` or `;` is completed.
pub fn split(line: &str) -> Split {
    let cut = SEPARATORS
        .iter()
        .filter_map(|separator| line.rfind(separator).map(|at| at + separator.len()))
        .max()
        .unwrap_or(0);
    let segment = line[cut..].trim_start();
    let tokens: Vec<String> = segment.split_whitespace().map(str::to_owned).collect();
    let fresh = segment.is_empty() || segment.ends_with(char::is_whitespace);

    Split {
        token: if fresh {
            String::new()
        } else {
            tokens.last().cloned().unwrap_or_default()
        },
        position: if fresh {
            tokens.len()
        } else {
            tokens.len().saturating_sub(1)
        },
        tokens,
    }
}

struct Offers<'a> {
    token: &'a str,
    seen: HashSet<(CandidateKind, String)>,
    candidates: Vec<Candidate>,
}

impl Offers<'_> {
    fn add(&mut self, kind: CandidateKind, text: &str, help: Option<&str>) {
        if text == self.token || self.candidates.len() >= MAXIMUM {
            return;
        }

        if self.seen.insert((kind, text.to_owned())) {
            self.candidates.push(Candidate {
                text: text.to_owned(),
                kind,
                help: help.map(str::to_owned),
            });
        }
    }
}

fn propose_commands(where_: &Split, sources: &Sources, words: &Words, offers: &mut Offers) {
    let token = where_.token.as_str();

    if token.is_empty() {
        return;
    }

    if let Some(catalog) = sources
        .catalog
        .as_ref()
        .filter(|catalog| catalog.command.starts_with(token))
    {
        offers.add(
            CandidateKind::Command,
            &catalog.command,
            Some(&words.agent_command),
        );
    }

    for entry in &sources.history {
        if let Some(first) = entry
            .split_whitespace()
            .next()
            .filter(|first| first.starts_with(token))
        {
            offers.add(CandidateKind::Command, first, None);
        }
    }
}

fn propose_values(
    values: &[String],
    token: &str,
    project: &str,
    sources: &Sources,
    words: &Words,
    offers: &mut Offers,
) {
    for value in values {
        match value.as_str() {
            "$project" => {
                for name in sources
                    .projects
                    .iter()
                    .filter(|name| name.starts_with(token))
                {
                    offers.add(CandidateKind::Argument, name, Some(&words.project));
                }
            }
            "$process" => {
                for id in sources.processes.get(project).into_iter().flatten() {
                    if id.starts_with(token) {
                        offers.add(CandidateKind::Argument, id, Some(&words.process));
                    }
                }
            }
            plain if plain.starts_with(token) => offers.add(CandidateKind::Argument, plain, None),
            _ => {}
        }
    }
}

fn propose_grammar(where_: &Split, sources: &Sources, words: &Words, offers: &mut Offers) {
    let Some(grammar) = sources.catalog.as_ref() else {
        return;
    };

    if where_.tokens.first() != Some(&grammar.command) {
        return;
    }

    let token = where_.token.as_str();

    if where_.position == 1 {
        for sub in grammar.sub.iter().filter(|sub| sub.name.starts_with(token)) {
            offers.add(CandidateKind::Argument, &sub.name, Some(&sub.help));
        }

        return;
    }

    let values = where_
        .tokens
        .get(1)
        .and_then(|name| grammar.sub.iter().find(|sub| &sub.name == name))
        .and_then(|sub| sub.args.get(where_.position.saturating_sub(2)))
        .cloned()
        .unwrap_or_default();
    let project = where_.tokens.get(2).cloned().unwrap_or_default();

    propose_values(&values, token, &project, sources, words, offers);
}

fn wants_paths(where_: &Split) -> bool {
    let command = where_.tokens.first().map_or("", String::as_str);

    where_.position > 0 && (where_.token.contains('/') || PATH_COMMANDS.contains(&command))
}

fn propose_paths(where_: &Split, sources: &Sources, offers: &mut Offers) {
    if !wants_paths(where_) {
        return;
    }

    for path in sources
        .paths
        .iter()
        .filter(|path| path.starts_with(&where_.token))
    {
        offers.add(CandidateKind::Path, path, None);
    }
}

fn propose_history(line: &str, sources: &Sources, offers: &mut Offers) -> String {
    let mut ghost = String::new();

    for entry in sources
        .history
        .iter()
        .filter(|entry| entry.starts_with(line) && entry.len() > line.len())
    {
        if ghost.is_empty() {
            ghost = entry[line.len()..].to_owned();
        }

        offers.add(CandidateKind::History, entry, None);
    }

    ghost
}

pub fn propose(line: &str, sources: &Sources, words: &Words) -> (Vec<Candidate>, String) {
    // A list at every empty prompt would steal the arrow keys from the shell's history.
    if line.trim().is_empty() {
        return (Vec::new(), String::new());
    }

    let where_ = split(line);
    let mut offers = Offers {
        token: &where_.token,
        seen: HashSet::new(),
        candidates: Vec::new(),
    };

    if where_.position == 0 {
        propose_commands(&where_, sources, words, &mut offers);
    } else {
        propose_grammar(&where_, sources, words, &mut offers);
    }

    propose_paths(&where_, sources, &mut offers);

    let ghost = propose_history(line, sources, &mut offers);

    (offers.candidates, ghost)
}

/// What to type so the line ends on the candidate.
pub fn insertion(candidate: &Candidate, line: &str, token: &str) -> String {
    if candidate.kind == CandidateKind::History {
        return candidate
            .text
            .get(line.len()..)
            .unwrap_or_default()
            .to_owned();
    }

    let rest = candidate
        .text
        .get(token.len()..)
        .unwrap_or_default()
        .replace(' ', "\\ ");
    let folder = candidate.kind == CandidateKind::Path && candidate.text.ends_with('/');

    if folder { rest } else { format!("{rest} ") }
}

/// The folder part of a path token, when this position completes paths.
pub fn path_base(where_: &Split) -> Option<String> {
    if !wants_paths(where_) {
        return None;
    }

    Some(
        where_
            .token
            .rfind('/')
            .map_or_else(String::new, |cut| where_.token[..=cut].to_owned()),
    )
}

/// The agent's `completions` only reads under the projects root.
pub fn under_root(root: &str, dir: &str, base: &str) -> Option<String> {
    if root.is_empty() || dir.is_empty() {
        return None;
    }

    let absolute = if base.starts_with('/') {
        base.to_owned()
    } else {
        format!("{dir}/{base}")
    };
    let mut walked: Vec<&str> = Vec::new();

    for part in absolute.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                walked.pop();
            }
            part => walked.push(part),
        }
    }

    let path = format!("/{}", walked.join("/"));
    let inside = path == root || path.starts_with(&format!("{root}/"));

    inside.then(|| path[root.len()..].trim_start_matches('/').to_owned())
}

/// The history a command joins: newest first, once, bounded.
pub fn remembered(history: &[String], line: &str) -> Option<Vec<String>> {
    let command = line.trim();

    if command.is_empty() || history.first().map(String::as_str) == Some(command) {
        return None;
    }

    let mut kept = vec![command.to_owned()];

    kept.extend(history.iter().filter(|entry| *entry != command).cloned());
    kept.truncate(HISTORY_KEPT);

    Some(kept)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAction {
    Pass,
    Quiet,
    Type,
    Accept(usize),
    Ghost,
    Choose(Option<usize>),
    Dismiss { pass: bool },
}

/// Keys are only taken while something shows; otherwise Tab and the arrows stay the shell's.
pub fn key_action(state: &CompletionState, keystroke: &Keystroke) -> KeyAction {
    let modifiers = &keystroke.modifiers;
    let key = keystroke.key.as_str();
    let single = key.chars().count() == 1;

    if matches!(key, "backspace" | "delete" | "left" | "home") || (modifiers.control && single) {
        return KeyAction::Quiet;
    }

    if (single || key == "space") && !modifiers.platform {
        return KeyAction::Type;
    }

    let list = !state.closed && !state.candidates.is_empty();
    let ghost = !state.closed && !state.ghost.is_empty();
    let chosen = state.selection.filter(|_| list);

    match key {
        "down" if list => {
            let next = state
                .selection
                .map_or(0, |at| (at + 1) % state.candidates.len());

            KeyAction::Choose(Some(next))
        }
        "up" => match chosen {
            Some(at) => KeyAction::Choose(at.checked_sub(1)),
            None => KeyAction::Pass,
        },
        "right"
            if ghost
                && chosen.is_none()
                && !(modifiers.alt || modifiers.platform || modifiers.control) =>
        {
            KeyAction::Ghost
        }
        "enter" => match chosen {
            Some(at) => KeyAction::Accept(at),
            None if list || ghost => KeyAction::Dismiss { pass: true },
            None => KeyAction::Pass,
        },
        "escape" if list || ghost => KeyAction::Dismiss { pass: false },
        "tab" if !modifiers.shift && (list || ghost) => match chosen {
            Some(at) => KeyAction::Accept(at),
            None if ghost => KeyAction::Ghost,
            None => KeyAction::Accept(0),
        },
        _ => KeyAction::Pass,
    }
}

#[cfg(test)]
mod tests {
    use contract::schema::CompletionsResultSubItem;

    use super::*;

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    fn grammar() -> CompletionsResult {
        CompletionsResult {
            command: "pupitred".into(),
            sub: vec![
                CompletionsResultSubItem {
                    args: vec![strings(&["$project"])],
                    help: "démarre un projet".into(),
                    name: "up".into(),
                },
                CompletionsResultSubItem {
                    args: vec![
                        strings(&["$project"]),
                        strings(&["$process"]),
                        strings(&["--follow"]),
                    ],
                    help: "lit son journal".into(),
                    name: "logs".into(),
                },
            ],
            projects: strings(&["flyleaf-api", "atlas-web"]),
            root: "/home/dev/projects".into(),
            path: String::new(),
            paths: strings(&["flyleaf/", "atlas/"]),
        }
    }

    fn sources() -> Sources {
        let mut processes = HashMap::new();

        processes.insert("atlas-web".to_owned(), strings(&["web"]));
        processes.insert("flyleaf-api".to_owned(), strings(&["api", "worker"]));

        Sources {
            catalog: Some(grammar()),
            history: strings(&["git status", "pupitred up flyleaf-api"]),
            paths: strings(&["src/", "src/lib.ts"]),
            processes,
            projects: strings(&["flyleaf-api", "atlas-web"]),
        }
    }

    fn words() -> Words {
        Words {
            agent_command: "the agent's command".into(),
            project: "project".into(),
            process: "process".into(),
        }
    }

    fn texts(candidates: &[Candidate], kind: CandidateKind) -> Vec<&str> {
        candidates
            .iter()
            .filter(|candidate| candidate.kind == kind)
            .map(|candidate| candidate.text.as_str())
            .collect()
    }

    #[test]
    fn looks_only_at_the_last_command_on_the_line() {
        let where_ = split("cd atlas && pupitred up ");

        assert_eq!(where_.position, 2);
        assert_eq!(where_.token, "");
        assert_eq!(where_.tokens, ["pupitred", "up"]);
    }

    #[test]
    fn offers_nothing_on_an_empty_line_and_the_agents_command_first() {
        assert!(propose("   ", &sources(), &words()).0.is_empty());

        let (candidates, _) = propose("pup", &sources(), &words());

        assert_eq!(candidates[0].text, "pupitred");
        assert_eq!(candidates[0].kind, CandidateKind::Command);
        assert_eq!(candidates[0].help.as_deref(), Some("the agent's command"));
    }

    #[test]
    fn offers_the_grammars_subcommands_projects_and_processes() {
        let (subs, _) = propose("pupitred ", &sources(), &words());

        assert_eq!(texts(&subs, CandidateKind::Argument), ["up", "logs"]);
        assert_eq!(subs[0].help.as_deref(), Some("démarre un projet"));

        let (projects, _) = propose("pupitred up ", &sources(), &words());

        assert_eq!(
            texts(&projects, CandidateKind::Argument),
            ["flyleaf-api", "atlas-web"]
        );
        assert_eq!(projects[0].help.as_deref(), Some("project"));

        let (processes, _) = propose("pupitred logs flyleaf-api ", &sources(), &words());

        assert_eq!(
            texts(&processes, CandidateKind::Argument),
            ["api", "worker"]
        );
        assert_eq!(processes[0].help.as_deref(), Some("process"));
        assert!(
            texts(
                &propose("pupitred logs ghost ", &sources(), &words()).0,
                CandidateKind::Argument
            )
            .is_empty()
        );
    }

    #[test]
    fn offers_paths_a_ghost_from_history_and_never_the_token_typed() {
        let (paths, _) = propose("cat src/", &sources(), &words());

        assert!(texts(&paths, CandidateKind::Path).contains(&"src/lib.ts"));
        assert_eq!(propose("git st", &sources(), &words()).1, "atus");

        let (typed, _) = propose("pupitred up flyleaf-api", &sources(), &words());

        assert!(
            !typed
                .iter()
                .any(|candidate| candidate.text == "flyleaf-api")
        );
    }

    #[test]
    fn asks_only_under_the_projects_root() {
        let root = "/home/dev/projects";

        assert_eq!(
            under_root(root, "/home/dev/projects/flyleaf", "api/").as_deref(),
            Some("flyleaf/api")
        );
        assert_eq!(under_root(root, root, "").as_deref(), Some(""));
        assert_eq!(
            under_root(root, "/tmp", "/home/dev/projects/atlas/").as_deref(),
            Some("atlas")
        );
        assert_eq!(under_root(root, "/etc", ""), None);
        assert_eq!(
            under_root(root, "/home/dev/projects/flyleaf", "../../../"),
            None
        );
    }

    #[test]
    fn inserts_a_folder_without_a_space_and_the_rest_of_a_history_line() {
        let folder = Candidate {
            text: "src/".into(),
            kind: CandidateKind::Path,
            help: None,
        };
        let history = Candidate {
            text: "git status".into(),
            kind: CandidateKind::History,
            help: None,
        };

        assert_eq!(insertion(&folder, "cat sr", "sr"), "c/");
        assert_eq!(insertion(&history, "git st", "st"), "atus");
    }

    fn shown() -> CompletionState {
        let history = |text: &str| Candidate {
            text: text.into(),
            kind: CandidateKind::History,
            help: None,
        };

        CompletionState {
            candidates: vec![history("echo commit"), history("echo status")],
            ghost: " commit".into(),
            line: "echo".into(),
            token: "echo".into(),
            ..CompletionState::default()
        }
    }

    fn key(text: &'static str) -> Keystroke {
        Keystroke::parse(text).expect("a keystroke")
    }

    #[test]
    fn chooses_nothing_for_the_reader_and_hushes_on_editing_keys() {
        assert_eq!(
            key_action(&shown(), &key("enter")),
            KeyAction::Dismiss { pass: true }
        );

        for name in ["backspace", "delete", "left", "home", "ctrl-w"] {
            assert_eq!(key_action(&shown(), &key(name)), KeyAction::Quiet);
        }

        assert_eq!(
            key_action(&CompletionState::default(), &key("o")),
            KeyAction::Type
        );
    }

    #[test]
    fn walks_the_list_with_the_arrows_and_takes_with_enter_or_tab() {
        let chosen = CompletionState {
            selection: Some(1),
            ..shown()
        };

        assert_eq!(
            key_action(&shown(), &key("down")),
            KeyAction::Choose(Some(0))
        );
        assert_eq!(key_action(&shown(), &key("up")), KeyAction::Pass);
        assert_eq!(
            key_action(
                &CompletionState {
                    selection: Some(0),
                    ..shown()
                },
                &key("up")
            ),
            KeyAction::Choose(None)
        );
        assert_eq!(key_action(&chosen, &key("enter")), KeyAction::Accept(1));
        assert_eq!(key_action(&chosen, &key("tab")), KeyAction::Accept(1));
        assert_eq!(key_action(&shown(), &key("tab")), KeyAction::Ghost);
        assert_eq!(
            key_action(
                &CompletionState {
                    ghost: String::new(),
                    ..shown()
                },
                &key("tab")
            ),
            KeyAction::Accept(0)
        );
        assert_eq!(key_action(&shown(), &key("right")), KeyAction::Ghost);
        assert_eq!(
            key_action(
                &CompletionState {
                    selection: Some(0),
                    ..shown()
                },
                &key("right")
            ),
            KeyAction::Pass
        );
    }

    #[test]
    fn gives_every_key_back_to_the_shell_when_nothing_shows() {
        for name in ["tab", "up", "down", "right", "escape"] {
            assert_eq!(
                key_action(&CompletionState::default(), &key(name)),
                KeyAction::Pass
            );
        }
    }

    #[test]
    fn remembers_commands_newest_first_and_once() {
        let history = strings(&["git status", "ls"]);

        assert_eq!(
            remembered(&history, " ls "),
            Some(strings(&["ls", "git status"]))
        );
        assert_eq!(remembered(&history, "git status"), None);
        assert_eq!(remembered(&history, "  "), None);
    }
}
