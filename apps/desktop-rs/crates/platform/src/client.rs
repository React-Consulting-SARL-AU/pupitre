use std::time::Duration;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use ureq::http::Request;

use crate::address::{PLATFORM_API_PATH, is_local};
use crate::http::{ANSWER_LIMIT, Answer, Http, never};
use crate::models::{
    Device, EnrollInput, FleetServer, KeyApprovalReceipt, KeyApprovalSubmission,
    LatestAgentRelease, Listed, Me, PendingKeyApproval, PlatformBackup, Recorded, ReleaseChannel,
    ServerEnrollment,
};

pub use contract::schema::DESKTOP_CLIENT_ID;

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

/// Every call is bounded from its start, the system's roots and the TLS setup included.
pub struct PlatformClient {
    base_url: String,
    http: Http,
    download: Http,
}

impl PlatformClient {
    pub fn new(base_url: impl Into<String>) -> Self {
        Self::with_timeout(base_url, CALL_TIMEOUT)
    }

    pub fn with_timeout(base_url: impl Into<String>, timeout: Duration) -> Self {
        Self {
            base_url: base_url.into().trim_end_matches('/').to_owned(),
            http: Http::new(timeout, ANSWER_LIMIT),
            download: Http::new(DOWNLOAD_TIMEOUT.max(timeout), DOWNLOAD_LIMIT),
        }
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    fn offline(&self, reason: String) -> PlatformError {
        PlatformError::Offline {
            reason,
            local: is_local(&self.base_url),
        }
    }

    fn run(
        &self,
        http: &Http,
        request: Result<Request<Vec<u8>>, ureq::http::Error>,
        stop: &dyn Fn() -> bool,
    ) -> Result<Answer, PlatformError> {
        let request = request.map_err(|error| self.offline(error.to_string()))?;

        http.exchange(request, stop)
            .map_err(|unanswered| self.offline(unanswered.reason()))
    }

    fn post_auth(
        &self,
        path: &str,
        body: &Value,
        stop: &dyn Fn() -> bool,
    ) -> Result<(bool, Value), PlatformError> {
        let request = Request::builder()
            .method("POST")
            .uri(format!("{}{AUTH_BASE_PATH}{path}", self.base_url))
            .header("accept", "application/json")
            .header("content-type", "application/json")
            .body(body.to_string().into_bytes());
        let answer = self.run(&self.http, request, stop)?;
        let payload = answer.json().ok_or_else(|| PlatformError::DeviceFlow {
            code: "unexpected_answer".to_owned(),
            message: format!("HTTP {}, no JSON body", answer.status),
        })?;

        Ok(((200..300).contains(&answer.status), payload))
    }

    pub fn device_code(&self) -> Result<DeviceFlowStart, PlatformError> {
        let (ok, payload) = self.post_auth(
            "/device/code",
            &json!({ "client_id": DESKTOP_CLIENT_ID }),
            &never,
        )?;

        if !ok {
            return Err(device_error(&payload, "invalid_request"));
        }

        serde_json::from_value(payload).map_err(|_| PlatformError::Unreadable {
            path: "/device/code".to_owned(),
        })
    }

    /// `stop` is the sign-in's cancel: a poll in flight is abandoned, not waited for.
    pub fn device_token(
        &self,
        device_code: &str,
        stop: &dyn Fn() -> bool,
    ) -> Result<DeviceFlowPoll, PlatformError> {
        let body = json!({
            "grant_type": DEVICE_GRANT_TYPE,
            "device_code": device_code,
            "client_id": DESKTOP_CLIENT_ID,
        });
        let (ok, payload) = self.post_auth("/device/token", &body, stop)?;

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
        let request = Request::builder()
            .method(method)
            .uri(&url)
            .header("accept", "application/json")
            .header("authorization", format!("Bearer {token}"));
        let request = match body {
            Some(body) => request
                .header("content-type", "application/json")
                .body(body.to_string().into_bytes()),
            None => request.body(Vec::new()),
        };
        let answer = self.run(&self.http, request, &never)?;
        let payload = answer.json().unwrap_or(Value::Null);

        if (200..300).contains(&answer.status) {
            return Ok(payload);
        }

        Err(self.failure(answer.status, payload))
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
        let request = Request::get(&url)
            .header("authorization", format!("Bearer {token}"))
            .body(Vec::new());
        let redirect = self.run(&self.download, request, &never)?;

        if redirect.status != 303 {
            return Err(self.failure(redirect.status, redirect.json().unwrap_or(Value::Null)));
        }

        let storage = redirect
            .header(RELEASE_STORAGE_HEADER)
            .unwrap_or_else(|| "r2".to_owned());
        let location = redirect.header("location").unwrap_or_default();

        if storage != "r2" || location.is_empty() {
            return Err(PlatformError::Unpublished {
                version: version.to_owned(),
            });
        }

        let binary = self.run(
            &self.download,
            Request::get(&location).body(Vec::new()),
            &never,
        )?;

        if !(200..300).contains(&binary.status) {
            return Err(PlatformError::Storage {
                version: version.to_owned(),
                status: binary.status,
                detail: s3_refusal(&binary.text()),
            });
        }

        Ok(ReleaseDownload {
            bytes: binary.body,
            storage,
        })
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
