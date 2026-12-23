use std::time::{Duration, SystemTime};

use contract::Machine;
use gpui::{AnyElement, App, IntoElement, ParentElement, SharedString, Styled};
use ui::scale::u;
use ui::{Chart, ChartPoint, ChartTick, Panel};

use crate::format::{clock_at, decimal, mark_gb, percent};
use crate::i18n::{Locale, fill, locale};
use crate::stores::machine_history::{GAP, KEPT, MachineHistory, MachineReading};
use crate::views::dashboard::machine::{BUSY_CPU, LOW_RAM_MB};

const MB_PER_GB: f64 = 1024.;
const MINUTE: Duration = Duration::from_secs(60);
/// The axis widens as readings come in, so the first minutes are not a dot at its far end.
const PERIODS: [Duration; 3] = [
    Duration::from_secs(2 * 60),
    Duration::from_secs(5 * 60),
    KEPT,
];

/// What the horizontal axis runs over.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Span {
    end: SystemTime,
    period: Duration,
}

impl Span {
    fn of(history: &MachineHistory, now: SystemTime) -> Self {
        let last = history.last().map_or(now, |last| last.at);
        let end = if now.duration_since(last).unwrap_or_default() > GAP {
            now
        } else {
            last
        };
        let held = history
            .first()
            .and_then(|first| end.duration_since(first.at).ok())
            .unwrap_or_default();
        let period = PERIODS
            .into_iter()
            .find(|period| held <= *period)
            .unwrap_or(KEPT);

        Self { end, period }
    }

    fn place(&self, at: SystemTime) -> f32 {
        let before = self.end.duration_since(at).unwrap_or_default();

        1. - (before.as_secs_f64() / self.period.as_secs_f64()) as f32
    }
}

/// One measure as the chart draws it, from nothing to `full`.
struct Measure {
    id: &'static str,
    title: &'static str,
    full: f64,
    /// Past it the machine runs short.
    limit: f64,
    marks: [String; 3],
    worded: fn(Locale, f64) -> String,
}

fn chart(
    measure: Measure,
    readings: Vec<Vec<(SystemTime, f64)>>,
    span: Span,
    locale: Locale,
) -> Chart {
    let strings = locale.strings();
    let words = &strings.dashboard;
    let full = measure.full.max(f64::MIN_POSITIVE);
    let share = |value: f64| (value / full).clamp(0., 1.) as f32;
    let worded = measure.worded;
    let runs = readings
        .iter()
        .map(|run| {
            run.iter()
                .filter(|(at, _)| span.place(*at) >= 0.)
                .map(|(at, value)| ChartPoint {
                    x: span.place(*at),
                    y: share(*value),
                })
                .collect()
        })
        .collect();
    let read: Vec<(SystemTime, f64)> = readings
        .into_iter()
        .flatten()
        .filter(|(at, _)| span.place(*at) >= 0.)
        .collect();
    let highest = read.iter().map(|(_, value)| *value).reduce(f64::max);
    let minutes = (span.period.as_secs() / MINUTE.as_secs()).to_string();
    let ticks = measure
        .marks
        .into_iter()
        .zip([0., 0.5, 1.])
        .map(|(label, at)| ChartTick {
            at,
            label: label.into(),
        })
        .collect();

    let chart = Chart::new(measure.id, measure.title, runs)
        .ticks(ticks)
        .limit(share(measure.limit))
        .period(
            fill(strings.format.since_minutes, &[("count", &minutes)]),
            words.chart_now,
        )
        .empty(words.chart_empty)
        .readout(move |index| {
            read.get(index)
                .map(|(at, value)| {
                    format!("{} · {}", worded(locale, *value), clock_at(locale, *at))
                })
                .map(SharedString::from)
                .unwrap_or_default()
        });

    match highest {
        Some(value) => chart.note(fill(
            words.chart_highest,
            &[("value", &worded(locale, value))],
        )),
        None => chart,
    }
}

fn worded_gb(locale: Locale, mb: f64) -> String {
    format!(
        "{} {}",
        decimal(locale, mb / MB_PER_GB, 1),
        locale.strings().format.unit_gb
    )
}

/// The memory then the processor over the last minutes; no processor from an agent that does not say it.
pub fn charts(machine: &Machine, history: &MachineHistory, cx: &App) -> AnyElement {
    let locale = locale(cx);
    let words = &locale.strings().dashboard;
    let span = Span::of(history, SystemTime::now());
    let total = machine.ram_total_mb as f64;
    let gb = |share: f64| mark_gb(locale, total * share / MB_PER_GB);

    let memory = chart(
        Measure {
            id: "machine-memory-chart",
            title: words.machine_memory_title,
            full: total,
            limit: machine.ram_total_mb.saturating_sub(LOW_RAM_MB) as f64,
            marks: ["0".to_owned(), gb(0.5), gb(1.)],
            worded: worded_gb,
        },
        history.runs(|reading: &MachineReading| Some(reading.ram_used_mb as f64)),
        span,
        locale,
    );
    let processor = machine.cpu_percent.map(|_| {
        chart(
            Measure {
                id: "machine-processor-chart",
                title: words.machine_cpu_title,
                full: 100.,
                limit: BUSY_CPU,
                marks: ["0".to_owned(), percent(locale, 50.), percent(locale, 100.)],
                worded: percent,
            },
            history.runs(|reading| reading.cpu_percent),
            span,
            locale,
        )
    });

    Panel::new()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(u(24.))
        .child(memory)
        .children(processor)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo;

    const NOW: u64 = 1_700_000_000;

    fn at(seconds: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(seconds)
    }

    fn read_over(seconds: u64) -> MachineHistory {
        let machine = demo::recording("demo-atelier")
            .unwrap_or_else(|| panic!("no recording"))
            .snapshot
            .machine;
        let mut history = MachineHistory::default();

        for before in (0..=seconds / 3).rev() {
            history.push(at(NOW - before * 3), &machine);
        }

        history
    }

    #[test]
    fn the_axis_widens_with_what_was_read() {
        let period = |seconds: u64| Span::of(&read_over(seconds), at(NOW)).period;

        assert_eq!(period(0), PERIODS[0]);
        assert_eq!(period(120), PERIODS[0]);
        assert_eq!(period(123), PERIODS[1]);
        assert_eq!(period(400), PERIODS[2]);
        assert_eq!(period(2000), PERIODS[2]);
    }

    #[test]
    fn the_line_ends_at_the_last_reading_and_leaves_room_once_it_stopped() {
        let history = read_over(120);

        assert_eq!(Span::of(&history, at(NOW + 2)).place(at(NOW)), 1.);
        assert!(Span::of(&history, at(NOW + 60)).place(at(NOW)) < 0.85);
    }
}
