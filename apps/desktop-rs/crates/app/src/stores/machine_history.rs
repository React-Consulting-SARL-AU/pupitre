use std::collections::VecDeque;
use std::time::{Duration, SystemTime};

use contract::Machine;

pub const KEPT: Duration = Duration::from_secs(15 * 60);

/// Four beats without an answer: the server was switched away, rebooting or out of reach.
pub const GAP: Duration = Duration::from_secs(12);

const SUSTAINED: Duration = Duration::from_secs(60);

/// The wall clock, since a monotonic one stands still while the laptop sleeps and would hide the gap.
#[derive(Clone, Debug, PartialEq)]
pub struct MachineReading {
    pub at: SystemTime,
    pub cpu_percent: Option<f64>,
    pub ram_used_mb: u64,
    uptime_s: u64,
}

/// What one server's beat read of its processor and memory, for the run only.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MachineHistory {
    readings: VecDeque<MachineReading>,
}

fn between(earlier: SystemTime, later: SystemTime) -> Duration {
    later.duration_since(earlier).unwrap_or(Duration::ZERO)
}

fn broken(before: &MachineReading, after: &MachineReading) -> bool {
    between(before.at, after.at) > GAP || after.uptime_s < before.uptime_s
}

impl MachineHistory {
    pub fn push(&mut self, at: SystemTime, machine: &Machine) {
        if self.last().is_some_and(|last| at < last.at) {
            self.readings.clear();
        }

        while self
            .readings
            .front()
            .is_some_and(|oldest| between(oldest.at, at) > KEPT)
        {
            self.readings.pop_front();
        }

        self.readings.push_back(MachineReading {
            at,
            cpu_percent: machine.cpu_percent,
            ram_used_mb: machine.ram_used_mb,
            uptime_s: machine.uptime_s,
        });
    }

    pub fn first(&self) -> Option<&MachineReading> {
        self.readings.front()
    }

    pub fn last(&self) -> Option<&MachineReading> {
        self.readings.back()
    }

    /// One measure's readings, cut wherever some are missing.
    pub fn runs(
        &self,
        measure: impl Fn(&MachineReading) -> Option<f64>,
    ) -> Vec<Vec<(SystemTime, f64)>> {
        let mut runs: Vec<Vec<(SystemTime, f64)>> = Vec::new();
        let mut before: Option<&MachineReading> = None;

        for reading in &self.readings {
            let Some(value) = measure(reading) else {
                before = None;
                continue;
            };

            match runs.last_mut() {
                Some(run) if before.is_some_and(|before| !broken(before, reading)) => {
                    run.push((reading.at, value));
                }
                _ => runs.push(vec![(reading.at, value)]),
            }

            before = Some(reading);
        }

        runs
    }

    /// The processor's average over the last minute, once a whole one was read without a gap: a spike is not a load.
    pub fn sustained_cpu(&self) -> Option<f64> {
        let run = self.runs(|reading| reading.cpu_percent).pop()?;
        let (end, _) = *run.last()?;
        let from = run
            .iter()
            .rposition(|(at, _)| between(*at, end) >= SUSTAINED)?;
        let minute = &run[from..];

        (self.last()?.at == end)
            .then(|| minute.iter().map(|(_, value)| value).sum::<f64>() / minute.len() as f64)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const START: Duration = Duration::from_secs(1_700_000_000);

    fn machine(cpu: Option<f64>, uptime_s: u64) -> Machine {
        let mut machine = json!({
            "hostname": "atelier", "os": "ubuntu", "version": "24.04", "arch": "amd64",
            "cores": 4, "uptime_s": uptime_s, "load": [0.1, 0.1, 0.1],
            "ram_total_mb": 8192, "ram_used_mb": 2048, "swap_mb": 0,
            "disk_total_gb": 100.0, "disk_free_gb": 50.0, "agent_version": "3.5.0"
        });

        if let Some(cpu) = cpu {
            machine["cpu_percent"] = json!(cpu);
        }

        serde_json::from_value(machine).unwrap_or_else(|error| panic!("{error}"))
    }

    fn at(seconds: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + START + Duration::from_secs(seconds)
    }

    fn read(readings: impl IntoIterator<Item = (u64, Option<f64>)>) -> MachineHistory {
        let mut history = MachineHistory::default();

        for (seconds, cpu) in readings {
            history.push(at(seconds), &machine(cpu, 1000 + seconds));
        }

        history
    }

    fn lengths(history: &MachineHistory) -> Vec<usize> {
        history
            .runs(|reading| reading.cpu_percent)
            .iter()
            .map(Vec::len)
            .collect()
    }

    #[test]
    fn fifteen_minutes_are_kept_and_no_more() {
        let history = read((0..1000).map(|beat| (beat * 3, Some(10.))));

        assert_eq!(history.first().map(|first| first.at), Some(at(2997 - 900)));
        assert_eq!(lengths(&history), [301]);
    }

    #[test]
    fn missing_readings_cut_the_line() {
        let beats = [0, 3, 6, 40, 43].map(|seconds| (seconds, Some(10.)));

        assert_eq!(lengths(&read(beats)), [3, 2]);
        assert_eq!(
            lengths(&read([
                (0, Some(1.)),
                (3, None),
                (6, Some(1.)),
                (9, Some(1.))
            ])),
            [1, 2],
            "a reading without the processor is a gap of its line alone"
        );
    }

    #[test]
    fn a_reboot_cuts_the_line_however_quick() {
        let mut history = read([(0, Some(10.)), (3, Some(10.))]);

        history.push(at(12), &machine(Some(80.), 2));

        assert_eq!(lengths(&history), [2, 1]);
    }

    #[test]
    fn a_clock_set_back_starts_again() {
        let mut history = read([(100, Some(10.)), (103, Some(10.))]);

        history.push(at(0), &machine(Some(10.), 2000));

        assert_eq!(lengths(&history), [1]);
    }

    #[test]
    fn the_processor_is_judged_on_a_whole_minute() {
        let busy = |beats: u64| read((0..beats).map(|beat| (beat * 3, Some(100.))));

        assert_eq!(
            busy(20).sustained_cpu(),
            None,
            "fifty-seven seconds are not a minute"
        );
        assert_eq!(busy(21).sustained_cpu(), Some(100.));

        let spiked = read((0..40).map(|beat| (beat * 3, Some(if beat == 39 { 100. } else { 5. }))));

        assert!(spiked.sustained_cpu().is_some_and(|average| average < 12.));
        assert_eq!(
            read((0..40).map(|beat| (beat * 3, None))).sustained_cpu(),
            None
        );
    }
}
