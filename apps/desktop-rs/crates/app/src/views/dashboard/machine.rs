use contract::Machine;
use gpui::{AnyElement, App, Entity, IntoElement, ParentElement, Styled, div};
use ui::scale::u;
use ui::tokens::SPACE_GUTTER;
use ui::{Button, ButtonSize, ButtonVariant, IconName};

use crate::format::{decimal, disk, gigabytes, memory, percent, uptime};
use crate::i18n::{fill, locale, t};
use crate::stores::machine_history::MachineHistory;
use crate::stores::navigation::{Navigation, View};
use crate::views::dashboard::charts::charts;
use crate::views::dashboard::stat::{Stat, remedy};
use crate::views::dashboard::store::{CLEAN, DashboardStore};

/// Load per core above one: the machine is behind on its work.
const BUSY_LOAD: f64 = 1.;
/// The processor's share over a whole minute above which it is short of time.
pub const BUSY_CPU: f64 = 90.;
pub const LOW_RAM_MB: u64 = 1024;
const LOW_DISK_SHARE: f64 = 0.9;
/// Below this a tile's figure would be cut: the four tiles fold to two a row instead.
const STAT_MIN: f32 = 200.;

/// What the figures of a machine say, as the dashboard reads them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pressure {
    pub memory: bool,
    pub load: bool,
    pub disk: bool,
}

/// `sustained_cpu` is the last minute's average; an agent that does not say its processor is judged on its load.
pub fn pressure(machine: &Machine, sustained_cpu: Option<f64>) -> Pressure {
    let free = machine.ram_total_mb.saturating_sub(machine.ram_used_mb);
    let per_core = machine.load.0 / machine.cores.max(1) as f64;
    let used = machine.disk_total_gb - machine.disk_free_gb;

    Pressure {
        memory: free < LOW_RAM_MB,
        load: match machine.cpu_percent {
            Some(_) => sustained_cpu.is_some_and(|share| share >= BUSY_CPU),
            None => per_core > BUSY_LOAD,
        },
        disk: machine.disk_total_gb > 0. && used / machine.disk_total_gb > LOW_DISK_SHARE,
    }
}

fn open_terminal(cx: &App) -> AnyElement {
    Button::new("remedy-terminal", t(cx).dashboard.remedy_open_terminal)
        .icon(IconName::SquareTerminal)
        .size(ButtonSize::Sm)
        .variant(ButtonVariant::Discreet)
        .on_click(|_, _, cx| {
            Navigation::get(cx).update(cx, |navigation, cx| navigation.go_to(View::Terminals, cx));
        })
        .into_any_element()
}

/// Memory, processor, disk and the projects' share, each with its remedy, then the first two over time.
pub fn machine(
    machine: &Machine,
    history: &MachineHistory,
    projects_ram: u64,
    project_count: usize,
    running: usize,
    store: &Entity<DashboardStore>,
    cx: &App,
) -> AnyElement {
    let words = &t(cx).dashboard;
    let locale = locale(cx);
    let alerts = pressure(machine, history.sustained_cpu());
    let free = machine.ram_total_mb.saturating_sub(machine.ram_used_mb);
    let load = machine.load.0;
    let per_core = load / machine.cores.max(1) as f64;
    let used_disk = machine.disk_total_gb - machine.disk_free_gb;
    let share = |part: f64, whole: f64| {
        if whole > 0. {
            (part / whole) as f32
        } else {
            0.
        }
    };

    let memory_stat = Stat::new(
        IconName::MemoryStick,
        words.machine_memory_title,
        format!(
            "{} / {}",
            gigabytes(locale, machine.ram_used_mb),
            gigabytes(locale, machine.ram_total_mb)
        ),
        fill(
            words.machine_memory_detail,
            &[("free", &gigabytes(locale, free))],
        ),
    )
    .gauge(
        share(machine.ram_used_mb as f64, machine.ram_total_mb as f64),
        alerts.memory,
    )
    .remedy(remedy(
        if running > 0 {
            words.remedy_memory_projects
        } else {
            words.remedy_memory
        },
        vec![open_terminal(cx)],
        cx,
    ));

    let (title, figure, gauge) = match machine.cpu_percent {
        Some(share) => (
            words.machine_cpu_title,
            percent(locale, share),
            share / 100.,
        ),
        None => (
            words.machine_load_title,
            decimal(locale, load, 2),
            per_core.min(1.),
        ),
    };
    let load_remedy = match (machine.cpu_percent.is_some(), running > 0) {
        (true, true) => words.remedy_cpu_projects,
        (true, false) => words.remedy_cpu,
        (false, true) => words.remedy_load_projects,
        (false, false) => words.remedy_load,
    };
    let load_stat = Stat::new(
        IconName::Cpu,
        title,
        figure,
        fill(
            words.machine_load_detail,
            &[
                ("cores", &machine.cores.to_string()),
                ("uptime", &uptime(locale, Some(machine.uptime_s))),
            ],
        ),
    )
    .gauge(gauge as f32, alerts.load)
    .remedy(remedy(load_remedy, vec![open_terminal(cx)], cx));

    let cleaner = store.clone();
    let clean = Button::new("remedy-clean", words.remedy_clean_sessions)
        .icon(IconName::Sparkles)
        .size(ButtonSize::Sm)
        .loading(store.read(cx).is_pending(CLEAN))
        .on_click(move |_, _, cx| cleaner.update(cx, |store, cx| store.clean_sessions(cx)))
        .into_any_element();

    let disk_stat = Stat::new(
        IconName::HardDrive,
        words.machine_disk_title,
        format!(
            "{} / {}",
            disk(locale, used_disk),
            disk(locale, machine.disk_total_gb)
        ),
        fill(
            words.machine_disk_detail,
            &[("free", &disk(locale, machine.disk_free_gb))],
        ),
    )
    .gauge(share(used_disk, machine.disk_total_gb), alerts.disk)
    .remedy(remedy(
        words.remedy_disk,
        vec![clean, open_terminal(cx)],
        cx,
    ));

    let projects_stat = Stat::new(
        IconName::Layers,
        words.machine_projects_title,
        memory(locale, Some(projects_ram)),
        locale.plural(words.machine_projects_declared, project_count),
    )
    .gauge(
        share(projects_ram as f64, machine.ram_total_mb as f64),
        false,
    );

    let tile = |stat: Stat| {
        div()
            .flex()
            .flex_1()
            .flex_basis(u(STAT_MIN))
            .min_w_0()
            .child(stat)
    };

    let tiles = div()
        .flex()
        .flex_wrap()
        .gap(u(SPACE_GUTTER))
        .child(tile(memory_stat))
        .child(tile(load_stat))
        .child(tile(disk_stat))
        .child(tile(projects_stat));

    div()
        .flex()
        .flex_col()
        .gap(u(SPACE_GUTTER))
        .child(tiles)
        .child(charts(machine, history, cx))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn machine(ram_used_mb: u64, load: f64, disk_free_gb: f64) -> Machine {
        serde_json::from_value(serde_json::json!({
            "hostname": "atelier", "os": "ubuntu", "version": "24.04", "arch": "amd64",
            "cores": 4, "uptime_s": 60, "load": [load, 0.1, 0.1],
            "ram_total_mb": 8192, "ram_used_mb": ram_used_mb, "swap_mb": 0,
            "disk_total_gb": 100.0, "disk_free_gb": disk_free_gb, "agent_version": "2.7.0"
        }))
        .unwrap_or_else(|error| panic!("{error}"))
    }

    #[test]
    fn a_figure_alerts_past_its_threshold_only() {
        assert_eq!(
            pressure(&machine(2048, 1.0, 50.), None),
            Pressure {
                memory: false,
                load: false,
                disk: false
            }
        );
        assert_eq!(
            pressure(&machine(7600, 4.4, 5.), None),
            Pressure {
                memory: true,
                load: true,
                disk: true
            }
        );
    }
    #[test]
    fn the_processor_alerts_on_a_minute_and_not_on_a_spike() {
        let mut spiked = machine(2048, 9., 50.);

        spiked.cpu_percent = Some(100.);

        assert!(!pressure(&spiked, None).load, "one reading is a spike");
        assert!(!pressure(&spiked, Some(60.)).load);
        assert!(pressure(&spiked, Some(93.)).load);
    }
}
