//! Shared application engine. Inputs and results are values, never terminal handles.
#![forbid(unsafe_code)]

pub mod doctor;
pub mod flywheel;
pub mod host;
pub mod project;
pub mod registry;
pub mod source;
pub mod uat;
pub mod update;

use serde::{Deserialize, Serialize};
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

macro_rules! define_codes {
    ($($code:ident),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "SCREAMING_SNAKE_CASE")]
        pub enum Code { $($code),+ }

        impl Code {
            pub const ALL: &'static [Self] = &[$(Self::$code),+];
        }
    };
}

define_codes! {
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
    ErrChecksum,
    ErrSignature,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Error {
    pub code: Code,
    pub params: Value,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Keep untrusted metadata and local paths out of generic error logs.
        match serde_json::to_value(self.code) {
            Ok(Value::String(code)) => f.write_str(&code),
            _ => write!(f, "{:?}", self.code),
        }
    }
}

impl std::error::Error for Error {}

fn keyring_error(error: keyring::Error) -> Error {
    use keyring::Error::*;
    let reason = match error {
        NoEntry => "KEYRING_MISSING",
        NoStorageAccess(_) => "KEYRING_ACCESS",
        PlatformFailure(_) => "KEYRING_PLATFORM",
        BadEncoding(_) => "KEYRING_ENCODING",
        TooLong(..) | Invalid(..) => "KEYRING_INVALID",
        Ambiguous(_) => "KEYRING_AMBIGUOUS",
        _ => "KEYRING_OTHER",
    };
    Code::ErrKeyring.with(serde_json::json!({"reason":reason}))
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
