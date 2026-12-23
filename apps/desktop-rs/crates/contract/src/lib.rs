pub mod backup;
pub mod commands;
pub mod compat;
mod envelope;
pub mod fields;
mod helpers;
pub mod instant;
pub mod naming;
pub mod ports;
pub mod schema;

pub use envelope::{AgentError, Event, Incoming, Request};
pub use schema::FREE_SERVERS;
pub use schema::{
    ActionResult, ConfigRevision, ConfigState, HelloParams, HelloResult, License, LogEvent,
    Machine, Pkgmgr, Process, ProcessState, Project, ProjectBranchesResult, ProjectGitStatusResult,
    ProjectLogsParams, ProjectLogsResult, ProjectName, ProjectState, ProjectSyncResult,
    ProjectTarget, ProjectTargetState, ProjectsList, Route, Service, ServiceState, Session,
    SessionKind, SnapshotResult, SudoRule,
};

pub const PROTOCOL_VERSION: u32 = 3;
