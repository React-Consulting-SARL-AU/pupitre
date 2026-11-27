use contract::ProjectState;
use modtest::FakeSys;

use super::routes::refusal;
use super::*;

/// React-Box's gateway answers on 3000 and its backends on the ports after it, which nobody declared.
pub(super) fn gateway() -> (FakeSys, Reader) {
    let fake = FakeSys::new();
    machine(&fake);

    {
        let mut state = fake.lock();
        state.files.insert(
            registry::DEFAULT_CONF.into(),
            b"react|react|-|bun|127.0.0.1|3000|-|bun run dev\nintranet|intranet|-|bun|127.0.0.1|3001|-|bun run dev\n".to_vec(),
        );
        state.dirs.insert("/home/dev/projects/react".into());
        state.dirs.insert("/home/dev/projects/intranet".into());
        state.serves("react/react", 3000);
        state.also_serves("react/react", 3001);
    }

    let reader = new_reader(&fake, Registry::new(), quick());

    (fake, reader)
}

#[test]
fn a_port_another_project_holds_does_not_read_as_an_external_start() {
    let (_, reader) = gateway();

    reader.up("react", "").unwrap();

    let projects = reader.snapshot().projects.unwrap();

    assert_eq!(project_of(&projects, "intranet").state, ProjectState::Stopped, "intranet answers only through react's backend");
    assert_eq!(project_of(&projects, "react").state, ProjectState::Online, "react holds its own port");
}

#[test]
fn a_running_process_whose_port_another_project_holds_is_not_online() {
    let (_, reader) = gateway();

    reader.up("intranet", "").unwrap();
    reader.up("react", "").unwrap();

    let state = process_of(&project_of(&reader.snapshot().projects.unwrap(), "intranet"), "intranet").state;
    assert_ne!(state, contract::ProcessState::Online, "intranet reads online on a port react holds");
}

#[test]
fn starting_on_a_port_another_project_holds_is_refused_with_a_free_one() {
    let (fake, reader) = gateway();

    reader.up("react", "").unwrap();

    let refused = refusal(reader.up("intranet", ""));

    assert_eq!(refused.code, ErrorCode::BadRequest);
    assert!(
        refused.message.contains("react/react") && refused.fix.contains("3002"),
        "the refusal must name the holder and a free port: {} / {}",
        refused.message,
        refused.fix
    );
    assert!(!fake.lock().windows.contains_key("intranet/intranet"), "intranet was started on a port react holds");
}

#[test]
fn a_port_held_outside_pupitre_still_starts() {
    let (fake, reader) = gateway();
    fake.lock().listen.insert(3001);

    reader.up("intranet", "").expect("a listener no project window owns is not Pupitre's to judge");
}

#[test]
fn declaring_a_port_another_project_holds_warns() {
    let (fake, reader) = gateway();
    fake.lock().files.insert(registry::DEFAULT_CONF.into(), b"react|react|-|bun|127.0.0.1|3000|-|bun run dev\n".to_vec());

    reader.up("react", "").unwrap();

    let (project, processes) = declared("billing", 3001, "bun run dev");
    let answer = reader.add(project, &processes).unwrap();

    assert!(
        answer.warnings.len() == 1 && answer.warnings[0].contains("react/react") && answer.warnings[0].contains("3002"),
        "warnings = {:?}",
        answer.warnings
    );
}
