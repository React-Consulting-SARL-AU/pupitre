use crate::i18n::{Locale, fill};
use crate::views::catalog::manifest::Module;
use crate::views::catalog::validate::Problem;

/// A problem the agent sent already carries its sentence, printed exactly as it came.
pub fn problem_text(locale: Locale, problem: &Problem) -> String {
    if let Some(message) = &problem.message {
        return message.clone();
    }

    let words = &locale.strings().config;
    let expected = problem.expected.as_deref().unwrap_or_default();
    let with = |template| fill(template, &[("expected", expected)]);

    match problem.code.as_str() {
        "required" => words.problem_required.to_owned(),
        "type" => with(words.problem_type),
        "min" => with(words.problem_min),
        "max" => with(words.problem_max),
        "min_length" => with(words.problem_min_length),
        "max_length" => with(words.problem_max_length),
        "options" => with(words.problem_options),
        "pattern" => words.problem_pattern.to_owned(),
        "connection" => words.problem_connection.to_owned(),
        _ => format_text(locale, expected),
    }
}

fn format_text(locale: Locale, format: &str) -> String {
    let words = &locale.strings().config;

    match format {
        "domain" => words.problem_format_domain,
        "email" => words.problem_format_email,
        "hostname" => words.problem_format_hostname,
        "identifier" => words.problem_format_identifier,
        "path" => words.problem_format_path,
        "port" => words.problem_format_port,
        "size" => words.problem_format_size,
        "timezone" => words.problem_format_timezone,
        "url" => words.problem_format_url,
        _ => words.problem_pattern,
    }
    .to_owned()
}

/// Refusals with no field drawn for them, each named after its field so none is left as a bare count.
pub fn stray_problems(
    locale: Locale,
    problems: &[Problem],
    drawn: &[String],
    module: Option<&Module>,
) -> Vec<String> {
    let mut said: Vec<String> = Vec::new();

    for problem in problems.iter().filter(|one| !drawn.contains(&one.field)) {
        let text = problem_text(locale, problem);
        let line = match module.and_then(|module| module.field(&problem.field)) {
            Some(field) => fill(
                locale.strings().config.problem_named,
                &[("label", &field.label), ("text", &text)],
            ),
            None => text,
        };

        if !said.contains(&line) {
            said.push(line);
        }
    }

    said
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problem(code: &str, expected: Option<&str>, message: Option<&str>) -> Problem {
        Problem {
            module: "core.system".to_owned(),
            field: "git_email".to_owned(),
            code: code.to_owned(),
            expected: expected.map(str::to_owned),
            message: message.map(str::to_owned),
        }
    }

    #[test]
    fn the_agent_sentence_is_printed_as_it_came_and_ours_is_worded() {
        assert_eq!(
            problem_text(Locale::En, &problem("pattern", None, Some("owned by root"))),
            "owned by root"
        );
        assert_eq!(
            problem_text(Locale::Fr, &problem("format", Some("email"), None)),
            "Une adresse électronique est attendue."
        );
        assert_eq!(
            problem_text(Locale::En, &problem("min", Some("1–65535"), None)),
            "Too small: 1–65535 expected."
        );
    }

    #[test]
    fn a_stray_refusal_is_named_after_its_field_once() {
        let view = crate::views::catalog::fixtures::catalog();
        let module = view.module("core.system");
        let refused = vec![
            problem("required", None, None),
            problem("required", None, None),
        ];

        assert_eq!(
            stray_problems(Locale::Fr, &refused, &[], module),
            vec!["Adresse git : Ce champ est obligatoire."]
        );
        assert!(stray_problems(Locale::Fr, &refused, &["git_email".to_owned()], module).is_empty());
    }
}
