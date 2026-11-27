use super::git::{join, reader_at, temp_base, write};

#[test]
fn snapshot_branch_never_follows_a_link_out_of_the_projects_root() {
    let (_temp, base) = temp_base();
    let projects = join(&base, "projects");
    let secret = join(&join(&base, "outside"), "HEAD");
    write(&secret, "ref: refs/heads/stolen\n");

    let reader = reader_at(&base, &projects);

    let head = join(&join(&join(&projects, "web"), ".git"), "HEAD");
    write(&head, "ref: refs/heads/main\n");
    assert_eq!(reader.list()[0].branch, "main", "a HEAD of the repository's own reads as its branch");

    std::fs::remove_file(&head).unwrap();
    std::os::unix::fs::symlink(&secret, &head).unwrap();

    assert_ne!(reader.list()[0].branch, "stolen", "root read the branch through a link that leaves the projects root");
}
