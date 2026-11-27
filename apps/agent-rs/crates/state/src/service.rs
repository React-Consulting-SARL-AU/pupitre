use contract::{ErrorCode, ServiceStatus};
use gocompat::context::Context as Channel;
use i18n::t;
use sys::systemd;

use crate::{Reader, Result};

type Act = fn(&dyn sys::Context, &str) -> sys::Result<()>;

impl Reader {
    pub fn start_service(&self, id: &str) -> Result<ServiceStatus> {
        self.drive(id, systemd::start)
    }

    pub fn stop_service(&self, id: &str) -> Result<ServiceStatus> {
        self.drive(id, systemd::stop)
    }

    pub fn restart_service(&self, id: &str) -> Result<ServiceStatus> {
        self.drive(id, systemd::restart)
    }

    /// Answers the unit's state re-read after the action; credentials stay with service.status, which no store holds.
    fn drive(&self, id: &str, act: Act) -> Result<ServiceStatus> {
        let service = self.unit_of(id)?;

        let mut body = |ctx: &modules::Context| -> modules::Result<()> { Ok(act(ctx, &service.unit)?) };

        let driven = match &self.options.command {
            Some(command) => command(id, &mut body),
            None => body(&self.module_context(self.module(id).expect("unit_of read the module").as_ref())),
        };

        if let Err(error) = driven {
            return Err(refused(&service, error));
        }

        let mut driven = self.service_status(id)?;
        driven.credentials.clear();

        Ok(driven)
    }

    pub fn service_logs(&self, id: &str, lines: i64) -> Result<Vec<String>> {
        let service = self.unit_of(id)?;

        systemd::journal(self.ctx(), &service.unit, tail_of(lines)).map_err(|error| unreadable(&service, &error.to_string()))
    }

    pub fn follow_service(&self, channel: &Channel, id: &str, lines: i64, emit: &mut dyn FnMut(&str)) -> Result<()> {
        let service = self.unit_of(id)?;
        let limit = self.options.follow.limit.try_into().unwrap_or_default();

        systemd::follow(self.ctx(), channel, &service.unit, tail_of(lines), limit, emit)
            .map_err(|error| unreadable(&service, &error.to_string()))
    }

    /// A module without a unit (core.*, a tool) is refused rather than driving an empty unit name.
    fn unit_of(&self, id: &str) -> Result<ServiceStatus> {
        let service = self.service_status(id)?;

        if service.unit.is_empty() {
            return Err(protocol::Error::new(ErrorCode::BadRequest, t!("state.service.noUnit", &service.name))
                .with_fix(t!("state.service.noUnit.fix"))
                .into());
        }

        Ok(service)
    }
}

fn unreadable(service: &ServiceStatus, cause: &str) -> modules::Error {
    protocol::Error::new(ErrorCode::Internal, t!("state.service.journal.unreadable", &service.name, cause)).into()
}

fn refused(service: &ServiceStatus, error: modules::Error) -> modules::Error {
    if error.is::<protocol::Error>() {
        return error;
    }

    protocol::Error::new(ErrorCode::Internal, t!("state.service.refused", &service.name, error.to_string()))
        .with_fix(t!("state.service.refused.fix", &service.id))
        .into()
}

pub(crate) fn tail_of(lines: i64) -> i64 {
    if lines <= 0 {
        return tmux::DEFAULT_LINES as i64;
    }

    lines
}
