mod account;
mod address;
mod agent_update;
mod client;
mod enrollment;
mod fleet;
mod http;
mod key_approvals;
mod models;
mod release;
mod s3;
mod third_party;

pub use s3::{
    BackupStorage, ObjectAddress, ProbeDeps, ProbeRefusal, SignedRequest, amz_date_of,
    encode_segment, object_address, probe_bucket, sign_v4,
};

pub use third_party::{
    CheckError, CloudflareApi, CloudflareZone, ConnectionAccount, ConnectionCheck, DnsRecord,
    Endpoints, GithubRepo, ProviderError, RECORD_COMMENT, accounts_of_token, check_token,
    chosen_account, github_repos, verify_cloudflare_token,
};

pub use key_approvals::{
    ApprovalSigner, KEY_APPROVAL_NAMESPACE, KeyApprovalError, KeyApprovalFields, KeyApprovals,
    KeyApprovalsDeps, SshKeygenSigner, is_approved_key, issued_at_of, key_approval_message,
    public_key_fingerprint, submission_fits,
};

pub use agent_update::{
    AgentOffer, AgentRequests, AgentUpdateDeps, AgentUpdateState, AgentUpgradeOutcome,
    MachineFacts, OfferSource, SharedReads, ShellProbe, UpdateError, VersionOrder,
    compare_versions, judged_for_app, machine_facts, offer_for, order_of, owes_migration,
    platform_answers, read_agent_update, run_agent_upgrade, run_migrate, run_module_upgrade,
    verdict_of, version_core,
};
pub use enrollment::{
    EnrollmentDeps, EnrollmentError, EnrollmentSummary, PreparedAgent, enroll_input, prepare_agent,
    summary_of,
};
pub use fleet::{FleetMerge, FleetMergeInput, ServerGrant, merge_fleet};
pub use http::close_all;

pub use account::{
    Account, AccountDeps, AccountDevice, AccountError, AccountIdentity, AccountMembership,
    AccountOrganization, AccountState, AccountVault, AccountView, Clock, Enrollment, RightSource,
    SignInProgress, TOLERANCE_MS, UsageRight, console_url_of, device_of, identity_of, refusal_for,
    usage_right_of,
};
pub use address::{
    BuildKind, Origins, PLATFORM_API_PATH, PlatformAddress, SITE_ORIGIN, SUPPORT_CONTACT, is_local,
};
pub use client::{
    DESKTOP_CLIENT_ID, DeviceFlowPoll, DeviceFlowStart, PlatformClient, PlatformError,
    RELEASE_STORAGE_HEADER, ReleaseDownload,
};
pub use models::{
    AccountLicense, ActiveOrganization, DataConsent, Device, EnrollInput, EnrollProbe,
    EnrollRelease, FleetServer, KeyApprovalReceipt, KeyApprovalSubmission, LatestAgentRelease,
    LicenseGrant, Me, MeServers, Membership, OrgRole, OrganizationRef, OrganizationState,
    PendingDevice, PendingKeyApproval, PendingUser, PlatformBackup, ReleaseChannel,
    ServerEnrollment, ServerStatus, User,
};
pub use release::{ReleaseFingerprint, ReleaseRefusal, check_agent_release, signed_message};
