pub(crate) mod git;
mod https;

use crate::{
    Code, Engine, Result,
    registry::{Config, canonical, guard, hash, name, present, under},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
};
use url::Url;
use zeroize::Zeroizing;

pub const SKILLS: [&str; 6] = [
    "tailor",
    "arch-design",
    "arch-audit",
    "browser-uat",
    "release-version",
    "compound-and-prune",
];

#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Local,
    Git,
}
#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Visibility {
    Public,
    Private,
}
#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Auth {
    None,
    Ssh,
    Pat,
    Git,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    pub id: String,
    pub url: String,
    #[serde(rename = "type")]
    pub kind: Kind,
    pub visibility: Visibility,
    pub auth_mode: Auth,
    pub ref_pin: Option<String>,
    #[serde(default)]
    pub writable: bool,
}

impl Config {
    pub fn source(&self, id: Option<&str>) -> Result<&Source> {
        let id = id
            .or(self.active_source.as_deref())
            .ok_or(Code::ErrSourceMissing)?;
        self.sources
            .iter()
            .find(|s| s.id == id)
            .ok_or(Code::ErrSourceMissing.into())
    }
}

impl Source {
    pub fn new(
        id: String,
        url: String,
        auth: Option<Auth>,
        ref_pin: Option<String>,
    ) -> Result<Self> {
        let ssh = url.starts_with("git@") || url.starts_with("ssh://");
        let local = !ssh && !url.contains("://");
        let auth_mode = auth.unwrap_or(if ssh { Auth::Ssh } else { Auth::None });
        let source = Self {
            id,
            kind: if local { Kind::Local } else { Kind::Git },
            url: if local {
                canonical(Path::new(&url))?
                    .to_str()
                    .ok_or(Code::ErrUnsafePath)?
                    .to_owned()
            } else {
                url
            },
            auth_mode,
            ref_pin,
            writable: local,
            visibility: Visibility::Private,
        };
        source.validate()?;
        Ok(source)
    }

    pub(crate) fn validate(&self) -> Result<()> {
        name(&self.id)?;
        if let Some(r) = &self.ref_pin
            && (r.is_empty()
                || r.starts_with(['-', '/'])
                || r.contains("..")
                || r.contains("//")
                || !r
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_./".contains(&c)))
        {
            return Err(Code::ErrSourceRef.into());
        }
        if self.kind == Kind::Local {
            if !Path::new(&self.url).is_absolute() || self.auth_mode != Auth::None {
                return Err(Code::ErrSourceInvalid.into());
            }
        } else {
            if self.url.contains(['\\', '?', '#'])
                || self
                    .url
                    .chars()
                    .any(|c| c.is_whitespace() || c.is_control())
            {
                return Err(Code::ErrSecretInput.into());
            }
            let ssh = self.auth_mode == Auth::Ssh;
            if self.url.starts_with("git@") && ssh {
                let (host, path) = self.url[4..]
                    .split_once(':')
                    .ok_or(Code::ErrSourceInvalid)?;
                if host.is_empty()
                    || host.starts_with('-')
                    || path.is_empty()
                    || !host
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
                    || !path
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"/._-".contains(&b))
                {
                    return Err(Code::ErrSourceInvalid.into());
                }
            } else {
                let u = Url::parse(&self.url).map_err(|_| Code::ErrSourceInvalid)?;
                if u.password().is_some() || (!ssh && !u.username().is_empty()) {
                    return Err(Code::ErrSecretInput.into());
                }
                if !u.has_host()
                    || u.path().len() < 2
                    || u.scheme() != if ssh { "ssh" } else { "https" }
                {
                    return Err(Code::ErrSourceInvalid.into());
                }
            }
        }
        Ok(())
    }

    pub fn path(&self, e: &Engine) -> Result<PathBuf> {
        self.validate()?;
        match self.kind {
            Kind::Local => canonical(Path::new(&self.url)),
            Kind::Git => under(&e.data.join("sources"), &self.id),
        }
    }

    pub fn root(&self, e: &Engine) -> Result<PathBuf> {
        let path = self.path(e)?;
        validate_tree(&path)?;
        if self.kind == Kind::Git {
            check_marker(&path, self)?;
        }
        if let (Kind::Local, Some(pin)) = (self.kind, &self.ref_pin) {
            let rev = git::text(
                &path,
                &["rev-parse", "--verify", &format!("{pin}^{{commit}}")],
            )
            .map_err(|_| Code::ErrSourceRef)?;
            if rev != git::text(&path, &["rev-parse", "HEAD"])? {
                return Err(Code::ErrSourceRef.into());
            }
        }
        Ok(path)
    }

    fn apply_visibility(&mut self, public: bool) -> Result<()> {
        if public {
            if self.auth_mode == Auth::Pat {
                return Err(Code::ErrPublicPat.into());
            }
            self.writable = false;
            self.visibility = Visibility::Public;
        } else {
            self.visibility = Visibility::Private;
            if self.auth_mode == Auth::None {
                self.auth_mode = Auth::Git;
            }
        }
        Ok(())
    }

    fn entry(&self) -> Result<keyring::Entry> {
        let scope = hash(format!("{}\n{}", self.id, self.url));
        keyring::Entry::new("hello-my-harness.source", &scope).map_err(crate::keyring_error)
    }

    fn fetch(&self, dir: &Path, pat: Option<&str>, anonymous: bool) -> Result<()> {
        if self.auth_mode == Auth::Pat && !anonymous {
            let saved;
            let secret = if let Some(p) = pat {
                p
            } else {
                saved = Zeroizing::new(self.entry()?.get_password().map_err(|e| match e {
                    keyring::Error::NoEntry => {
                        Code::ErrManualRequired.with(json!({"reason":"KEYRING_MISSING"}))
                    }
                    _ => crate::keyring_error(e),
                })?);
                &saved
            };
            https::fetch(dir, &self.url, self.ref_pin.as_deref(), secret)?;
        } else {
            git::run(dir, &["init", "-q", "--template="])?;
            let mut args = Vec::new();
            if anonymous {
                args.extend(["-c", "credential.helper=", "-c", "http.extraHeader="]);
            }
            args.extend([
                "fetch",
                "--quiet",
                "--no-tags",
                "--no-recurse-submodules",
                "--",
                &self.url,
                self.ref_pin.as_deref().unwrap_or("HEAD"),
            ]);
            git::run(dir, &args)?;
            git::run(dir, &["checkout", "--quiet", "--detach", "FETCH_HEAD"])?;
        }
        validate_tree(dir)
    }
}

pub fn validate_tree(dir: &Path) -> Result<()> {
    let global = under(dir, "global/AGENTS.global.md")?;
    let skills = under(dir, "skills")?;
    if !skills.is_dir() || !global.is_file() || fs::read_to_string(global)?.trim().is_empty() {
        return Err(Code::ErrSourceInvalid.into());
    }
    for skill in SKILLS {
        let md = under(&skills, &format!("{skill}/SKILL.md"))?;
        if !md.is_file() || fs::read_to_string(&md)?.trim().is_empty() {
            return Err(Code::ErrSourceInvalid.with(json!({"skill":skill})));
        }
    }
    Ok(())
}

pub(crate) fn revision(dir: &Path) -> Result<String> {
    if dir.join(".git").exists() {
        return git::text(dir, &["rev-parse", "--verify", "HEAD"]);
    }
    let mut manifest = Vec::new();
    for rel in [
        "global/AGENTS.global.md",
        "templates/AGENTS.md",
        "templates/project.defaults",
        "templates/ARCHITECTURE.seed.md",
        "templates/CHANGELOG.seed.md",
        "templates/LESSONS.seed.md",
        "presets/openspec/config.yaml",
    ] {
        let file = under(dir, rel)?;
        if file.is_file() {
            manifest.push(hash(fs::read(file)?));
        }
    }
    for skill in SKILLS {
        for entry in ["SKILL.md", "agents/openai.yaml"] {
            let path = under(dir, &format!("skills/{skill}/{entry}"))?;
            if path.is_file() {
                manifest.push(hash(fs::read(path)?));
            }
        }
    }
    Ok(format!("local:{}", hash(manifest.join(""))))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Inspection {
    pub id: String,
    pub visibility: Visibility,
    pub commit: String,
}

impl Engine {
    /// A failed probe never replaces a working mirror.
    fn inspect_source(
        &self,
        source: &mut Source,
        pat: Option<&str>,
        install: bool,
    ) -> Result<Inspection> {
        let commit = match source.kind {
            Kind::Local => revision(&source.root(self)?)?,
            Kind::Git => {
                let dest = source.path(self)?;
                let parent = dest.parent().ok_or(Code::ErrUnsafePath)?;
                guard(parent)?;
                fs::create_dir_all(parent)?;
                let stage = tempfile::tempdir_in(parent)?;
                let path = stage.path().join("checkout");
                fs::create_dir(&path)?;
                let public = source.auth_mode != Auth::Ssh && https::anonymous(&source.url)?;
                source.apply_visibility(public)?;
                source.fetch(&path, pat, public)?;
                let rev = revision(&path)?;
                if install {
                    atomic_marker(&path, source)?;
                    if let Some(token) = pat.filter(|_| !public) {
                        source
                            .entry()?
                            .set_password(token)
                            .map_err(crate::keyring_error)?;
                    }
                    let old = stage.path().join("previous");
                    if present(&dest)? {
                        check_marker(&dest, source)?;
                        fs::rename(&dest, &old)?;
                    }
                    if let Err(e) = fs::rename(&path, &dest) {
                        if old.exists() {
                            fs::rename(&old, &dest)?;
                        }
                        return Err(e.into());
                    }
                }
                rev
            }
        };
        Ok(Inspection {
            id: source.id.clone(),
            visibility: source.visibility,
            commit,
        })
    }

    pub fn source_add(
        &self,
        mut source: Source,
        pat: Option<Zeroizing<String>>,
    ) -> Result<Inspection> {
        source.validate()?;
        if (pat.is_some() && source.auth_mode != Auth::Pat)
            || pat
                .as_ref()
                .is_some_and(|p| p.is_empty() || p.contains(['\n', '\r']))
        {
            return Err(Code::ErrSecretInput.into());
        }
        let _lock = self.lock()?;
        let mut c = self.config()?;
        if c.sources
            .iter()
            .any(|s| s.id.eq_ignore_ascii_case(&source.id))
        {
            return Err(Code::ErrConflict.into());
        }
        let result = self.inspect_source(&mut source, pat.as_ref().map(|p| p.as_str()), true)?;
        c.active_source.get_or_insert_with(|| source.id.clone());
        c.sources.push(source);
        self.save_config(&c)?;
        Ok(result)
    }

    pub fn source_test(&self, id: Option<&str>) -> Result<Inspection> {
        let mut s = self.config()?.source(id)?.clone();
        self.inspect_source(&mut s, None, false)
    }

    pub fn source_sync(&self, id: Option<&str>) -> Result<Inspection> {
        let _lock = self.lock()?;
        let mut c = self.config()?;
        let id = c.source(id)?.id.clone();
        let s = c
            .sources
            .iter_mut()
            .find(|s| s.id == id)
            .ok_or(Code::ErrSourceMissing)?;
        let result = self.inspect_source(s, None, true)?;
        self.save_config(&c)?;
        Ok(result)
    }

    pub fn source_use(&self, id: &str) -> Result<()> {
        self.update_config(|c| {
            c.source(Some(id))?.root(self)?;
            c.active_source = Some(id.into());
            Ok(())
        })
    }

    pub fn source_remove(&self, id: &str) -> Result<()> {
        let _lock = self.lock()?;
        let mut c = self.config()?;
        let source = c.source(Some(id))?.clone();
        if self.projects()?.projects.iter().any(|p| p.source_id == id) {
            return Err(Code::ErrSourceInUse.into());
        }
        if source.kind == Kind::Git {
            let dir = source.path(self)?;
            if present(&dir)? {
                check_marker(&dir, &source)?;
                if self.linked_to(&dir)? {
                    return Err(Code::ErrSourceInUse.into());
                }
                fs::remove_dir_all(dir)?;
            }
            if source.auth_mode == Auth::Pat {
                match source.entry()?.delete_credential() {
                    Ok(()) | Err(keyring::Error::NoEntry) => (),
                    Err(e) => return Err(crate::keyring_error(e)),
                }
            }
        }
        c.sources.retain(|s| s.id != id);
        if c.active_source.as_deref() == Some(id) {
            c.active_source = c.sources.first().map(|s| s.id.clone());
        }
        self.save_config(&c)
    }
}

fn atomic_marker(dir: &Path, src: &Source) -> Result<()> {
    crate::registry::atomic(
        &dir.join(".git/hmh-source"),
        hash(&src.url).as_bytes(),
        false,
    )
}
fn check_marker(dir: &Path, src: &Source) -> Result<()> {
    let p = dir.join(".git/hmh-source");
    guard(&p)?;
    if fs::read_to_string(p).ok() != Some(hash(&src.url)) {
        return Err(Code::ErrConflict.into());
    }
    Ok(())
}
