use super::environment::window_environment;
use super::holders::gateway;
use super::*;

#[test]
fn a_span_reaches_the_process_and_keeps_other_projects_out() {
    let (fake, reader) = gateway();

    let (project, mut processes) = declared("box", 3300, "bun run dev");
    processes[0].port_span = 10;

    let added = reader.add(project, &processes).unwrap();
    assert_eq!(added.project.processes.as_ref().unwrap()[0].port_span, 10, "the span must come back");

    fake.lock().dirs.insert("/home/dev/projects/box".into());

    reader.up("box", "").unwrap();

    let given = window_environment(&fake, "box/box");
    for want in ["PUPITRE_PORT=3300", "PUPITRE_PORT_LAST=3309", "PUPITRE_PORT_RANGE=3300-3309", "PUPITRE_PROCESS_BOX_PORT_RANGE=3300-3309"]
    {
        assert!(given.iter().any(|pair| pair == want), "the window lacks {want}: {given:?}");
    }

    let (other, inside) = declared("other", 3305, "bun run dev");
    assert_eq!(code(reader.add(other, &inside)), ErrorCode::BadRequest, "a port inside box's span must be refused");
}

#[test]
fn the_snapshot_names_the_window_holding_a_process_port() {
    let (_, reader) = gateway();

    reader.up("react", "").unwrap();

    let projects = reader.snapshot().projects.unwrap();

    assert_eq!(process_of(&project_of(&projects, "intranet"), "intranet").held_by, "react/react");
    assert_eq!(process_of(&project_of(&projects, "react"), "react").held_by, "", "a process holding its own port is held by nobody");
    assert_eq!(process_of(&project_of(&projects, "react"), "react").port_span, 1, "a row that names no span holds one port");
}
