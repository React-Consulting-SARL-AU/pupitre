use super::Setup;
use crate::cli::arguments;

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| value.to_string()).collect()
}

#[test]
fn dev_drives_the_projects_from_a_terminal() {
    let setup = Setup::new();
    setup.put(registry::DEFAULT_CONF, b"web|web|-|bun|127.0.0.1|3000|web|bun run dev --port 3000\n");
    setup.fake.lock().dirs.insert("/home/dev/projects/web".to_string());

    let ran = setup.run(&["dev", "status"]);
    assert!(ran.code == 0 && ran.stdout.contains("web"), "code = {}, stdout = {}, stderr = {}", ran.code, ran.stdout, ran.stderr);

    let ran = setup.run(&["dev"]);
    assert!(ran.code == 2 && ran.stderr.contains("usage: pupitred dev"), "code = {}, stderr = {}", ran.code, ran.stderr);
}

#[test]
fn dev_answers_through_its_link() {
    assert_eq!(
        arguments(&strings(&["/usr/local/bin/dev", "status"])),
        strings(&["dev", "status"]),
        "a call through the link is a dev command"
    );
    assert_eq!(arguments(&strings(&["/usr/local/bin/pupitred", "serve"])), strings(&["serve"]), "a call by its own name is unchanged");
}
