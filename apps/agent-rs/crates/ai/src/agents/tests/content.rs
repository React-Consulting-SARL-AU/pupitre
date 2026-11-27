use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::Regex;

use super::super::context::machine_context;
use super::super::{PREFERENCES, SKILLS, SUBAGENTS};

static CODE_SPAN: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must("`([^`\n]+)`"));
static COMMAND_SEPARATOR: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must(r"\|\||&&|[|;(]"));

const DEV_FLAGS: [&str; 5] = [devcli::JSON_FLAG, devcli::FOLLOW_FLAG, "--follow", "-n", "--lines"];

/// Markdown code: inline spans, fenced blocks, and indented blocks, which only open after a blank line.
fn code_texts(markdown: &str) -> Vec<String> {
    let mut texts = Vec::new();
    let (mut fenced, mut indented, mut blank) = (false, false, true);

    for line in markdown.split('\n') {
        let trimmed = line.trim();

        if trimmed.starts_with("```") {
            fenced = !fenced;
        } else if fenced {
            texts.push(trimmed.to_string());
        } else if !trimmed.is_empty() && (line.starts_with("    ") || line.starts_with('\t')) && (blank || indented) {
            indented = true;
            texts.push(trimmed.to_string());
        } else {
            indented = indented && trimmed.is_empty();
            texts.extend(CODE_SPAN.captures_iter(line).map(|span| span[1].to_string()));
        }

        blank = trimmed.is_empty();
    }

    texts
}

fn dev_commands(text: &str) -> Vec<Vec<String>> {
    let mut commands = Vec::new();

    for segment in COMMAND_SEPARATOR.split(text) {
        let segment = segment.trim();
        let mut words: Vec<&str> = segment.strip_prefix("$ ").unwrap_or(segment).split_whitespace().collect();

        if words.first() == Some(&"sudo") {
            words.remove(0);

            while words.first().is_some_and(|word| word.starts_with('-')) {
                words.remove(0);
            }
        }

        if words.len() > 1 && words[0] == "pupitred" {
            words.remove(0);
        }

        if words.first() == Some(&devcli::COMMAND) {
            commands.push(words[1..].iter().map(|word| word.to_string()).collect());
        }
    }

    commands
}

fn placeholder(word: &str) -> bool {
    word.starts_with('<') || word.starts_with('[')
}

fn literal_choices(choices: &[String]) -> bool {
    !choices.is_empty() && choices.iter().all(|choice| !choice.starts_with('$') && !choice.starts_with('-'))
}

fn unknown_dev_commands(markdown: &str) -> Vec<String> {
    let verbs: BTreeMap<String, Vec<String>> = devcli::grammar()
        .into_iter()
        .map(|verb| (verb.name, verb.args.and_then(|args| args.into_iter().next()).unwrap_or_default()))
        .collect();

    let mut unknown = Vec::new();

    for text in code_texts(markdown) {
        for words in dev_commands(&text) {
            let Some(first) = words.first() else {
                continue;
            };

            if placeholder(first) {
                continue;
            }

            let Some(choices) = verbs.get(first) else {
                unknown.push(text.clone());
                continue;
            };

            let second = words.get(1).filter(|word| !placeholder(word) && !word.starts_with('-'));
            if second.is_some_and(|word| literal_choices(choices) && !choices.contains(word)) {
                unknown.push(text.clone());
                continue;
            }

            if words[1..].iter().any(|word| word.starts_with('-') && !DEV_FLAGS.contains(&word.as_str())) {
                unknown.push(text.clone());
            }
        }
    }

    unknown
}

#[test]
fn the_checker_catches_a_dev_command_the_grammar_refuses() {
    let sample = [
        "Run `dev status --json` or `dev logs <project> -f`.",
        "",
        "    dev up all",
        "    dev snapshot",
        "",
        "```",
        "echo row | dev project add",
        "sudo pupitred dev backup run",
        "dev db url --verbose",
        "```",
        "Then `bun run dev --host 127.0.0.1` and `next dev -p 3000`.",
    ]
    .join("\n");

    assert_eq!(
        unknown_dev_commands(&sample),
        ["dev snapshot", "echo row | dev project add", "sudo pupitred dev backup run", "dev db url --verbose"],
        "refused commands"
    );
}

#[test]
fn every_dev_command_the_content_names_is_one_the_grammar_accepts() {
    let mut documents =
        BTreeMap::from([("context".to_string(), machine_context()), ("content/preferences.md".to_string(), PREFERENCES.to_string())]);

    documents.extend(SKILLS.iter().map(|(name, body)| (format!("content/skills/{name}"), body.to_string())));
    documents.extend(SUBAGENTS.iter().map(|(name, body)| (format!("content/subagents/{name}"), body.to_string())));

    let mut named = 0;
    let mut refused = Vec::new();

    for (path, body) in &documents {
        named += code_texts(body).iter().map(|text| dev_commands(text).len()).sum::<usize>();
        refused.extend(unknown_dev_commands(body).into_iter().map(|command| format!("{path} names {command:?}")));
    }

    assert!(refused.is_empty(), "pupitred dev does not know:\n{}", refused.join("\n"));
    assert!(named >= 10, "only {named} dev commands found in the content: the extraction no longer reads it");
}
