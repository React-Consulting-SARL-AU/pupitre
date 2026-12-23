use gpui::{AnyElement, App, IntoElement, ParentElement, Styled};
use ui::{Chart, ChartPoint, ChartTick, Inset, Panel, Section};

const READINGS: usize = 120;

/// A line that breathes around `level`, over the part of the plot from `start` to `end`.
fn line(start: f32, end: f32, level: f32) -> Vec<ChartPoint> {
    (0..=READINGS)
        .map(|index| {
            let along = index as f32 / READINGS as f32;

            ChartPoint {
                x: start + (end - start) * along,
                y: level + (along * 19.).sin() * 0.06 + (along * 53.).sin() * 0.03,
            }
        })
        .collect()
}

fn processor(id: &'static str, label: &'static str, runs: Vec<Vec<ChartPoint>>) -> Chart {
    let shares: Vec<f32> = runs.iter().flatten().map(|reading| reading.y).collect();
    let highest = shares.iter().copied().reduce(f32::max);
    let tick = |at: f32, label: &'static str| ChartTick {
        at,
        label: label.into(),
    };
    let chart = Chart::new(id, label, runs)
        .ticks(vec![tick(0., "0"), tick(0.5, "50%"), tick(1., "100%")])
        .period("15 min ago", "now")
        .limit(0.9)
        .empty("No reading yet")
        .readout(move |index| format!("{:.0}%", shares[index].min(1.) * 100.).into());

    match highest {
        Some(highest) => chart.note(format!("Highest {:.0}%", highest.min(1.) * 100.)),
        None => chart,
    }
}

pub(super) fn charts(_: &App) -> AnyElement {
    let lone = vec![vec![ChartPoint { x: 1., y: 0.35 }]];
    let cut = vec![line(0., 0.35, 0.3), line(0.6, 1., 0.5)];

    let panel = Panel::new()
        .inset(Inset::Lg)
        .gap_4()
        .child(processor("chart-empty", "Empty", Vec::new()))
        .child(processor("chart-one", "One reading", lone))
        .child(processor(
            "chart-filling",
            "Filling",
            vec![line(0.7, 1., 0.35)],
        ))
        .child(processor("chart-full", "Full", vec![line(0., 1., 0.4)]))
        .child(processor("chart-gap", "Gap", cut))
        .child(processor(
            "chart-alert",
            "Past the limit",
            vec![line(0., 1., 0.88)],
        ));

    Section::new("Chart").child(panel).into_any_element()
}
