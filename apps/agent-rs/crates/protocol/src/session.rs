use std::sync::atomic::Ordering;

use contract::{ConfigRevision, ErrorCode, License, Verdict};
use gocompat::json::is_zero;
use i18n::t;
use serde::{Deserialize, Serialize};

use crate::{Context, Error, Server};

#[derive(Deserialize)]
struct HelloParams {
    #[serde(default)]
    app_version: String,
    #[serde(default)]
    protocol: i64,
    #[serde(default)]
    locale: String,
}

#[derive(Serialize)]
pub(crate) struct HelloResult {
    agent_version: String,
    protocol: i64,
    #[serde(skip_serializing_if = "is_zero")]
    server_id: String,
    license: License,
    capabilities: Vec<String>,
    /// Absent from pre-ledger agents, which the app rightly reads as a current configuration.
    #[serde(skip_serializing_if = "Option::is_none")]
    config: Option<ConfigRevision>,
}

#[derive(Serialize)]
pub(crate) struct PingResult {
    ts: String,
}

impl Server {
    pub(crate) fn hello(&self, ctx: &Context, raw: &str) -> Result<HelloResult, Error> {
        let params: HelloParams = gocompat::json::unmarshal(raw.as_bytes())
            .map_err(|error| Error::bad_request(t!("protocol.params.invalid", error.to_string())))?;

        let agent_version = &self.options.agent_version;

        if params.protocol != contract::protocol_version() {
            return Err(self.mismatch(&params.app_version, params.protocol));
        }

        // The same protocol is not enough: an app below this agent's floor cannot open the session its gestures need.
        if contract::compatibility(&params.app_version, agent_version) == Verdict::AppTooOld
            && !contract::app_floor(agent_version).is_empty()
        {
            return Err(self.app_too_old(&params.app_version));
        }

        if !params.locale.is_empty() {
            i18n::use_locale(&params.locale);
        }

        if let Some(greeted) = &ctx.greeted {
            greeted.store(true, Ordering::SeqCst);
        }

        Ok(HelloResult {
            agent_version: agent_version.clone(),
            protocol: contract::protocol_version(),
            server_id: self.options.server_id.as_ref().map(|server_id| server_id()).unwrap_or_default(),
            license: self.license().license,
            capabilities: self.announced(),
            config: self.options.config.as_ref().map(|_| self.config()),
        })
    }

    /// The commands, then the parameter fields added since, which an app only sends to an agent naming them.
    fn announced(&self) -> Vec<String> {
        let mut capabilities = self.capabilities();

        if self.has("project.add") {
            capabilities.push(contract::PROJECT_RULES.port_span_capability.clone());
            capabilities.push(contract::PROJECT_RULES.repo_capability.clone());
            capabilities.push(contract::PROJECT_RULES.dir_capability.clone());
            capabilities.push(contract::PROJECT_RULES.bare_capability.clone());
            capabilities.push(contract::PROJECT_RULES.naming_capability.clone());
            capabilities.sort();
        }

        capabilities
    }

    // Without a compatibility sheet entry (dev builds) only the protocol number is left, which cannot say which side is behind.
    fn mismatch(&self, app_version: &str, spoken: i64) -> Error {
        let agent_version = &self.options.agent_version;

        match contract::compatibility(app_version, agent_version) {
            Verdict::AppTooOld => self.app_too_old(app_version),
            Verdict::AgentTooOld => {
                let floor = contract::agent_floor(app_version);

                Error::new(ErrorCode::ProtocolMismatch, t!("protocol.agent.too_old", agent_version, app_version, &floor))
                    .with_fix(t!("protocol.agent.too_old.fix", &floor))
            }
            _ => Error::new(ErrorCode::ProtocolMismatch, t!("protocol.mismatch", spoken, contract::protocol_version()))
                .with_fix(t!("protocol.mismatch.fix", contract::protocol_version())),
        }
    }

    fn app_too_old(&self, app_version: &str) -> Error {
        let agent_version = &self.options.agent_version;
        let floor = contract::app_floor(agent_version);

        Error::new(ErrorCode::ProtocolMismatch, t!("protocol.app.too_old", app_version, agent_version, &floor))
            .with_fix(t!("protocol.app.too_old.fix", &floor))
    }

    pub(crate) fn ping(&self) -> PingResult {
        PingResult { ts: gocompat::time::rfc3339((self.options.now)()) }
    }
}
