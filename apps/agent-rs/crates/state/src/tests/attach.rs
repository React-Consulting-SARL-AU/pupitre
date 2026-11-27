use super::*;

#[test]
fn attach_hands_the_process_window_to_a_viewer() {
    let (fake, reader) = fixture();

    reader.up("web", "").unwrap();

    let attached = reader.attach("web", "web").unwrap();
    contract::validate_value("ProjectAttachResult", &attached).unwrap();

    let state = fake.lock();
    let viewed = state.views.get(&attached.session).map(|view| view.window.clone()).unwrap_or_default();
    assert!(
        attached.session.starts_with("pupitre-view-") && viewed == "web/web",
        "the view must hold web/web, got {attached:?} in {:?}",
        state.views
    );
}

#[test]
fn attach_refuses_what_has_no_window_of_its_own() {
    let (_, reader) = fixture();

    for (project, process, want) in [
        ("web", "web", ErrorCode::ProjectNotFound),
        ("web", "ghost", ErrorCode::ProjectNotFound),
        ("ghost", "web", ErrorCode::ProjectNotFound),
        ("shots", "shots", ErrorCode::BadRequest),
    ] {
        assert_eq!(code(reader.attach(project, process)), want, "{project}/{process}");
    }
}
