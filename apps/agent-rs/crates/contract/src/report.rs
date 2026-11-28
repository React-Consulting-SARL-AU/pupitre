use gocompat::time::rfc3339;
use i18n::t;
use time::OffsetDateTime;

use crate::{ModuleStatus, Report, StepStatus};

impl Report {
    /// For a run that died unfinished: open steps fail, and the end is set so a reader stops waiting.
    pub fn interrupted(&self, now: OffsetDateTime) -> Report {
        if !self.finished_at.is_empty() {
            return self.clone();
        }

        let mut closed = self.clone();

        for module in &mut closed.modules {
            let mut interrupted = false;

            for step in &mut module.steps {
                if step.status == StepStatus::Start {
                    step.status = StepStatus::Fail;
                    step.message = t!("report.interrupted");
                    interrupted = true;
                }
            }

            if interrupted {
                module.status = ModuleStatus::Fail;

                if !closed.failed.contains(&module.id) {
                    closed.failed.push(module.id.clone());
                }
            }
        }

        closed.finished_at = rfc3339(now);

        closed
    }
}

#[cfg(test)]
mod tests {
    use time::macros::datetime;

    use crate::{ModuleReport, ReportStep, validate_value};

    use super::*;

    #[test]
    fn interrupted_closes_every_open_step_as_a_failure() {
        let report = Report {
            started_at: "2026-09-04T12:00:00Z".into(),
            modules: vec![
                ModuleReport {
                    id: "core.system".into(),
                    status: ModuleStatus::Ok,
                    steps: vec![ReportStep { step: "apt".into(), status: StepStatus::Ok, ms: 3, ..Default::default() }],
                },
                ModuleReport {
                    id: "db.postgres".into(),
                    status: ModuleStatus::Ok,
                    steps: vec![
                        ReportStep { step: "apt".into(), status: StepStatus::Ok, ms: 3, ..Default::default() },
                        ReportStep {
                            step: "cluster".into(),
                            status: StepStatus::Start,
                            replay: "pupitred install --only=db.postgres".into(),
                            ..Default::default()
                        },
                    ],
                },
            ],
            ..Default::default()
        };

        let closed = report.interrupted(datetime!(2026-09-04 12:30 UTC));

        assert_eq!(closed.finished_at, "2026-09-04T12:30:00Z");

        let step = &closed.modules[1].steps[1];
        assert!(step.status == StepStatus::Fail && !step.message.is_empty() && !step.replay.is_empty());
        assert_eq!(closed.modules[1].status, ModuleStatus::Fail);
        assert_eq!(closed.failed, vec!["db.postgres".to_string()]);
        assert_eq!(closed.modules[0].status, ModuleStatus::Ok);
        assert_eq!(report.modules[1].steps[1].status, StepStatus::Start);

        validate_value("ReportResult", &closed).unwrap();
    }

    #[test]
    fn interrupted_leaves_a_finished_report_alone() {
        let report = Report {
            started_at: "2026-09-04T12:00:00Z".into(),
            finished_at: "2026-09-04T12:01:00Z".into(),
            failed: vec!["db.postgres".into()],
            ..Default::default()
        };

        let closed = report.interrupted(OffsetDateTime::now_utc());

        assert_eq!(closed.finished_at, report.finished_at);
        assert_eq!(closed.failed.len(), 1);
    }
}
