//! Disk contract shared with the desktop client. Lock a stable sidecar, not the
//! JSON inode which is replaced on every successful mutation.
use crate::{Code, Engine, Result, host::Host, project::Project, source::Source};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{ErrorKind, Write},
    path::{Component, Path, PathBuf},
    time::{Duration, Instant},
};

#[derive(Default, Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
pub enum Theme {
    Light,
    Dark,
    #[default]
    System,
}

#[derive(Default, Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    #[default]
    #[serde(rename = "zh-CN")]
    Chinese,
    #[serde(rename = "en-US")]
    English,
}

#[derive(Default, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub sources: Vec<Source>,
    pub active_source: Option<String>,
    pub theme: Theme,
    pub language: Language,
    pub shortcuts: BTreeMap<String, String>,
    pub custom_hosts: BTreeMap<String, Host>,
    #[serde(flatten)]
    pub extensions: BTreeMap<String, Value>,
}

#[derive(Default, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Registry {
    pub projects: Vec<Project>,
    #[serde(flatten)]
    pub extensions: BTreeMap<String, Value>,
}

impl Engine {
    pub(crate) fn lock(&self) -> Result<File> {
        guard(&self.data)?;
        fs::create_dir_all(&self.data)?;
        let path = self.data.join(".lock");
        guard(&path)?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        let start = Instant::now();
        let mut delay = Duration::from_millis(10);
        loop {
            match lock.try_lock() {
                Ok(()) => return Ok(lock),
                Err(std::fs::TryLockError::WouldBlock) => {
                    let left = Duration::from_millis(300).saturating_sub(start.elapsed());
                    if left.is_zero() {
                        return Err(Code::ErrConflict.into());
                    }
                    std::thread::sleep(delay.min(left));
                    delay = (delay * 2).min(Duration::from_millis(50));
                }
                Err(std::fs::TryLockError::Error(e)) => return Err(e.into()),
            }
        }
    }

    pub fn config(&self) -> Result<Config> {
        let c: Config = load(&self.data.join("config.json"))?;
        for source in &c.sources {
            source.validate()?;
        }
        Ok(c)
    }

    pub fn projects(&self) -> Result<Registry> {
        load(&self.data.join("projects.json"))
    }

    pub fn update_config(&self, change: impl FnOnce(&mut Config) -> Result<()>) -> Result<()> {
        let _lock = self.lock()?;
        let mut config = self.config()?;
        change(&mut config)?;
        self.save_config(&config)
    }

    pub(crate) fn save_config(&self, c: &Config) -> Result<()> {
        for source in &c.sources {
            source.validate()?;
        }
        save(&self.data.join("config.json"), c)
    }
    pub(crate) fn save_registry(&self, r: &Registry) -> Result<()> {
        save(&self.data.join("projects.json"), r)
    }
}

pub(crate) fn hash(data: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(data))
}

pub(crate) fn canonical(p: &Path) -> Result<PathBuf> {
    let path = fs::canonicalize(p)?;
    #[cfg(windows)]
    if let Some(raw) = path.to_str().and_then(|v| v.strip_prefix(r"\\?\")) {
        return Ok(match raw.strip_prefix(r"UNC\") {
            Some(s) => PathBuf::from(format!(r"\\{s}")),
            None => PathBuf::from(raw),
        });
    }
    Ok(path)
}

pub(crate) fn path_id(path: &Path) -> Result<String> {
    let path = canonical(path)?;
    let text = path.to_str().ok_or(Code::ErrUnsafePath)?;
    #[cfg(windows)]
    let text = text.replace('\\', "/").to_lowercase();
    Ok(hash(text))
}

pub(crate) fn name(value: &str) -> Result<()> {
    let stem = value
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if value.is_empty()
        || value.len() > 80
        || value.starts_with(['.', '-'])
        || value.ends_with('.')
        || !value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
        || matches!(stem.as_str(), "con" | "prn" | "aux" | "nul")
        || matches!(
            stem.as_bytes(),
            [b'c', b'o', b'm', b'1'..=b'9'] | [b'l', b'p', b't', b'1'..=b'9']
        )
    {
        return Err(Code::ErrUnsafePath.into());
    }
    Ok(())
}

pub(crate) fn is_link(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        meta.is_symlink()
    }
}

pub(crate) fn present(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

/// Reject aliases, including dangling links and Windows junctions.
pub(crate) fn guard(path: &Path) -> Result<()> {
    if !path.is_absolute() || path.components().any(|c| c == Component::ParentDir) {
        return Err(Code::ErrUnsafePath.into());
    }
    #[cfg(windows)]
    for part in path.components() {
        if let Component::Normal(s) = part {
            let text = s.to_string_lossy();
            if text.contains(':') || text.ends_with([' ', '.']) {
                return Err(Code::ErrUnsafePath.into());
            }
        }
    }
    // Check from the root so a linked parent is reported before looking below it.
    for p in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        match fs::symlink_metadata(p) {
            Ok(m) if is_link(&m) => {
                let reason = if m.is_symlink() {
                    "SYMLINK"
                } else {
                    "REPARSE_POINT"
                };
                return Err(Code::ErrUnsafePath.with(serde_json::json!({
                    "path": p.to_string_lossy(), "reason": reason
                })));
            }
            Ok(_) => (),
            Err(e) if e.kind() == ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

pub(crate) fn under(base: &Path, child: &str) -> Result<PathBuf> {
    let rel = Path::new(child);
    if child.is_empty()
        || child.contains(['\\', ':', '\0', '\n', '\r', '`'])
        || rel.components().any(|c| {
            !matches!(c, Component::Normal(_)) || c.as_os_str().eq_ignore_ascii_case(".git")
        })
    {
        return Err(Code::ErrUnsafePath.into());
    }
    let p = base.join(rel);
    guard(&p)?;
    Ok(p)
}

pub(crate) fn load<T: DeserializeOwned + Default>(path: &Path) -> Result<T> {
    guard(path)?;
    match fs::read(path) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(e.into()),
    }
}

pub(crate) fn save(path: &Path, value: &impl Serialize) -> Result<()> {
    atomic(path, &serde_json::to_vec_pretty(value)?, true)
}

pub(crate) fn atomic(path: &Path, bytes: &[u8], replace: bool) -> Result<()> {
    guard(path)?;
    let parent = path.parent().ok_or(Code::ErrUnsafePath)?;
    fs::create_dir_all(parent)?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    if replace {
        // The destination may have changed while the temporary file was flushed.
        guard(path)?;
        match fs::symlink_metadata(path) {
            Ok(m) if is_link(&m) => return Err(Code::ErrUnsafePath.into()),
            Ok(m) => tmp.as_file().set_permissions(m.permissions())?,
            Err(e) if e.kind() == ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
        tmp.persist(path).map_err(|e| e.error)?;
    } else {
        tmp.persist_noclobber(path).map_err(|e| {
            if e.error.kind() == ErrorKind::AlreadyExists {
                crate::Error::from(Code::ErrConflict)
            } else {
                e.error.into()
            }
        })?;
    }
    Ok(())
}

/// Optimistic preconditions also protect edits made by programs outside the lock.
pub(crate) struct Change {
    pub path: PathBuf,
    pub before: Option<Vec<u8>>,
    pub after: Option<Vec<u8>>,
}

impl Change {
    fn apply(&self, reverse: bool) -> Result<()> {
        let (expected, next) = if reverse {
            (&self.after, &self.before)
        } else {
            (&self.before, &self.after)
        };
        guard(&self.path)?;
        let now = if present(&self.path)? {
            Some(fs::read(&self.path)?)
        } else {
            None
        };
        if &now != expected {
            return Err(Code::ErrDriftConflict.with(serde_json::json!({
                "item": self.path.file_name().and_then(|s| s.to_str())
            })));
        }
        match next {
            Some(bytes) => atomic(&self.path, bytes, expected.is_some()),
            None if now.is_some() => Ok(fs::remove_file(&self.path)?),
            None => Ok(()),
        }
    }
}

pub(crate) fn transaction(changes: &[Change], commit: impl FnOnce() -> Result<()>) -> Result<()> {
    let mut applied = 0;
    let result = changes
        .iter()
        .try_for_each(|change| {
            change.apply(false)?;
            applied += 1;
            Ok(())
        })
        .and_then(|()| commit());
    if result.is_err() {
        for item in changes[..applied].iter().rev() {
            // A concurrent edit can block one undo. Keep restoring independent
            // paths and preserve the original operation's error and parameters.
            let _ = item.apply(true);
        }
    }
    result
}
