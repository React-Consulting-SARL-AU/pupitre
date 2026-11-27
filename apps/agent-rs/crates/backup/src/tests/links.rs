use std::path::Path;

use contract::BACKUP_TRIGGER_MANUAL;

use super::*;
use crate::testing::names;

pub(crate) fn behind_a_link(folder: &Path, at: &Path) {
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::rename(folder, at).unwrap();
    std::os::unix::fs::symlink(at, folder).unwrap();
}

fn is_link(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|info| info.file_type().is_symlink())
}

#[test]
fn a_project_and_a_path_that_are_links_are_carried_and_come_back_through_them() {
    let bucket = fresh_bucket();
    let b = Bench::new(&bucket).configured();

    let project = b.projects.join(PROJECT);
    let real_project = b.home.join("work").join(PROJECT);
    let notes = b.home.join("notes");
    let real_notes = b.home.join("archive/notes");
    behind_a_link(&project, &real_project);
    behind_a_link(&notes, &real_notes);

    let made = b.run(BACKUP_TRIGGER_MANUAL);
    assert!(made.warnings.is_empty(), "{:?}", made.warnings);

    let carried = names(&opened(&bucket, &format!("{}/project-intranet.pupitre", made.key)));
    assert!(carried.contains(&"src/a.ts".into()) && carried.contains(&".env.local".into()), "{carried:?}");

    let carried = names(&opened(&bucket, &format!("{}/path-notes.pupitre", made.key)));
    assert!(carried.contains(&"notes/todo.md".into()), "{carried:?}");

    std::fs::remove_file(real_project.join("src/a.ts")).unwrap();
    std::fs::remove_file(real_notes.join("todo.md")).unwrap();

    let wanted = ["project-intranet.pupitre".to_string(), "path-notes.pupitre".to_string()];
    let data = b.service.restore_data(None, &b.location(), &b.secrets(), &wanted, false).unwrap();

    assert!(data.failed.is_empty(), "{data:?}");
    assert!(is_link(&project) && is_link(&notes), "a restore goes through the link, it never replaces it");

    for (path, want) in [
        (real_project.join("src/a.ts"), "export const a = 1"),
        (real_project.join(".env.local"), "SECRET=1"),
        (real_notes.join("todo.md"), "- restore everything"),
    ] {
        assert_eq!(std::fs::read_to_string(&path).ok().as_deref(), Some(want), "{}", path.display());
    }
}

#[test]
fn a_folder_that_leads_out_of_the_home_is_a_warning_not_an_empty_part() {
    let bucket = fresh_bucket();
    let b = Bench::new(&bucket).configured();

    behind_a_link(&b.projects.join(PROJECT), &b.temp_dir().join(PROJECT));
    behind_a_link(&b.home.join("notes"), &b.temp_dir().join("notes"));

    let made = b.run(BACKUP_TRIGGER_MANUAL);

    for key in ["project-intranet.pupitre", "path-notes.pupitre"] {
        assert!(part_named(&made.parts, key).is_none(), "{key} must not be carried from outside the home");
    }

    assert!(part_named(&made.parts, "home.pupitre").is_some(), "the other parts go on");

    let joined = made.warnings.join("\n");
    assert!(made.warnings.len() == 2 && joined.contains(PROJECT) && joined.contains("notes"), "{:?}", made.warnings);
}
