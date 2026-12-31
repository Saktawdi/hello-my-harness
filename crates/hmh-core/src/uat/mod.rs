mod authorization;
mod backup;
mod cdp;
mod vault;
use crate::{
    Code, Engine, Result,
    registry::{
        Change, atomic, canonical, guard, hash, path_id, present, save, transaction, under,
    },
    source::git,
};
pub use authorization::{Authorization, AuthorizationState};
pub use cdp::{Destination, Injection, validate_cdp_endpoint};
use chrono::Local;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};
use vault::Vault;
use zeroize::Zeroizing;

// `where hmh` also searches the current directory. Resolve the executable
// explicitly through PATH so the project cannot shadow the trusted editor.
const CMD: &str = concat!(
    "@echo off\r\nsetlocal DisableDelayedExpansion\r\n",
    "cd /d \"%~dp0..\" || exit /b 1\r\n",
    "set \"cli=\"\r\n",
    "\"%SystemRoot%\\System32\\where.exe\" hmh >nul 2>&1 && (\r\n",
    "  for %%I in (hmh.exe hmh.cmd hmh.bat) do if not defined cli set \"cli=%%~$PATH:I\"\r\n",
    ")\r\n",
    "if not defined cli set \"cli=%USERPROFILE%\\.hello-my-harness\\bin\\hmh.exe\"\r\n",
    "\"%cli%\" uat edit --cwd \"%CD%\"\r\n",
);
const SH: &str = concat!(
    "#!/bin/sh\ncd -P -- \"$(dirname -- \"$0\")/..\" || exit 1\n",
    "cli=$(command -v hmh) || cli=\"$HOME/.hello-my-harness/bin/hmh\"\n",
    "exec \"$cli\" uat edit --cwd \"$PWD\"\n",
);

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Password,
    Text,
    Token,
    Cookie,
    Totp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub desc: String,
    #[serde(rename = "type")]
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
}

/// Human-reviewed metadata changes. Credential values never leave the core.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyUpdate {
    pub kind: Option<Kind>,
    pub origin: Option<String>,
    pub clear_origin: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    pub key: String,
    pub desc: String,
    pub status: Readiness,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Readiness {
    Missing,
    Ready,
    Corrupt,
    TypeMismatch,
    OriginMismatch,
}

type Schema = BTreeMap<String, Request>;

fn readiness(fields: Schema, vault: &Vault) -> Vec<Status> {
    fields
        .into_iter()
        .map(|(key, req)| {
            let status = match vault.record(&key) {
                Err(_) => Readiness::Missing,
                Ok(_) if vault.open(&key).is_err() => Readiness::Corrupt,
                Ok(record) if record.kind != req.kind => Readiness::TypeMismatch,
                Ok(record) if req.origin.is_some() && req.origin != record.origin => {
                    Readiness::OriginMismatch
                }
                Ok(_) => Readiness::Ready,
            };
            Status {
                key,
                desc: req.desc,
                status,
            }
        })
        .collect()
}

struct Repo {
    root: PathBuf,
    report: PathBuf,
    id: String,
    vault: PathBuf,
}

fn location(cwd: &Path) -> Result<(PathBuf, PathBuf)> {
    let cwd = canonical(cwd)?;
    let top = git::text(&cwd, &["rev-parse", "--show-toplevel"]).map_err(|e| {
        if e.code == Code::ErrGit {
            Code::ErrNotRepository.into()
        } else {
            e
        }
    })?;
    let root = canonical(Path::new(&top))?;
    let common = git::text(
        &root,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )?;
    if common.is_empty() {
        return Err(Code::ErrNotRepository.into());
    }
    let common = canonical(&root.join(common))?;
    Ok((root, common))
}

/// Resolve every UAT operation to the current worktree's Git root.
pub fn repository_root(cwd: &Path) -> Result<PathBuf> {
    Ok(location(cwd)?.0)
}

/// Return only the approved scheme/host/port, without path, query or fragment.
pub fn normalize_origin(value: &str) -> Result<String> {
    cdp::origin(value)
}

pub fn repo_id(cwd: &Path) -> Result<String> {
    path_id(&location(cwd)?.1)
}

fn journey_name(s: &str) -> Result<()> {
    if s.is_empty()
        || s.len() > 80
        || s.split('-').any(|word| {
            word.is_empty()
                || !word
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
    {
        return Err(Code::ErrUnsafePath.into());
    }
    crate::registry::name(s)
}
pub fn check_key(key: &str) -> Result<()> {
    if key.is_empty()
        || key.len() > 80
        || !key
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c))
    {
        return Err(Code::ErrSecretFormat.into());
    }
    Ok(())
}

// Only recognize complete, conventional field labels here. Keep the stricter
// scanner unchanged for reports, source assets and preflight.
fn field_label(desc: &str) -> bool {
    let Some((label, purpose)) = desc.split_once([':', '=']) else {
        return false;
    };
    let label = label.trim().to_ascii_lowercase();
    let purpose = purpose.trim().to_ascii_lowercase();
    matches!(
        (label.as_str(), purpose.as_str()),
        (
            "password" | "passwd",
            "login form" | "login page" | "sign-in form" | "sign in form"
        ) | ("token", "admin" | "user" | "guest" | "login form")
    )
}

fn validate_request(key: &str, r: &Request) -> Result<()> {
    check_key(key)?;
    if r.desc.trim().is_empty()
        || r.desc.len() > 256
        || r.desc.chars().any(char::is_control)
        || (crate::doctor::sensitive(&r.desc) && !field_label(&r.desc))
        || crate::doctor::sensitive(key)
    {
        return Err(Code::ErrSecretInput.into());
    }
    if let Some(origin) = &r.origin {
        cdp::origin(origin)?;
    }
    Ok(())
}

fn value_in_metadata(key: &str, desc: &str, value: &str) -> bool {
    key == value
        || desc.trim() == value
        || desc
            .split_once([':', '='])
            .is_some_and(|(_, tail)| tail.trim() == value)
        || (value.chars().count() >= 8 && (desc.contains(value) || key.contains(value)))
}

fn active_journeys(active: &Path) -> Result<Vec<String>> {
    let mut names = Vec::new();
    if present(active)? {
        for entry in fs::read_dir(active)? {
            let entry = entry?;
            let meta = fs::symlink_metadata(entry.path())?;
            if meta.is_dir() && !crate::registry::is_link(&meta) {
                names.push(
                    entry
                        .file_name()
                        .into_string()
                        .map_err(|_| Code::ErrUnsafePath)?,
                );
            }
        }
    }
    names.sort_unstable();
    Ok(names)
}

impl Repo {
    fn schema_path(&self) -> PathBuf {
        self.report.join("uat-secrets.schema.json")
    }
    fn read_schema(&self) -> Result<(Schema, Option<Vec<u8>>)> {
        let path = self.schema_path();
        guard(&path)?;
        if !present(&path)? {
            return Ok((Schema::new(), None));
        }
        let bytes = fs::read(path)?;
        let fields: Schema = serde_json::from_slice(&bytes)?;
        for (key, field) in &fields {
            validate_request(key, field)?;
        }
        Ok((fields, Some(bytes)))
    }
    fn schema(&self) -> Result<Schema> {
        Ok(self.read_schema()?.0)
    }
    fn journey(&self, slug: &str) -> Result<PathBuf> {
        journey_name(slug)?;
        let path = under(&self.report, &format!("active/{slug}"))?;
        if !path.is_dir() {
            return Err(Code::ErrActiveJourney.into());
        }
        Ok(path)
    }
    fn scope(&self, slug: &str) -> Result<String> {
        self.journey(slug)?;
        self.scope_id(slug)
    }
    fn scope_id(&self, slug: &str) -> Result<String> {
        journey_name(slug)?;
        Ok(hash(format!("{}\n{slug}", path_id(&self.root)?)))
    }
}

pub(super) fn redact_text(
    text: &str,
    values: &[(String, Zeroizing<Vec<u8>>)],
) -> Result<Zeroizing<String>> {
    let mut output = Zeroizing::new(text.to_owned());
    for (key, value) in values {
        let value = std::str::from_utf8(value).map_err(|_| Code::ErrRedaction)?;
        if value.is_empty() {
            return Err(Code::ErrRedaction.into());
        }
        if output.contains(value) {
            output = Zeroizing::new(output.replace(value, &format!("[REDACTED:{key}]")));
        }
    }
    if values.iter().any(|(_, v)| {
        output
            .as_bytes()
            .windows(v.len())
            .any(|window| window == v.as_slice())
    }) {
        return Err(Code::ErrRedaction.into());
    }
    Ok(output)
}

fn redact_file(path: &Path, secrets: &[(String, Zeroizing<Vec<u8>>)]) -> Result<Value> {
    // Recheck after loading the vault, just before reading the report.
    guard(path)?;
    if !fs::symlink_metadata(path)?.is_file() {
        return Err(Code::ErrUnsafePath.into());
    }
    let raw = Zeroizing::new(fs::read(path)?);
    let text = std::str::from_utf8(&raw).map_err(|_| Code::ErrRedaction)?;
    let clean = redact_text(text, secrets)?;
    let changed = text != clean.as_str();
    if changed {
        // A separate finding must never leave a known credential on disk.
        atomic(path, clean.as_bytes(), true)?;
    }
    if crate::doctor::sensitive(&clean) {
        return Err(Code::ErrRedaction.into());
    }
    Ok(json!({"redacted":changed}))
}

fn review_dir(dir: &Path, secrets: &[(String, Zeroizing<Vec<u8>>)]) -> Result<()> {
    for item in fs::read_dir(dir)? {
        let item = item?;
        let path = item.path();
        guard(&path)?;
        let name = item.file_name();
        let name = name.to_str().ok_or(Code::ErrUnsafePath)?;
        if secrets
            .iter()
            .any(|(_, v)| name.as_bytes().windows(v.len()).any(|s| s == v.as_slice()))
        {
            return Err(Code::ErrRedaction.into());
        }
        if item.file_type()?.is_dir() {
            review_dir(&path, secrets)?;
        } else if item.file_type()?.is_file() {
            let data = Zeroizing::new(fs::read(&path)?);
            if secrets
                .iter()
                .any(|(_, v)| data.windows(v.len()).any(|s| s == v.as_slice()))
                || std::str::from_utf8(&data).is_ok_and(crate::doctor::sensitive)
            {
                return Err(Code::ErrRedaction.into());
            }
        } else {
            return Err(Code::ErrUnsafePath.into());
        }
    }
    Ok(())
}

impl Engine {
    fn uat_repo(&self, cwd: &Path) -> Result<Repo> {
        let (root, common) = location(cwd)?;
        if git::tracked(&root, "uat-report")? {
            return Err(Code::ErrUatTracked.into());
        }
        git::require_report_ignored(&root)?;
        let report = under(&root, "uat-report")?;
        for dir in ["active", "archive"] {
            let p = under(&report, dir)?;
            if p.exists() && !p.is_dir() {
                return Err(Code::ErrUnsafePath.into());
            }
        }
        let id = path_id(&common)?;
        let vault = self.data.join("vault").join(&id);
        guard(&vault)?;
        Ok(Repo {
            root,
            report,
            id,
            vault,
        })
    }

    pub fn uat_init(&self, cwd: &Path, journey: Option<&str>) -> Result<Value> {
        let repo = self.uat_repo(cwd)?;
        let _lock = self.lock()?;
        let active = repo.report.join("active");
        if let Some(s) = journey {
            journey_name(s)?;
            let dir = under(&active, s)?;
            if present(&dir)? && !dir.is_dir() {
                return Err(Code::ErrActiveJourney.with(json!({"item":s,"reason":"NOT_DIRECTORY"})));
            }
            // Never strand evidence by opening a second concurrent journey.
            let mut blocking = active_journeys(&active)?;
            blocking.retain(|name| name != s);
            if !blocking.is_empty() {
                return Err(Code::ErrActiveJourney.with(json!({"journeys":blocking})));
            }
        }
        let files = [("uat-vault.sh", SH), ("uat-vault.cmd", CMD)];
        for (file, body) in files {
            let path = under(&repo.report, file)?;
            if present(&path)? && (!path.is_file() || fs::read(&path)? != body.as_bytes()) {
                return Err(
                    Code::ErrConflict.with(json!({"item":file,"reason":"LAUNCHER_CHANGED"}))
                );
            }
        }
        fs::create_dir_all(&active)?;
        fs::create_dir_all(repo.report.join("archive"))?;
        if let Some(s) = journey {
            fs::create_dir_all(active.join(s))?;
        }
        for (file, body) in files {
            let path = repo.report.join(file);
            if !present(&path)? {
                atomic(&path, body.as_bytes(), false)?;
            }
            #[cfg(unix)]
            if file.ends_with(".sh") {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
            }
        }
        Ok(json!({"journey":journey,"initialized":true}))
    }

    pub fn uat_request(&self, cwd: &Path, key: &str, mut request: Request) -> Result<()> {
        validate_request(key, &request)?;
        request.origin = request.origin.as_deref().map(cdp::origin).transpose()?;
        let repo = self.uat_repo(cwd)?;
        let _lock = self.lock()?;
        let mut fields = repo.schema()?;
        fields.insert(key.into(), request);
        save(&repo.schema_path(), &fields)
    }

    pub fn uat_status(&self, cwd: &Path) -> Result<Vec<Status>> {
        let repo = self.uat_repo(cwd)?;
        let _lock = self.lock()?;
        let fields = repo.schema()?;
        let vault = Vault::load(&repo, false).map_err(|mut e| {
            let status = if e.code == Code::ErrVaultIntegrity {
                Readiness::Corrupt
            } else {
                Readiness::Missing
            };
            let keys: Vec<_> = fields
                .iter()
                .map(|(key, req)| Status {
                    key: key.clone(),
                    desc: req.desc.clone(),
                    status,
                })
                .collect();
            e.params["keys"] = json!(keys);
            e
        })?;
        Ok(readiness(fields, &vault))
    }

    /// Remove a declaration in this worktree and its shared encrypted record.
    /// Missing keys are a no-op. Internal grants are outside the key namespace.
    pub fn uat_remove(&self, cwd: &Path, key: &str) -> Result<()> {
        check_key(key)?;
        let repo = self.uat_repo(cwd)?;
        let _lock = self.lock()?;
        let (mut fields, before) = repo.read_schema()?;
        let mut changes = Vec::new();
        if fields.remove(key).is_some() {
            changes.push(Change {
                path: repo.schema_path(),
                before,
                after: Some(serde_json::to_vec_pretty(&fields)?),
            });
        }
        if let Some(change) = Vault::removal(&repo, key)? {
            changes.push(change);
        }
        transaction(&changes, || Ok(()))
    }

    pub fn uat_edit(
        &self,
        cwd: &Path,
        key: &str,
        field: Option<Request>,
        value: Zeroizing<String>,
        origin: Option<&str>,
    ) -> Result<()> {
        check_key(key)?;
        if value.is_empty() || value.len() > 65536 {
            return Err(Code::ErrSecretFormat.into());
        }
        let repo = self.uat_repo(cwd)?;
        let _lock = self.lock()?;
        let (mut schema, before) = repo.read_schema()?;
        let mut request = field
            .or_else(|| schema.get(key).cloned())
            .ok_or(Code::ErrArguments)?;
        validate_request(key, &request)?;
        if value_in_metadata(key, &request.desc, &value) {
            return Err(Code::ErrSecretInput.into());
        }
        if request.kind == Kind::Totp {
            vault::totp(value.as_bytes(), 0)?;
        }
        let mut vault = Vault::load(&repo, true)?;
        let origin = origin
            .map(cdp::origin)
            .transpose()?
            .or(request.origin.clone())
            .or_else(|| vault.record(key).ok().and_then(|r| r.origin.clone()));
        request.origin = origin.clone();
        vault.insert(key, request.kind, origin, value.as_bytes())?;
        drop(value);
        schema.insert(key.into(), request);
        transaction(
            &[
                vault.change()?,
                Change {
                    path: repo.schema_path(),
                    before,
                    after: Some(serde_json::to_vec_pretty(&schema)?),
                },
            ],
            || Ok(()),
        )
    }

    pub fn uat_key_update(&self, cwd: &Path, key: &str, change: KeyUpdate) -> Result<()> {
        check_key(key)?;
        if change.origin.is_some() && change.clear_origin
            || change.kind.is_none() && change.origin.is_none() && !change.clear_origin
        {
            return Err(Code::ErrArguments.into());
        }
        let repo = self.uat_repo(cwd)?;
        let _lock = self.lock()?;
        let mut vault = Vault::load(&repo, false)?;
        let record = vault.record(key)?;
        let kind = change.kind.unwrap_or(record.kind);
        let origin = if change.clear_origin {
            None
        } else {
            change
                .origin
                .as_deref()
                .map(cdp::origin)
                .transpose()?
                .or(record.origin.clone())
        };
        let value = vault.open(key)?;
        if kind == Kind::Totp {
            vault::totp(&value, 0)?;
        }
        vault.insert(key, kind, origin.clone(), &value)?;
        let (mut schema, before) = repo.read_schema()?;
        let request = schema.entry(key.to_owned()).or_insert_with(|| Request {
            desc: key.to_owned(),
            kind,
            origin: None,
        });
        request.kind = kind;
        request.origin = origin;
        transaction(
            &[
                vault.change()?,
                Change {
                    path: repo.schema_path(),
                    before,
                    after: Some(serde_json::to_vec_pretty(&schema)?),
                },
            ],
            || Ok(()),
        )
    }

    pub fn uat_redact(&self, cwd: &Path, file: &Path) -> Result<Value> {
        let repo = self.uat_repo(cwd)?;
        let _lock = self.lock()?;
        let path = repo.root.join(file);
        guard(&path)?;
        if !path.starts_with(repo.report.join("active"))
            || !fs::symlink_metadata(&path).is_ok_and(|m| m.is_file())
        {
            return Err(Code::ErrUnsafePath.into());
        }
        let secrets = Vault::load(&repo, false)?.secrets()?;
        redact_file(&path, &secrets)
    }

    pub fn uat_archive(&self, cwd: &Path, journey: Option<&str>, keyword: &str) -> Result<Value> {
        if keyword.is_empty()
            || keyword.chars().count() > 32
            || !keyword.chars().all(|c| c.is_alphanumeric() || c == '-')
        {
            return Err(Code::ErrUnsafePath.into());
        }
        let repo = self.uat_repo(cwd)?;
        let _lock = self.lock()?;
        let active = repo.report.join("active");
        let names = active_journeys(&active)?;
        if names.len() != 1 || journey.is_some_and(|j| j != names[0]) {
            let blocking: Vec<_> = names
                .iter()
                .filter(|s| Some(s.as_str()) != journey)
                .collect();
            return Err(Code::ErrActiveJourney.with(json!({"journeys":blocking})));
        }
        let slug = &names[0];
        let src = repo.journey(slug)?;
        let secrets = Vault::load(&repo, false)?.secrets()?;
        if secrets.iter().any(|(_, v)| {
            keyword
                .as_bytes()
                .windows(v.len())
                .any(|w| w == v.as_slice())
        }) {
            return Err(Code::ErrRedaction.into());
        }
        review_dir(&src, &secrets)?;
        let relative = format!("archive/{keyword}-{}", Local::now().format("%Y%m%d-%H%M%S"));
        let dest = under(&repo.report, &relative)?;
        if present(&dest)? {
            return Err(Code::ErrConflict.into());
        }
        let (_, changes) = authorization::revocation_changes(&repo, None, Some(slug))?;
        transaction(&changes, || Ok(fs::rename(src, dest)?))?;
        Ok(json!({"archive":format!("uat-report/{relative}")}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redaction_replaces_the_directory_entry_without_truncating_the_original() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = canonical(tmp.path()).unwrap();
        let file = dir.join("report.md");
        let original = dir.join("other.md");
        fs::write(&file, "fixture-value").unwrap();
        fs::hard_link(&file, &original).unwrap();
        let values = [("ACCOUNT".into(), Zeroizing::new(b"fixture-value".to_vec()))];
        assert_eq!(redact_file(&file, &values).unwrap()["redacted"], true);
        assert_eq!(fs::read_to_string(&file).unwrap(), "[REDACTED:ACCOUNT]");
        assert_eq!(fs::read_to_string(&original).unwrap(), "fixture-value");
        assert_eq!(redact_file(&file, &values).unwrap()["redacted"], false);
        assert_eq!(fs::read_dir(dir).unwrap().count(), 2);
    }
}
