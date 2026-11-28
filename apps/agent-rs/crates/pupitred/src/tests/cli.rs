use selfupdate::VERSION;

use super::Setup;

#[test]
fn install_without_configuration_nor_only() {
    let setup = Setup::new();

    let ran = setup.run(&["install"]);
    assert!(ran.code == 2 && ran.stderr.contains("--only"), "code = {}, stderr = {}", ran.code, ran.stderr);

    let ran = setup.run(&["install", "--bogus"]);
    assert!(ran.code == 2 && ran.stderr.contains("unknown argument"), "code = {}, stderr = {}", ran.code, ran.stderr);
}

#[test]
fn report_without_install() {
    let ran = Setup::new().run(&["report"]);

    assert!(
        ran.code == 1 && ran.stdout.is_empty() && ran.stderr.contains("no_report : no report"),
        "code = {}, stdout = {}, stderr = {}",
        ran.code,
        ran.stdout,
        ran.stderr
    );
}

#[test]
fn usage_and_version() {
    let setup = Setup::new();

    let ran = setup.run(&[]);
    assert!(ran.code == 2 && ran.stderr.contains("usage"), "code = {}, stderr = {}", ran.code, ran.stderr);

    let ran = setup.run(&["version"]);
    assert_eq!((ran.code, ran.stdout), (0, format!("pupitred {VERSION}\n")));

    let ran = setup.run(&["version", "--json"]);
    assert_eq!(
        (ran.code, ran.stdout),
        (0, format!("{{\"version\":\"{VERSION}\",\"protocol\":{}}}\n", contract::protocol_version())),
        "the agent upgrading to this binary reads its protocol here"
    );
}

#[test]
fn probe_writes_the_contract_result_and_the_script() {
    let setup = Setup::new();

    let ran = setup.run(&["probe"]);
    assert!(ran.code == 0 && ran.stderr.is_empty(), "code = {}, stderr = {}", ran.code, ran.stderr);

    let value = contract::decode(ran.stdout.as_bytes()).unwrap_or_else(|error| panic!("probe output is not JSON: {error}\n{}", ran.stdout));
    assert!(value.get("verdict").is_some(), "probe output lacks a verdict: {}", ran.stdout);

    let ran = setup.run(&["probe", "--script"]);
    assert!(ran.code == 0 && ran.stdout == probe::SCRIPT, "code = {}, --script must hand back probe.sh verbatim", ran.code);

    let ran = setup.run(&["probe", "--bogus"]);
    assert!(ran.code == 2 && ran.stderr.contains("unknown argument"), "code = {}, stderr = {}", ran.code, ran.stderr);
}
