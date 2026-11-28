//! `cargo test -p pupitre-terminal --release --test cost -- --ignored --nocapture` prints what a frame and a `cat` cost.

use std::time::Instant;

use pupitre_terminal::ControlParser;
use pupitre_terminal::cells::Palette;
use pupitre_terminal::control::ControlEvent;
use pupitre_terminal::screen::{Screen, Size};
use pupitre_terminal::scrolling::Scrolling;
use pupitre_terminal::settings::TerminalSettings;

fn coloured_line(index: usize) -> String {
    format!(
        "\x1b[3{}m{index:06}\x1b[0m \x1b[1mbuild\x1b[0m step {} of the pipeline, résumé ok 日本 {}",
        index % 8,
        index % 97,
        "x".repeat(index % 120)
    )
}

/// The same bytes tmux would send for them, one `%output` line per chunk.
fn control_stream(lines: usize) -> Vec<u8> {
    let mut stream = Vec::new();

    for index in 0..lines {
        let mut escaped = String::new();

        for byte in format!("{}\r\n", coloured_line(index)).bytes() {
            if byte < b' ' || byte == b'\\' {
                escaped.push_str(&format!("\\{byte:03o}"));
            } else {
                escaped.push(char::from(byte));
            }
        }

        stream.extend_from_slice(format!("%output %1 {escaped}\n").as_bytes());
    }

    stream
}

#[test]
#[ignore = "measurement, run with --release"]
fn cost_of_a_full_200_by_60_frame_and_of_a_large_cat() {
    let size = Size {
        cols: 200,
        rows: 60,
    };
    let palette = Palette::dark(0xf5f5f5, 0x101010);
    let mut screen = Screen::new(size);

    for index in 0..60 {
        screen.feed(format!("{}\r\n", coloured_line(index)).as_bytes());
    }

    let frames = 200;
    let started = Instant::now();
    let mut runs = 0;

    for _ in 0..frames {
        runs += screen
            .rows(&palette)
            .iter()
            .map(|row| row.runs.len())
            .sum::<usize>();
    }

    let per_frame = started.elapsed() / frames;

    println!(
        "full 200x60 frame model: {per_frame:?} ({} runs)",
        runs / frames as usize
    );

    let stream = control_stream(200_000);
    let mut parser = ControlParser::new();
    let mut cat = Screen::new(size);
    let started = Instant::now();

    for chunk in stream.chunks(64 * 1024) {
        for event in parser.feed(chunk) {
            if let ControlEvent::Output { data, .. } = event {
                cat.feed(&data);
            }
        }
    }

    let elapsed = started.elapsed();
    let megabytes = stream.len() as f64 / 1_048_576.0;

    println!(
        "cat of 200k lines ({megabytes:.1} MiB of control stream): {elapsed:?}, {:.0} MiB/s",
        megabytes / elapsed.as_secs_f64()
    );
    assert!(!cat.row_text(0).is_empty());
}

#[test]
#[ignore = "measurement, run with --release"]
fn cost_of_searching_and_scrolling_a_hundred_thousand_lines() {
    let size = Size {
        cols: 200,
        rows: 60,
    };
    let settings = TerminalSettings {
        scrollback: 100_000,
        ..TerminalSettings::default()
    };
    let palette = Palette::dark(0xf5f5f5, 0x101010);
    let mut screen = Screen::with_settings(size, &settings);

    for index in 0..100_000 {
        screen.feed(format!("{}\r\n", coloured_line(index)).as_bytes());
    }

    let (history, _) = screen.scroll_position();
    let started = Instant::now();
    let found = screen.find_all("step 42 of").len();

    println!(
        "search over {history} lines of history: {:?} ({found} matches)",
        started.elapsed()
    );

    let mut scrolling = Scrolling::default();
    let line_height = 17.;
    let frames = 600;
    let started = Instant::now();

    for frame in 0..frames {
        scrolling.scroll_by(&mut screen, line_height, 7.3 + (frame % 3) as f32);
        std::hint::black_box(screen.rows(&palette));
    }

    println!(
        "scrolling back through it by the pixel: {:?} per frame (grid move and frame model)",
        started.elapsed() / frames
    );
}
