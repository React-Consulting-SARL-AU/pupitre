use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountLicense {
    None,
    Valid,
    Grace,
    Suspended,
}

impl AccountLicense {
    /// Grace still lets everything run.
    pub fn is_licensed(self) -> bool {
        matches!(self, Self::Valid | Self::Grace)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrgRole {
    Owner,
    Admin,
    Member,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrganizationState {
    Active,
    Suspended,
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServerStatus {
    Enrolling,
    Active,
    Grace,
    Suspended,
    Revoked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReleaseChannel {
    Stable,
    Beta,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct User {
    pub id: String,
    pub email: String,
    pub name: String,
    pub image: Option<String>,
    pub locale: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Membership {
    pub id: String,
    pub name: String,
    pub slug: String,
    pub state: OrganizationState,
    pub role: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveOrganization {
    pub id: String,
    pub name: String,
    pub slug: String,
    pub state: OrganizationState,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeServers {
    pub used: u32,
    pub limit: u32,
}

/// The seats a licence adds to the free servers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LicenseGrant {
    pub status: String,
    pub seats: u32,
    pub current_period_end: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DataConsent {
    pub version: String,
    pub accepted_at: String,
}

/// `GET /me`; fields an older platform leaves out read as their default.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Me {
    pub user: User,
    pub organizations: Vec<Membership>,
    pub active_organization: Option<ActiveOrganization>,
    pub role: Option<OrgRole>,
    pub platform_role: Option<OrgRole>,
    #[serde(default)]
    pub platform_can_act: bool,
    pub license: AccountLicense,
    pub servers: Option<MeServers>,
    pub license_grant: Option<LicenseGrant>,
    #[serde(default)]
    pub data_consent: Option<DataConsent>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrganizationRef {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FleetServer {
    pub id: String,
    pub name: String,
    pub host: Option<String>,
    pub port: u16,
    pub user: String,
    pub host_fingerprint: Option<String>,
    pub status: ServerStatus,
    pub key_ready: bool,
    pub organization: OrganizationRef,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub public_key: String,
    pub fingerprint: String,
    pub last_used_at: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnrollRelease {
    pub version: String,
    pub url: String,
    pub sha256: String,
    pub signature: String,
    pub channel: ReleaseChannel,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerEnrollment {
    pub server_id: String,
    pub enrollment_token: String,
    pub release: EnrollRelease,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnrollProbe {
    pub arch: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnrollInput {
    pub device_id: String,
    pub host: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssh_user: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<String>,
    pub probe: EnrollProbe,
}

/// Enough to name and verify a version of the agent, not to read it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LatestAgentRelease {
    pub version: String,
    pub arch: String,
    pub sha256: String,
    pub signature: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyApprovalReceipt {
    pub server_id: String,
    pub device_id: String,
    pub signer: String,
    pub issued_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingDevice {
    pub id: String,
    pub name: String,
    pub fingerprint: String,
    pub public_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingUser {
    pub id: String,
    pub name: String,
    pub email: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingKeyApproval {
    pub server: OrganizationRef,
    pub device: PendingDevice,
    pub user: PendingUser,
    /// The caller's devices that server trusts: another device can sign, but the agent would not take it.
    pub signers: Vec<String>,
    pub reported_at: String,
}

/// A signed approval, as the agent's `KeyApproval` definition reads it, plus the signing device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyApprovalSubmission {
    pub server_id: String,
    pub public_key: String,
    pub user_id: String,
    pub issued_at: String,
    pub signer: String,
    pub signature: String,
    pub device_id: String,
}

/// A backup the platform keeps the declaration of, with the server it came from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlatformBackup {
    #[serde(flatten)]
    pub declaration: contract::schema::BackupDeclaration,
    /// `None` once that server is gone.
    pub server_id: Option<String>,
    pub server_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct Listed<T> {
    pub(crate) data: Vec<T>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct Recorded<T> {
    pub(crate) data: T,
}
