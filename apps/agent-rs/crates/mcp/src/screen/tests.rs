use super::plain;

#[test]
fn plain_text_is_left_as_written() {
    let lines = ["=== pupitre up 2026-11-14T16:00:17Z ===", "\tat Main.java:12", "ready on 8081"];

    assert_eq!(plain(&lines), ["=== pupitre up 2026-11-14T16:00:17Z ===", "        at Main.java:12", "ready on 8081"]);
}

#[test]
fn colours_and_titles_are_dropped() {
    let lines = ["\x1b[31;1m> Task :server:compileGroovy\x1b[0;39m\x1b[31m FAILED\x1b[39m", "\x1b]0;gradle\x07BUILD FAILED\x1b[?25h"];

    assert_eq!(plain(&lines), ["> Task :server:compileGroovy FAILED", "BUILD FAILED"]);
}

#[test]
fn a_progress_line_reads_as_its_last_value() {
    let lines = ["Downloading 10%\rDownloading 55%\rDownloading 100%", "done\r"];

    assert_eq!(plain(&lines), ["Downloading 100%", "done"]);
}

#[test]
fn a_redrawn_status_area_leaves_only_what_stayed_on_screen() {
    let lines = [
        "<===> 66% CONFIGURING [1s]\x1b[0K",
        "> :server > Resolve dependencies\x1b[0K",
        "\x1b[2A<===> 66% CONFIGURING [2s]\x1b[0K",
        "> IDLE\x1b[0K",
        "\x1b[2A\x1b[0K",
        "\x1b[1m> Task :server:compileGroovy\x1b[m",
        "startup failed:",
        "AppMessage.groovy: 5: The trait GormEntity is implemented more than once",
        "\x1b[0K",
        "\x1b[0K",
        "\x1b[0K",
        "BUILD FAILED in 30s",
    ];

    assert_eq!(
        plain(&lines),
        [
            "> Task :server:compileGroovy",
            "startup failed:",
            "AppMessage.groovy: 5: The trait GormEntity is implemented more than once",
            "",
            "BUILD FAILED in 30s",
        ]
    );
}

#[test]
fn a_move_above_the_first_line_stays_on_it() {
    assert_eq!(plain(&["\x1b[9Aabc\x1b[2D\x1b[KZ"]), ["aZ"]);
}
