use contract::Machine;
use gpui::{AnyElement, App, Entity, IntoElement, ParentElement, Styled, div};
use ui::scale::u;
use ui::tokens::SPACE_GUTTER;
use ui::{Button, ButtonSize, ButtonVariant, IconName};

use crate::format::{decimal, disk, gigabytes, memory, uptime};
use crate::i18n::{fill, locale, t};
use crate::stores::navigation::{Navigation, View};
use crate::views::dashboard::stat::{Stat, remedy};
use crate::views::dashboard::store::{CLEAN, DashboardStore};

/// Load per core above one: the machine is behind on its work.
const BUSY_LOAD: f64 = 1.;
const LOW_RAM_MB: u64 = 1024;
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

pub fn pressure(machine: &Machine) -> Pressure {
    let free = machine.ram_total_mb.saturating_sub(machine.ram_used_mb);
    let per_core = machine.load.0 / machine.cores.max(1) as f64;
    let used = machine.disk_total_gb - machine.disk_free_gb;

    Pressure {
        memory: free < LOW_RAM_MB,
        load: per_core > BUSY_LOAD,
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

/// Electron's `DashboardMachine`: memory, load, disk and the projects' share, each with its remedy.
pub fn machine(
    machine: &Machine,
    projects_ram: u64,
    project_count: usize,
    running: usize,
    store: &Entity<DashboardStore>,
    cx: &App,
) -> AnyElement {
    let words = &t(cx).dashboard;
    let locale = locale(cx);
    let alerts = pressure(machine);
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

    let load_stat = Stat::new(
        IconName::Cpu,
        words.machine_load_title,
        decimal(locale, load, 2),
        fill(
            words.machine_load_detail,
            &[
                ("cores", &machine.cores.to_string()),
                ("uptime", &uptime(locale, Some(machine.uptime_s))),
            ],
        ),
    )
    .gauge(per_core.min(1.) as f32, alerts.load)
    .remedy(remedy(
        if running > 0 {
            words.remedy_load_projects
        } else {
            words.remedy_load
        },
        vec![open_terminal(cx)],
        cx,
    ));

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

    div()
        .flex()
        .flex_wrap()
        .gap(u(SPACE_GUTTER))
        .child(tile(memory_stat))
        .child(tile(load_stat))
        .child(tile(disk_stat))
        .child(tile(projects_stat))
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
            pressure(&machine(2048, 1.0, 50.)),
            Pressure {
                memory: false,
                load: false,
                disk: false
            }
        );
        assert_eq!(
            pressure(&machine(7600, 4.4, 5.)),
            Pressure {
                memory: true,
                load: true,
                disk: true
            }
        );
    }
}
