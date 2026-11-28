use modtest::{FakeSys, Options, new_context};

use super::*;
use crate::mise::PATH;

const PROJECT: &str = "/home/dev/projects/shop";

fn machine(git: bool) -> FakeSys {
    let fake = FakeSys::new();
    {
        let mut state = fake.lock();
        state.files.insert(PATH.into(), b"mise\n".to_vec());
        state.dirs.insert(PROJECT.into());

        if git {
            state.dirs.insert(format!("{PROJECT}/.git"));
        }
    }

    fake
}

fn runtimes(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs.iter().map(|(tool, major)| (tool.to_string(), major.to_string())).collect()
}

fn content(fake: &FakeSys, path: &str) -> String {
    fake.lock().files.get(path).map(|raw| String::from_utf8_lossy(raw).into_owned()).unwrap_or_default()
}

#[test]
fn pin_writes_the_local_config_and_hides_it_from_git() {
    let fake = machine(true);
    let ctx = new_context(&fake, Options::default());
    let local = format!("{PROJECT}/{LOCAL_CONFIG}");

    assert!(pin(&ctx, PROJECT, &runtimes(&[("node", "22"), ("java", "17")])).unwrap());

    assert_eq!(content(&fake, &local), "[tools]\njava = \"temurin-17\"\nnode = \"22\"\n");
    assert_eq!(fake.lock().owners[&local], "dev:dev", "the file belongs to dev");

    let exclude = content(&fake, &format!("{PROJECT}/.git/info/exclude"));
    assert!(
        exclude.contains(&format!("/{LOCAL_CONFIG}\n")) && exclude.contains("# >>> pupitre runtimes >>>"),
        "git must be told to ignore the file: {exclude:?}"
    );

    assert!(fake.lock().commands().join("\n").contains(&format!("(dev) mise trust {local}")), "mise must be told the file is ours");

    assert!(
        !pin(&ctx, PROJECT, &runtimes(&[("java", "17"), ("node", "22")])).unwrap(),
        "the same pins in another order must change nothing"
    );
}

#[test]
fn pin_of_nothing_removes_the_file() {
    let fake = machine(false);
    let ctx = new_context(&fake, Options::default());

    pin(&ctx, PROJECT, &runtimes(&[("node", "22")])).unwrap();

    assert!(pin(&ctx, PROJECT, &BTreeMap::new()).unwrap(), "unpin must change the machine");

    assert!(!fake.lock().files.contains_key(&format!("{PROJECT}/{LOCAL_CONFIG}")), "a project that names no version carries no file");
    assert!(
        !fake.lock().files.contains_key(&format!("{PROJECT}/.git/info/exclude")),
        "a folder without a repository has no exclude file to write"
    );

    assert!(!pin(&ctx, PROJECT, &BTreeMap::new()).unwrap(), "nothing to remove must change nothing");
}

#[test]
fn pin_refuses_a_tool_it_does_not_know() {
    let ctx = new_context(&FakeSys::new(), Options::default());

    assert!(pin(&ctx, PROJECT, &runtimes(&[("deno", "2")])).is_err(), "deno is not a runtime");
}
