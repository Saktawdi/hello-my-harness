//! Shared application engine. Inputs and results are values, never terminal handles.
#![forbid(unsafe_code)]

pub mod doctor;
pub mod flywheel;
pub mod host;
pub mod project;
pub mod registry;
pub mod source;
pub mod uat;

use serde::Serialize;
use serde_json::Value;
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct Engine {
    pub home: PathBuf,
    pub data: PathBuf,
}

impl Engine {
    pub fn new(home: PathBuf) -> Self {
        // Resolve the trusted home once. Guard still checks every child, including
        // the data directory. A fresh profile may not exist until the first write.
        let home = registry::canonical(&home).unwrap_or(home);
        Self {
            data: home.join(".hello-my-harness"),
            home,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Code {
    ErrIo,
    ErrConfig,
    ErrArguments,
    ErrGit,
    ErrNetwork,
    ErrPublicPat,
    ErrTimeout,
    ErrKeyring,
    ErrNotRepository,
    ErrSourceInvalid,
    ErrSourceMissing,
    ErrSourceRef,
    ErrHostUnknown,
    ErrBackupMissing,
    ErrProjectMissing,
    ErrMcpInvalid,
    ErrManualRequired,
    SecretMissing,
    ErrTtyRequired,
    ErrConflict,
    ErrAmbiguousSlot,
    ErrDriftConflict,
    ErrSourceInUse,
    ErrUnsafePath,
    ErrUatNotGitignored,
    ErrUatTracked,
    ErrVaultIntegrity,
    ErrSecretInput,
    ErrPreflight,
    ErrRedaction,
    ErrOrigin,
    ErrCdp,
    ErrReadOnly,
    ErrBudget,
    ErrSecretFormat,
    ErrActiveJourney,
    ErrUnsupported,
}

#[derive(Debug, Serialize)]
pub struct Error {
    pub code: Code,
    pub params: Value,
}

impl Code {
    pub fn with(self, params: Value) -> Error {
        Error { code: self, params }
    }
}

impl From<Code> for Error {
    fn from(code: Code) -> Self {
        code.with(serde_json::json!({}))
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Code::ErrIo.with(serde_json::json!({"kind":format!("{:?}",e.kind())}))
    }
}

impl From<serde_json::Error> for Error {
    fn from(_: serde_json::Error) -> Self {
        Code::ErrConfig.into()
    }
}

pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod tests;
