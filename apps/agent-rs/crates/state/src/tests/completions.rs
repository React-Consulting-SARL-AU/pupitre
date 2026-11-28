use contract::validate_value;

use super::routes::refusal;
use super::*;

#[test]
fn completions_carry_the_grammar_the_projects_and_the_root() {
    let (_, reader) = fixture();

    let completions = reader.completions("").unwrap();

    validate_value("CompletionsResult", &completions).unwrap();

    assert_eq!(completions.command, devcli::COMMAND);
    assert_eq!(completions.root, "/home/dev/projects");
    assert_eq!(completions.path, "");
    assert_eq!(completions.projects.unwrap().join(" "), "web shots", "the projects must come from the registry, in its order");

    let verbs: Vec<String> = completions.sub.unwrap().into_iter().map(|sub| sub.name).collect();
    for verb in ["up", "down", "restart", "status", "logs", "sync", "attach", "branch", "db", "doctor"] {
        assert!(verbs.iter().any(|known| known == verb), "the grammar lacks {verb:?}");
    }
}

#[test]
fn completions_list_a_folder_of_the_projects_root() {
    let (fake, reader) = fixture();
    {
        let mut state = fake.lock();
        state.dirs.insert("/home/dev/projects/web/src".into());
        state.files.insert("/home/dev/projects/web/package.json".into(), b"{}\n".to_vec());
        state.files.insert("/home/dev/projects/web/.env.local".into(), b"PORT=3000\n".to_vec());
    }

    let root = reader.completions("").unwrap();
    assert_eq!(root.paths.unwrap().join(" "), "web/", "the root lists its folders");

    let inside = reader.completions("web").unwrap();
    assert_eq!(inside.path, "web");
    assert_eq!(inside.paths.unwrap().join(" "), ".env.local package.json src/");
}

#[test]
fn completions_answer_an_absent_folder_with_an_empty_list() {
    let (_, reader) = fixture();

    let completions = reader.completions("web/absent").unwrap();

    assert!(completions.paths.unwrap().is_empty());
    assert_eq!(completions.path, "web/absent");
}

#[test]
fn completions_never_leave_the_projects_root() {
    let (fake, reader) = fixture();
    fake.lock().files.insert("/etc/pupitre/env".into(), b"GITHUB_TOKEN=ghp_x\n".to_vec());

    for wanted in ["/etc/pupitre", "../../etc/pupitre", "web/../../../etc", ".."] {
        let failure = refusal(reader.completions(wanted));

        assert_eq!(failure.code, ErrorCode::BadRequest, "{wanted:?} must be refused");
        assert!(!failure.fix.is_empty(), "{wanted:?} is refused without a fix");
    }

    // "." and a trailing slash designate the root itself, and are not an escape.
    for wanted in [".", "web/", "./web"] {
        reader.completions(wanted).unwrap_or_else(|error| panic!("{wanted:?} must be accepted: {error}"));
    }
}
