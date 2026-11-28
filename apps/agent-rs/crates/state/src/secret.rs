use contract::ErrorCode;
use i18n::t;
use modules::not_installed;

use crate::snapshot::unknown_service;
use crate::{Reader, Result};

impl Reader {
    /// The value goes to the caller alone: never logged, never persisted, never put in the result envelope.
    pub fn service_secret(&self, id: &str, key: &str) -> Result<String> {
        let Some(module) = self.module(id) else {
            return Err(unknown_service(id).into());
        };

        let ctx = self.module_context(module.as_ref());
        let status = module.status(&ctx)?;

        if !status.installed {
            return Err(not_installed(id, &module.manifest().name).into());
        }

        if !status.credentials.values().any(|env_key| env_key == key) {
            return Err(protocol::Error::new(ErrorCode::BadRequest, t!("state.secret.foreign", key, id))
                .with_fix(t!("state.secret.foreign.fix", id))
                .into());
        }

        match sys::env::get(&ctx, key)? {
            Some(value) if !value.is_empty() => Ok(value),
            _ => Err(protocol::Error::new(ErrorCode::BadRequest, t!("state.secret.missing", key))
                .with_fix(t!("state.secret.missing.fix", id))
                .into()),
        }
    }
}
