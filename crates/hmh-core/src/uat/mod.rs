mod cdp;
mod vault;
use crate::{
    Code, Engine, Result,
    registry::{atomic, canonical, guard, hash, load, path_id, present, save, under},
    source::git,
};
pub use cdp::{Destination, Injection};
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

const CMD: &str = "@echo off\r\ncd /d \"%~dp0..\" || exit /b 1\r\n\"%USERPROFILE%\\.hello-my-harness\\bin\\hmh.exe\" uat edit --cwd \"%CD%\"\r\n";
const SH: &str = "#!/bin/sh\ncd -P -- \"$(dirname -- \"$0\")/..\" || exit 1\nexec \"$HOME/.hello-my-harness/bin/hmh\" uat edit --cwd \"$PWD\"\n";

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

#[derive(Serialize, Deserialize, Clone)]
pub struct Request {
    pub desc: String,
    #[serde(rename = "type")]
    pub kind: Kind,
}

#[derive(Serialize)]
pub struct Status {
    pub key: String,
    pub desc: String,
    pub status: Readiness,
}
#[derive(Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Readiness {
    Missing,
    Ready,
    Corrupt,
}

type Schema = BTreeMap<String, Request>;

fn readiness(fields: Schema, vault: &Vault) -> Vec<Status> {
    fields
        .into_iter()
        .map(|(key, req)| {
            let status = match vault.record(&key) {
                Err(_) => Readiness::Missing,
                Ok(record) if record.kind == req.kind && vault.open(&key).is_ok() => {
                    Readiness::Ready
                }
                Ok(_) => Readiness::Corrupt,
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

fn location(cwd: &Path) -> Result<(PathBuf, Option<PathBuf>)> {
    let cwd = canonical(cwd)?;
    match git::text(&cwd, &["rev-parse", "--show-toplevel"]) {
        Ok(top) => {
            let root = canonical(Path::new(&top))?;
            let common = git::text(&root, &["rev-parse", "--git-common-dir"])?;
            if common.is_empty() {
                return Err(Code::ErrNotRepository.into());
            }
            let dir = root.join(common);
            Ok((root, Some(dir)))
        }
        Err(e) if e.params["exit"] == 128 && cwd.is_dir() => {
            // Broken, bare and inaccessible repositories must not bypass Git checks.
            for dir in cwd.ancestors() {
                if present(&dir.join(".git"))?
                    || (present(&dir.join("HEAD"))? && present(&dir.join("objects"))?)
                {
                    return Err(Code::ErrNotRepository.into());
                }
            }
            Ok((cwd, None))
        }
        Err(e) => Err(e),
    }
}

pub fn repo_id(cwd: &Path) -> Result<String> {
    let (root, common) = location(cwd)?;
    path_id(common.as_deref().unwrap_or(&root))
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
fn check_key(key: &str) -> Result<()> {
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
fn validate_request(key: &str, r: &Request) -> Result<()> {
    check_key(key)?;
    if r.desc.trim().is_empty()
        || r.desc.len() > 256
        || r.desc.chars().any(char::is_control)
        || crate::doctor::sensitive(&r.desc)
        || crate::doctor::sensitive(key)
    {
        return Err(Code::ErrSecretInput.into());
    }
    Ok(())
}

impl Repo {
    fn schema_path(&self) -> PathBuf {
        self.report.join("uat-secrets.schema.json")
    }
    fn schema(&self) -> Result<Schema> {
        let fields: Schema = load(&self.schema_path())?;
        for (key, field) in &fields {
            validate_request(key, field)?;
        }
        Ok(fields)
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
        if common.is_some() {
            if git::tracked(&root, "uat-report")? {
                return Err(Code::ErrUatTracked.into());
            }
            if !git::ignored(&root, "uat-report/")? {
                return Err(Code::ErrUatNotGitignored.into());
            }
        }
        let report = under(&root, "uat-report")?;
        for dir in ["active", "archive"] {
            let p = under(&report, dir)?;
            if p.exists() && !p.is_dir() {
                return Err(Code::ErrUnsafePath.into());
            }
        }
        let id = path_id(common.as_deref().unwrap_or(&root))?;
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
                return Err(Code::ErrActiveJourney.into());
            }
            // Never strand evidence by opening a second concurrent journey.
            if active.is_dir() {
                for entry in fs::read_dir(&active)? {
                    if entry?.file_name() != s {
                        return Err(Code::ErrActiveJourney.into());
                    }
                }
            }
        }
        let files = [("uat-vault.sh", SH), ("uat-vault.cmd", CMD)];
        for (file, body) in files {
            let path = under(&repo.report, file)?;
            if present(&path)? && (!path.is_file() || fs::read(&path)? != body.as_bytes()) {
                return Err(Code::ErrConflict.into());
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

    pub fn uat_request(&self, cwd: &Path, key: &str, request: Request) -> Result<()> {
        validate_request(key, &request)?;
        let repo = self.uat_repo(cwd)?;
        let _lock = self.lock()?;
        let mut fields = repo.schema()?;
        if fields.get(key).is_some_and(|old| old.kind != request.kind) {
            return Err(Code::ErrConflict.into());
        }
        fields.insert(key.into(), request);
        save(&repo.schema_path(), &fields)
    }

    pub fn uat_status(&self, cwd: &Path) -> Result<Vec<Status>> {
        let repo = self.uat_repo(cwd)?;
        let fields = repo.schema()?;
        let vault = Vault::load(&repo, false)?;
        Ok(readiness(fields, &vault))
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
        let mut schema = repo.schema()?;
        let request = field
            .or_else(|| schema.get(key).cloned())
            .ok_or(Code::ErrArguments)?;
        validate_request(key, &request)?;
        if request.desc.contains(value.as_str()) || key.contains(value.as_str()) {
            return Err(Code::ErrSecretInput.into());
        }
        if request.kind == Kind::Totp {
            vault::totp(value.as_bytes(), 0)?;
        }
        let origin = origin.map(cdp::origin).transpose()?;
        let mut vault = Vault::load(&repo, true)?;
        vault.store(key, request.kind, origin, value.as_bytes())?;
        drop(value);
        schema.insert(key.into(), request);
        save(&repo.schema_path(), &schema)
    }

    pub fn uat_redact(&self, cwd: &Path, file: &Path) -> Result<Value> {
        let repo = self.uat_repo(cwd)?;
        let _lock = self.lock()?;
        let path = canonical(cwd)?.join(file);
        guard(&path)?;
        if !path.starts_with(repo.report.join("active")) || !path.is_file() {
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
        let names = fs::read_dir(active)?
            .map(|e| e.map(|v| v.file_name()))
            .collect::<std::io::Result<Vec<_>>>()?;
        if names.len() != 1 {
            return Err(Code::ErrActiveJourney.into());
        }
        let slug = names[0].to_str().ok_or(Code::ErrUnsafePath)?;
        if journey.is_some_and(|j| j != slug) {
            return Err(Code::ErrActiveJourney.into());
        }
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
        fs::rename(src, dest)?;
        Ok(json!({"archive":format!("uat-report/{relative}")}))
    }
}
