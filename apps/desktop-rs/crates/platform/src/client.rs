use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use ureq::tls::{Certificate, RootCerts, TlsConfig, TlsProvider};
use ureq::{Agent, Body};

use crate::address::{PLATFORM_API_PATH, is_local};
use crate::models::{
    Device, EnrollInput, FleetServer, KeyApprovalReceipt, KeyApprovalSubmission,
    LatestAgentRelease, Listed, Me, PendingKeyApproval, PlatformBackup, Recorded, ReleaseChannel,
    ServerEnrollment,
};

pub const DESKTOP_CLIENT_ID: &str = "pupitre-desktop";

const DEVICE_GRANT_TYPE: &str = "urn:ietf:params:oauth:grant-type:device_code";
const AUTH_BASE_PATH: &str = "/api/auth";
const CONSENT_PATH: &str = "/auth/consent";

/// A platform that accepts the connection and never answers would otherwise leave the wizard stuck silently.
const CALL_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PlatformError {
    /// `local` lets the screen name the console that is not running on this computer.
    #[error("the platform could not be reached: {reason}")]
    Offline { reason: String, local: bool },
    #[error("{message}")]
    Refused {
        status: u16,
        code: String,
        message: String,
        fix: Option<String>,
    },
    #[error("the account must consent in the console: {console}")]
    ConsentRequired { console: String },
    #[error("the platform answered {path} in a form this app does not read")]
    Unreadable { path: String },
    #[error("{message}")]
    DeviceFlow { code: String, message: String },
    #[error("the agent {version} is not published for download")]
    Unpublished { version: String },
    /// The storage refuses in S3's XML, never in the console's envelope.
    #[error("the storage refused the agent {version} (HTTP {status}): {detail}")]
    Storage {
        version: String,
        status: u16,
        detail: String,
    },
}

impl PlatformError {
    pub fn code(&self) -> &str {
        match self {
            Self::Offline { .. } => "offline",
            Self::Refused { code, .. } | Self::DeviceFlow { code, .. } => code,
            Self::ConsentRequired { .. } => "consent_required",
            Self::Unreadable { .. } => "internal",
            Self::Unpublished { .. } | Self::Storage { .. } => "release_not_found",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseDownload {
    pub bytes: Vec<u8>,
    pub storage: String,
}

pub const RELEASE_STORAGE_HEADER: &str = "x-pupitre-release-storage";

const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// An agent binary is tens of megabytes; nothing the platform serves comes near this.
const DOWNLOAD_LIMIT: u64 = 512 * 1024 * 1024;

fn s3_refusal(body: &str) -> String {
    let between = |open: &str, close: &str| {
        let start = body.find(open)? + open.len();
        let end = body[start..].find(close)? + start;
        Some(body[start..end].to_owned())
    };

    [
        between("<Code>", "</Code>"),
        between("<Message>", "</Message>"),
    ]
    .into_iter()
    .flatten()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join(": ")
}

pub(crate) use crate::s3::encode_segment as segment;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DeviceFlowStart {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub verification_uri_complete: String,
    pub expires_in: u64,
    pub interval: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeviceFlowPoll {
    Authorized { token: String, expires_in: u64 },
    Pending,
    SlowDown,
    Expired,
    Denied,
}

/// TLS 1.2 and 1.3 only, verified against the system's roots; redirects are read, never followed.
pub(crate) fn agent(timeout: Duration) -> Agent {
    let roots: Vec<Certificate<'static>> = rustls_native_certs::load_native_certs()
        .certs
        .iter()
        .map(|der| Certificate::from_der(der).to_owned())
        .collect();
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .root_certs(RootCerts::Specific(Arc::new(roots)))
        .unversioned_rustls_crypto_provider(Arc::new(rustls_graviola::default_provider()))
        .build();

    Agent::config_builder()
        .tls_config(tls)
        .http_status_as_error(false)
        .max_redirects(0)
        .timeout_global(Some(timeout))
        .build()
        .new_agent()
}

pub struct PlatformClient {
    base_url: String,
    agent: Agent,
    download: Agent,
}

impl PlatformClient {
    pub fn new(base_url: impl Into<String>) -> Self {
        Self::with_timeout(base_url, CALL_TIMEOUT)
    }

    pub fn with_timeout(base_url: impl Into<String>, timeout: Duration) -> Self {
        Self {
            base_url: base_url.into().trim_end_matches('/').to_owned(),
            agent: agent(timeout),
            download: agent(DOWNLOAD_TIMEOUT.max(timeout)),
        }
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    fn offline(&self, error: &ureq::Error) -> PlatformError {
        PlatformError::Offline {
            reason: error.to_string(),
            local: is_local(&self.base_url),
        }
    }

    fn run<B: ureq::AsSendBody>(
        &self,
        request: Result<ureq::http::Request<B>, ureq::http::Error>,
    ) -> Result<ureq::http::Response<Body>, PlatformError> {
        let request = request.map_err(|error| PlatformError::Offline {
            reason: error.to_string(),
            local: is_local(&self.base_url),
        })?;

        self.agent
            .run(request)
            .map_err(|error| self.offline(&error))
    }

    fn post_auth(&self, path: &str, body: &Value) -> Result<(bool, Value), PlatformError> {
        let url = format!("{}{AUTH_BASE_PATH}{path}", self.base_url);
        let mut response = self
            .agent
            .post(&url)
            .header("accept", "application/json")
            .send_json(body)
            .map_err(|error| self.offline(&error))?;
        let status = response.status();
        let payload = read_json(response.body_mut()).ok_or_else(|| PlatformError::DeviceFlow {
            code: "unexpected_answer".to_owned(),
            message: format!("HTTP {}, no JSON body", status.as_u16()),
        })?;

        Ok((status.is_success(), payload))
    }

    pub fn device_code(&self) -> Result<DeviceFlowStart, PlatformError> {
        let (ok, payload) =
            self.post_auth("/device/code", &json!({ "client_id": DESKTOP_CLIENT_ID }))?;

        if !ok {
            return Err(device_error(&payload, "invalid_request"));
        }

        serde_json::from_value(payload).map_err(|_| PlatformError::Unreadable {
            path: "/device/code".to_owned(),
        })
    }

    pub fn device_token(&self, device_code: &str) -> Result<DeviceFlowPoll, PlatformError> {
        let body = json!({
            "grant_type": DEVICE_GRANT_TYPE,
            "device_code": device_code,
            "client_id": DESKTOP_CLIENT_ID,
        });
        let (ok, payload) = self.post_auth("/device/token", &body)?;

        if ok {
            let token =
                payload["access_token"]
                    .as_str()
                    .ok_or_else(|| PlatformError::Unreadable {
                        path: "/device/token".to_owned(),
                    })?;

            return Ok(DeviceFlowPoll::Authorized {
                token: token.to_owned(),
                expires_in: payload["expires_in"].as_u64().unwrap_or_default(),
            });
        }

        match payload["error"].as_str() {
            Some("authorization_pending") => Ok(DeviceFlowPoll::Pending),
            Some("slow_down") => Ok(DeviceFlowPoll::SlowDown),
            Some("expired_token") => Ok(DeviceFlowPoll::Expired),
            Some("access_denied") => Ok(DeviceFlowPoll::Denied),
            _ => Err(device_error(&payload, "invalid_grant")),
        }
    }

    /// `/api/v1` with the bearer token; an empty body answers `Value::Null`.
    pub fn call(
        &self,
        token: &str,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value, PlatformError> {
        let url = format!("{}{PLATFORM_API_PATH}{path}", self.base_url);
        let request = ureq::http::Request::builder()
            .method(method)
            .uri(&url)
            .header("accept", "application/json")
            .header("authorization", format!("Bearer {token}"));

        let sent = match body {
            Some(body) => self.run(
                request
                    .header("content-type", "application/json")
                    .body(body.to_string()),
            ),
            None => self.run(request.body(())),
        };
        let mut response = sent?;
        let status = response.status();
        let payload = read_json(response.body_mut());

        if status.is_success() {
            return Ok(payload.unwrap_or(Value::Null));
        }

        Err(self.failure(status.as_u16(), payload.unwrap_or(Value::Null)))
    }

    pub fn read<T: DeserializeOwned>(&self, token: &str, path: &str) -> Result<T, PlatformError> {
        self.exchange(token, "GET", path, None)
    }

    /// An answer off the contract means an app older than the platform.
    fn exchange<T: DeserializeOwned>(
        &self,
        token: &str,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<T, PlatformError> {
        let value = self.call(token, method, path, body)?;
        let bare = path.split('?').next().unwrap_or(path).to_owned();

        serde_json::from_value(value).map_err(|_| PlatformError::Unreadable { path: bare })
    }

    pub fn me(&self, token: &str) -> Result<Me, PlatformError> {
        self.read(token, "/me")
    }

    pub fn switch_organization(
        &self,
        token: &str,
        organization_id: &str,
    ) -> Result<Me, PlatformError> {
        let body = json!({ "organization_id": organization_id });

        self.exchange(token, "PATCH", "/me", Some(&body))
    }

    /// Records the version of the data text the screen showed; refused unless it is the current one.
    pub fn consent(&self, token: &str, version: &str) -> Result<(), PlatformError> {
        self.call(
            token,
            "POST",
            "/me/consent",
            Some(&json!({ "version": version })),
        )
        .map(drop)
    }

    pub fn devices(&self, token: &str) -> Result<Vec<Device>, PlatformError> {
        self.read::<Listed<Device>>(token, "/me/devices")
            .map(|listed| listed.data)
    }

    pub fn add_device(
        &self,
        token: &str,
        name: &str,
        public_key: &str,
    ) -> Result<Device, PlatformError> {
        let body = json!({ "name": name, "public_key": public_key });

        self.exchange::<Recorded<Device>>(token, "POST", "/me/devices", Some(&body))
            .map(|recorded| recorded.data)
    }

    pub fn remove_device(&self, token: &str, device_id: &str) -> Result<(), PlatformError> {
        self.call(
            token,
            "DELETE",
            &format!("/me/devices/{}", segment(device_id)),
            None,
        )
        .map(drop)
    }

    pub fn servers(&self, token: &str) -> Result<Vec<FleetServer>, PlatformError> {
        self.read::<Listed<FleetServer>>(token, "/me/servers")
            .map(|listed| listed.data)
    }

    pub fn enroll(
        &self,
        token: &str,
        input: &EnrollInput,
    ) -> Result<ServerEnrollment, PlatformError> {
        let body = serde_json::to_value(input).unwrap_or_default();

        self.exchange(token, "POST", "/servers/enroll", Some(&body))
    }

    /// Two-stage: the first call revokes, the second erases the row; an erased row answers `not_found`.
    pub fn delete_server(&self, token: &str, server_id: &str) -> Result<(), PlatformError> {
        self.call(
            token,
            "DELETE",
            &format!("/servers/{}", segment(server_id)),
            None,
        )
        .map(drop)
    }

    pub fn latest_agent_release(
        &self,
        token: &str,
        arch: &str,
        channel: Option<ReleaseChannel>,
    ) -> Result<LatestAgentRelease, PlatformError> {
        let mut path = format!("/releases/agent/latest?arch={}", segment(arch));

        if let Some(channel) = channel {
            let named = serde_json::to_value(channel).unwrap_or_default();
            path.push_str(&format!("&channel={}", named.as_str().unwrap_or_default()));
        }

        self.read(token, &path)
    }

    pub fn key_approvals(&self, token: &str) -> Result<Vec<PendingKeyApproval>, PlatformError> {
        self.read::<Listed<PendingKeyApproval>>(token, "/me/key-approvals")
            .map(|listed| listed.data)
    }

    pub fn approve_key(
        &self,
        token: &str,
        approval: &KeyApprovalSubmission,
    ) -> Result<KeyApprovalReceipt, PlatformError> {
        let body = serde_json::to_value(approval).unwrap_or_default();

        self.exchange::<Recorded<KeyApprovalReceipt>>(
            token,
            "POST",
            "/me/key-approvals",
            Some(&body),
        )
        .map(|recorded| recorded.data)
    }

    /// Every backup of the organization, or only one server's.
    pub fn backups(
        &self,
        token: &str,
        server_id: Option<&str>,
    ) -> Result<Vec<PlatformBackup>, PlatformError> {
        let path = server_id.map_or_else(
            || "/backups".to_owned(),
            |server| format!("/servers/{}/backups", segment(server)),
        );

        self.read::<Listed<PlatformBackup>>(token, &path)
            .map(|listed| listed.data)
    }

    pub fn backup_restored(
        &self,
        token: &str,
        backup_id: &str,
        server_id: &str,
    ) -> Result<(), PlatformError> {
        let body = json!({ "server_id": server_id });

        self.call(
            token,
            "POST",
            &format!("/backups/{}/restored", segment(backup_id)),
            Some(&body),
        )
        .map(drop)
    }

    /// The platform answers with a 303 to the storage, which is read without the bearer.
    pub fn download_release(
        &self,
        token: &str,
        version: &str,
        arch: &str,
    ) -> Result<ReleaseDownload, PlatformError> {
        let url = format!(
            "{}{PLATFORM_API_PATH}/releases/agent/{}?arch={}",
            self.base_url,
            segment(version),
            segment(arch)
        );
        let mut redirect = self
            .download
            .get(&url)
            .header("authorization", format!("Bearer {token}"))
            .call()
            .map_err(|error| self.offline(&error))?;
        let status = redirect.status().as_u16();

        if status != 303 {
            let payload = read_json(redirect.body_mut()).unwrap_or(Value::Null);

            return Err(self.failure(status, payload));
        }

        let header = |name: &str| {
            redirect
                .headers()
                .get(name)
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned)
        };
        let storage = header(RELEASE_STORAGE_HEADER).unwrap_or_else(|| "r2".to_owned());
        let location = header("location").unwrap_or_default();

        if storage != "r2" || location.is_empty() {
            return Err(PlatformError::Unpublished {
                version: version.to_owned(),
            });
        }

        let mut binary = self
            .download
            .get(&location)
            .call()
            .map_err(|error| self.offline(&error))?;
        let status = binary.status().as_u16();

        if !(200..300).contains(&status) {
            let body = binary.body_mut().read_to_string().unwrap_or_default();

            return Err(PlatformError::Storage {
                version: version.to_owned(),
                status,
                detail: s3_refusal(&body),
            });
        }

        let bytes = binary
            .body_mut()
            .with_config()
            .limit(DOWNLOAD_LIMIT)
            .read_to_vec()
            .map_err(|error| self.offline(&error))?;

        Ok(ReleaseDownload { bytes, storage })
    }

    fn failure(&self, status: u16, payload: Value) -> PlatformError {
        let carried = &payload["error"];
        let code = carried["code"].as_str();
        let message = carried["message"].as_str();

        if code == Some("consent_required") {
            return PlatformError::ConsentRequired {
                console: format!("{}{CONSENT_PATH}", self.base_url),
            };
        }

        match message {
            Some(message) => PlatformError::Refused {
                status,
                code: code.unwrap_or("internal").to_owned(),
                message: message.to_owned(),
                fix: carried["fix"].as_str().map(str::to_owned),
            },
            None => PlatformError::Refused {
                status,
                code: if status == 401 {
                    "unauthenticated"
                } else {
                    "internal"
                }
                .to_owned(),
                message: format!("the platform refused the call (HTTP {status})"),
                fix: None,
            },
        }
    }
}

pub(crate) fn read_json(body: &mut Body) -> Option<Value> {
    body.read_json::<Value>().ok()
}

// OAuth device errors carry `error`; Better Auth refusals carry `code` and `message`.
fn device_error(payload: &Value, fallback: &str) -> PlatformError {
    let code = payload["error"]
        .as_str()
        .or_else(|| payload["code"].as_str())
        .unwrap_or(fallback)
        .to_owned();
    let message = payload["error_description"]
        .as_str()
        .or_else(|| payload["message"].as_str())
        .unwrap_or(&code)
        .to_owned();

    PlatformError::DeviceFlow { code, message }
}
