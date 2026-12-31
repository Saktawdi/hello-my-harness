use crate::{
    Code, Engine, Result,
    registry::{atomic, guard, hash, is_link, name, present},
    source::SKILLS,
};
use chrono::Utc;
use data_encoding::BASE64;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Component, Path, PathBuf},
};
use url::Url;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Host {
    pub rule: PathBuf,
    pub skills: PathBuf,
    #[serde(default)]
    pub mcp: Option<PathBuf>,
}

impl Host {
    fn file(&self, item: &str) -> Result<PathBuf> {
        match item {
            "rule" => Ok(self.rule.clone()),
            "mcp" => self.mcp.clone().ok_or(Code::ErrHostUnknown.into()),
            _ if SKILLS.contains(&item) => Ok(self.skills.join(item)),
            _ => Err(Code::ErrUnsafePath.into()),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
enum Snapshot {
    Missing,
    Link {
        target: PathBuf,
        directory: bool,
    },
    #[cfg(windows)]
    Junction {
        target: PathBuf,
    },
    File {
        data: String,
        mode: u32,
    },
    Directory(BTreeMap<String, Snapshot>),
}

impl Snapshot {
    fn file(bytes: impl AsRef<[u8]>) -> Self {
        Self::File {
            data: BASE64.encode(bytes.as_ref()),
            mode: 0o600,
        }
    }
    fn digest(&self) -> Result<String> {
        Ok(hash(serde_json::to_vec(self)?))
    }
    fn read(path: &Path, _directory_hint: bool) -> Result<Self> {
        guard(path.parent().ok_or(Code::ErrUnsafePath)?)?;
        if !present(path)? {
            return Ok(Self::Missing);
        }
        let meta = fs::symlink_metadata(path)?;
        // Some Rust versions also report junctions as symlinks. Inspect the
        // mount-point tag first, without following even a dangling target.
        #[cfg(windows)]
        if is_link(&meta)
            && let Ok(target) = junction::get_target(path)
        {
            if !target.is_absolute() {
                return Err(Code::ErrUnsafePath.into());
            }
            return Ok(Self::Junction { target });
        }
        if meta.is_symlink() {
            #[cfg(windows)]
            let directory = {
                use std::os::windows::fs::FileTypeExt;
                meta.file_type().is_symlink_dir()
            };
            #[cfg(not(windows))]
            let directory = fs::metadata(path).map_or(_directory_hint, |m| m.is_dir());
            return Ok(Self::Link {
                target: fs::read_link(path)?,
                directory,
            });
        }
        if is_link(&meta) {
            return Err(Code::ErrUnsafePath.into());
        }
        if meta.is_file() {
            #[cfg(unix)]
            let mode = {
                use std::os::unix::fs::PermissionsExt;
                meta.permissions().mode() & 0o777
            };
            #[cfg(not(unix))]
            let mode = 0o600;
            return Ok(Self::File {
                data: BASE64.encode(&fs::read(path)?),
                mode,
            });
        }
        if !meta.is_dir() {
            return Err(Code::ErrUnsafePath.into());
        }
        let mut items = BTreeMap::new();
        for child in fs::read_dir(path)? {
            let child = child?;
            let key = child
                .file_name()
                .into_string()
                .map_err(|_| Code::ErrUnsafePath)?;
            items.insert(key, Self::read(&child.path(), false)?);
        }
        Ok(Self::Directory(items))
    }

    fn write(&self, path: &Path) -> Result<()> {
        match self {
            Self::Missing => (),
            #[cfg(windows)]
            Self::Junction { target } => {
                if !target.is_absolute() {
                    return Err(Code::ErrUnsafePath.into());
                }
                junction::create(target, path)?;
            }
            Self::File { data, mode: _mode } => {
                atomic(
                    path,
                    &BASE64
                        .decode(data.as_bytes())
                        .map_err(|_| Code::ErrConfig)?,
                    false,
                )?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    fs::set_permissions(path, fs::Permissions::from_mode(*_mode & 0o777))?;
                }
            }
            Self::Directory(items) => {
                fs::create_dir(path)?;
                for (file, snapshot) in items {
                    if !matches!(
                        Path::new(file).components().collect::<Vec<_>>().as_slice(),
                        [Component::Normal(_)]
                    ) || file.contains(['/', '\\', ':'])
                    {
                        return Err(Code::ErrUnsafePath.into());
                    }
                    snapshot.write(&path.join(file))?;
                }
            }
            Self::Link {
                target,
                directory: _directory,
            } => {
                #[cfg(windows)]
                {
                    use std::os::windows::fs::{symlink_dir, symlink_file};
                    if *_directory {
                        symlink_dir(target, path)
                    } else {
                        symlink_file(target, path)
                    }
                    .map_err(symlink_error)?;
                }
                #[cfg(unix)]
                std::os::unix::fs::symlink(target, path)?;
            }
        }
        Ok(())
    }
}

#[cfg(windows)]
fn symlink_error(e: std::io::Error) -> crate::Error {
    const ERROR_PRIVILEGE_NOT_HELD: i32 = 1314;
    if e.raw_os_error() == Some(ERROR_PRIVILEGE_NOT_HELD)
        || e.kind() == std::io::ErrorKind::PermissionDenied
    {
        Code::ErrManualRequired.with(json!({"reason":"SYMLINK_PRIVILEGE","hint":"--copy-global"}))
    } else {
        e.into()
    }
}

#[derive(Serialize, Deserialize)]
struct Saved {
    item: String,
    previous: Snapshot,
    installed: String,
    #[serde(default)]
    created_parents: usize,
}
struct Update {
    item: String,
    old: Snapshot,
    new: Snapshot,
}

#[derive(PartialEq, Eq)]
enum ProjectionMode {
    Status,
    Preview,
    Apply,
}

fn claude_frontmatter(body: &str) -> String {
    let (rest, eol) = if let Some(rest) = body.strip_prefix("---\n") {
        (rest, "\n")
    } else if let Some(rest) = body.strip_prefix("---\r\n") {
        (rest, "\r\n")
    } else {
        return body.to_owned();
    };
    let Some(end) = rest.lines().position(|line| line == "---") else {
        return body.to_owned();
    };
    const FLAG: &str = "disable-model-invocation: true";
    if let Some(line) = rest
        .lines()
        .take(end)
        .find(|s| s.starts_with("disable-model-invocation:"))
    {
        return body.replacen(&format!("\n{line}"), &format!("\n{FLAG}"), 1);
    }
    format!("---{eol}{FLAG}{eol}{rest}")
}

fn excluded_asset(file: &str) -> bool {
    let lower = file.to_ascii_lowercase();
    lower.starts_with('.')
        || lower.contains(".bak")
        || lower.ends_with('~')
        || matches!(
            lower.as_str(),
            "node_modules"
                | "target"
                | "__pycache__"
                | "thumbs.db"
                | "uat-report"
                | "id_rsa"
                | "id_ed25519"
        )
        || [
            "secret",
            "credential",
            "password",
            "private_key",
            "private-key",
            "token",
        ]
        .iter()
        .any(|term| lower.contains(term))
        || [
            ".key", ".pem", ".pfx", ".p12", ".env", ".log", ".kdbx", ".jks", ".der",
        ]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

fn skill_assets(dir: &Path, root: bool) -> Result<BTreeMap<String, Snapshot>> {
    let mut assets = BTreeMap::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let file = entry
            .file_name()
            .into_string()
            .map_err(|_| Code::ErrUnsafePath)?;
        if (root && file == "SKILL.md") || excluded_asset(&file) {
            continue;
        }
        let path = crate::registry::under(dir, &file)?;
        let meta = fs::symlink_metadata(&path)?;
        let snapshot = if meta.is_dir() && !is_link(&meta) {
            let children = skill_assets(&path, false)?;
            if children.is_empty() {
                continue;
            }
            Snapshot::Directory(children)
        } else if meta.is_file() && !is_link(&meta) {
            let data = zeroize::Zeroizing::new(fs::read(&path)?);
            if crate::doctor::sensitive(&String::from_utf8_lossy(&data)) {
                continue;
            }
            #[cfg(unix)]
            let mode = {
                use std::os::unix::fs::PermissionsExt;
                if meta.permissions().mode() & 0o111 != 0 {
                    0o700
                } else {
                    0o600
                }
            };
            #[cfg(not(unix))]
            let mode = 0o600;
            Snapshot::File {
                data: BASE64.encode(&data),
                mode,
            }
        } else {
            return Err(Code::ErrUnsafePath.into());
        };
        assets.insert(file, snapshot);
    }
    Ok(assets)
}

fn projection(path: &Path, id: &str, item: &str, copy: bool) -> Result<Snapshot> {
    let src = if item == "rule" {
        // Serialize the same native separators that read_link returns on Windows.
        path.join("global").join("AGENTS.global.md")
    } else {
        path.join("skills").join(item)
    };
    guard(&src)?;
    if !copy && (id != "claude" || item == "rule") {
        return Ok(Snapshot::Link {
            target: src,
            directory: item != "rule",
        });
    }
    if item == "rule" {
        return Ok(Snapshot::file(fs::read(src)?));
    }
    let base = Url::from_directory_path(path)
        .map_err(|_| Code::ErrUnsafePath)?
        .to_string()
        .replace('(', "%28")
        .replace(')', "%29");
    let mut body = fs::read_to_string(src.join("SKILL.md"))?
        .replace("(../../", &format!("({base}"))
        .replace("(../", &format!("({base}skills/"));
    if id == "claude" {
        body = claude_frontmatter(&body);
    }
    let mut contents = skill_assets(&src, true)?;
    contents.insert("SKILL.md".into(), Snapshot::file(body));
    Ok(Snapshot::Directory(contents))
}

impl Engine {
    pub fn hosts(&self) -> Result<BTreeMap<String, Host>> {
        let mut hosts = BTreeMap::new();
        for (id, rule, skills, mcp) in [
            (
                "codex",
                ".codex/AGENTS.md",
                ".agents/skills",
                ".codex/config.toml",
            ),
            (
                "claude",
                ".claude/CLAUDE.md",
                ".claude/skills",
                ".claude.json",
            ),
            (
                "antigravity",
                ".gemini/GEMINI.md",
                ".gemini/config/skills",
                ".gemini/antigravity/mcp_config.json",
            ),
        ] {
            hosts.insert(
                id.to_string(),
                Host {
                    rule: self.home.join(rule),
                    skills: self.home.join(skills),
                    mcp: Some(self.home.join(mcp)),
                },
            );
        }
        for (id, mut host) in self.config()?.custom_hosts {
            name(&id)?;
            if hosts.contains_key(&id) {
                return Err(Code::ErrConflict.into());
            }
            for field in [&mut host.rule, &mut host.skills]
                .into_iter()
                .chain(host.mcp.iter_mut())
            {
                let rel = field.strip_prefix("~").unwrap_or(field);
                let path = self.home.join(rel);
                if !path.starts_with(&self.home)
                    || path.starts_with(&self.data)
                    || path == self.home
                    || path.components().any(|c| {
                        c == Component::ParentDir || c.as_os_str().eq_ignore_ascii_case(".git")
                    })
                {
                    return Err(Code::ErrUnsafePath.into());
                }
                *field = path;
            }
            if host.rule.starts_with(&host.skills)
                || host.skills.starts_with(&host.rule)
                || host.mcp.as_ref().is_some_and(|mcp| {
                    mcp.starts_with(&host.rule)
                        || host.rule.starts_with(mcp)
                        || host.skills.starts_with(mcp)
                        || mcp.starts_with(&host.skills)
                })
            {
                return Err(Code::ErrUnsafePath.into());
            }
            hosts.insert(id, host);
        }
        Ok(hosts)
    }

    pub(crate) fn linked_to(&self, src: &Path) -> Result<bool> {
        for h in self.hosts()?.values() {
            for item in std::iter::once("rule").chain(SKILLS) {
                if fs::read_link(h.file(item)?).is_ok_and(|p| p.starts_with(src)) {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    fn get_host(&self, id: &str) -> Result<Host> {
        self.hosts()?.remove(id).ok_or(Code::ErrHostUnknown.into())
    }

    fn install(
        &self,
        id: &str,
        host: &Host,
        updates: &[Update],
        backup: bool,
    ) -> Result<Option<String>> {
        if updates.is_empty() {
            return Ok(None);
        }
        let mut staged = Vec::new();
        let mut created = Vec::new();
        for u in updates {
            let path = host.file(&u.item)?;
            let parent = path.parent().ok_or(Code::ErrUnsafePath)?;
            guard(parent)?;
            let mut missing = 0;
            if backup {
                for dir in parent.ancestors() {
                    if dir == self.home || present(dir)? {
                        break;
                    }
                    missing += 1;
                }
            }
            created.push(missing);
            fs::create_dir_all(parent)?;
            let stage = tempfile::tempdir_in(parent)?;
            u.new.write(&stage.path().join("new"))?;
            staged.push((path, stage));
        }
        let mut saved = None;
        if backup {
            let mut snapshots = Vec::new();
            for (u, created_parents) in updates.iter().zip(created) {
                snapshots.push(Saved {
                    item: u.item.clone(),
                    previous: u.old.clone(),
                    installed: u.new.digest()?,
                    created_parents,
                });
            }
            let stamp = Utc::now().format("%Y%m%d-%H%M%S-%3f").to_string();
            let bytes = serde_json::to_vec(&snapshots)?;
            for seq in 0..1000 {
                let file = format!("{stamp}-{seq:03}.bak");
                let dest = self.data.join("backups").join(id).join(&file);
                match atomic(&dest, &bytes, false) {
                    Ok(()) => {
                        saved = Some(file);
                        break;
                    }
                    Err(e) if e.code == Code::ErrConflict => continue,
                    Err(e) => return Err(e),
                }
            }
            if saved.is_none() {
                return Err(Code::ErrConflict.into());
            }
        }
        let mut count = 0;
        let result = staged
            .iter()
            .zip(updates)
            .try_for_each(|((path, stage), u)| -> Result<()> {
                if Snapshot::read(path, SKILLS.contains(&u.item.as_str()))? != u.old {
                    return Err(Code::ErrConflict.into());
                }
                if u.old != Snapshot::Missing {
                    fs::rename(path, stage.path().join("old"))?;
                }
                count += 1;
                if u.new != Snapshot::Missing {
                    fs::rename(stage.path().join("new"), path)?;
                }
                Ok(())
            });
        if let Err(err) = result {
            for (path, stage) in staged[..count].iter().rev() {
                if present(path)? {
                    fs::rename(path, stage.path().join("failed"))?;
                }
                if present(&stage.path().join("old"))? {
                    fs::rename(stage.path().join("old"), path)?;
                }
            }
            return Err(err);
        }
        Ok(saved)
    }

    fn project_host(
        &self,
        id: &str,
        copy: bool,
        replace: bool,
        mode: ProjectionMode,
    ) -> Result<Value> {
        let apply = mode == ProjectionMode::Apply;
        let _lock = apply.then(|| self.lock()).transpose()?;
        let host = self.get_host(id)?;
        let source = self.config()?.source(None)?.root(self)?;
        let mut updates = Vec::new();
        let mut conflicts = Vec::new();
        let mut status = BTreeMap::new();
        let mut plan = Vec::new();
        for item in std::iter::once("rule").chain(SKILLS) {
            let dest = host.file(item)?;
            if dest.starts_with(&source) || source.starts_with(&dest) {
                return Err(Code::ErrUnsafePath.into());
            }
            if item == "rule" {
                guard(dest.parent().ok_or(Code::ErrUnsafePath)?)?;
                if fs::symlink_metadata(&dest).is_ok_and(|m| m.is_dir() && !is_link(&m)) {
                    // A directory in the rule slot cannot be taken over even with --replace-global.
                    if mode == ProjectionMode::Preview {
                        plan.push(json!({"item":item,"action":"conflict"}));
                        continue;
                    }
                    return Err(Code::ErrConflict.with(json!({"items":[item]})));
                }
            }
            let old = Snapshot::read(&dest, item != "rule")?;
            let new = projection(&source, id, item, copy)?;
            let (state, action) = if old == new {
                ("CURRENT", "keep")
            } else if old == Snapshot::Missing {
                ("MISSING", "create")
            } else {
                conflicts.push(item);
                (
                    "CONFLICT",
                    if replace {
                        "backup_and_replace"
                    } else {
                        "conflict"
                    },
                )
            };
            if mode == ProjectionMode::Preview {
                plan.push(json!({"item":item,"action":action}));
            } else {
                status.insert(item, state);
            }
            if apply && old != new {
                updates.push(Update {
                    item: item.into(),
                    old,
                    new,
                });
            }
        }
        if mode == ProjectionMode::Preview {
            let blocked = plan.iter().any(|entry| entry["action"] == "conflict");
            return Ok(json!({"host":id,"dry_run":true,"plan":plan,"blocked":blocked}));
        }
        if apply && !conflicts.is_empty() && !replace {
            return Err(Code::ErrConflict.with(json!({"items":conflicts})));
        }
        let backup = if apply {
            self.install(id, &host, &updates, true)?
        } else {
            self.backup_files(id)?.into_iter().next()
        };
        if apply {
            for u in &updates {
                status.insert(&u.item, "INSTALLED");
            }
        }
        Ok(json!({"host":id,"items":status,"backup":backup}))
    }

    pub fn global_sync(&self, id: &str, copy: bool, replace: bool) -> Result<Value> {
        self.project_host(id, copy, replace, ProjectionMode::Apply)
    }
    pub fn global_status(&self, id: &str, copy: bool) -> Result<Value> {
        self.project_host(id, copy, false, ProjectionMode::Status)
    }
    /// Preview all items, including conflicts that would stop the whole batch.
    pub fn global_sync_dry_run(&self, id: &str, copy: bool, replace: bool) -> Result<Value> {
        self.project_host(id, copy, replace, ProjectionMode::Preview)
    }

    /// Newest first. Only basenames are exposed, never backup contents.
    pub fn global_backups(&self, id: &str) -> Result<Vec<String>> {
        self.get_host(id)?;
        self.backup_files(id)
    }

    fn backup_files(&self, id: &str) -> Result<Vec<String>> {
        let dir = self.data.join("backups").join(id);
        guard(&dir)?;
        let mut files = Vec::new();
        if present(&dir)? {
            for item in fs::read_dir(dir)? {
                let item = item?;
                let Ok(file) = item.file_name().into_string() else {
                    continue;
                };
                if file.ends_with(".bak") && name(&file).is_ok() {
                    let meta = fs::symlink_metadata(item.path())?;
                    if meta.is_file() && !is_link(&meta) && meta.len() > 0 {
                        // Earlier releases used local time. A new UTC filename
                        // may sort before yesterday's latest local snapshot.
                        files.push((meta.modified()?, file));
                    }
                }
            }
        }
        files.sort_unstable_by(|a, b| b.cmp(a));
        Ok(files.into_iter().map(|(_, file)| file).collect())
    }

    pub fn global_rollback(&self, id: &str, file: Option<&str>) -> Result<Value> {
        let _lock = self.lock()?;
        let host = self.get_host(id)?;
        let dir = self.data.join("backups").join(id);
        guard(&dir)?;
        if !dir.is_dir() {
            return Err(Code::ErrBackupMissing.into());
        }
        let file = match file {
            Some(value) => {
                name(value)?;
                value.to_owned()
            }
            None => self
                .backup_files(id)?
                .into_iter()
                .next()
                .ok_or(Code::ErrBackupMissing)?,
        };
        let path = dir.join(&file);
        guard(&path)?;
        let records: Vec<Saved> = serde_json::from_slice(&fs::read(path)?)?;
        let mut updates = Vec::new();
        let mut cleanup = Vec::new();
        for r in records {
            let dest = host.file(&r.item)?;
            let old = Snapshot::read(&dest, SKILLS.contains(&r.item.as_str()))?;
            if old == r.previous {
                continue;
            }
            if old.digest()? != r.installed {
                return Err(Code::ErrDriftConflict.with(json!({"item":r.item})));
            }
            for dir in dest.ancestors().skip(1).take(r.created_parents) {
                if !dir.starts_with(&self.home) || dir == self.home {
                    return Err(Code::ErrUnsafePath.into());
                }
                guard(dir)?;
                cleanup.push(dir.to_owned());
            }
            updates.push(Update {
                item: r.item,
                old,
                new: r.previous,
            });
        }
        self.install(id, &host, &updates, false)?;
        cleanup.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
        for dir in cleanup {
            // Never remove pre-existing directories or new user content.
            match fs::remove_dir(dir) {
                Err(e)
                    if !matches!(
                        e.kind(),
                        std::io::ErrorKind::NotFound | std::io::ErrorKind::DirectoryNotEmpty
                    ) =>
                {
                    return Err(e.into());
                }
                _ => (),
            }
        }
        Ok(json!({"host":id,"restored":updates.len(),"backup":file}))
    }

    pub fn write_mcp(&self, id: &str, contents: &str, replace: bool) -> Result<Option<String>> {
        let _lock = self.lock()?;
        let host = self.get_host(id)?;
        let path = host.file("mcp")?;
        guard(&path)?;
        if present(&path)? && !path.is_file() {
            return Err(Code::ErrConflict.into());
        }
        crate::doctor::validate_mcp(&path, contents)?;
        let old = Snapshot::read(&path, false)?;
        let new = Snapshot::file(contents);
        if old == new {
            return Ok(None);
        }
        let existed = old != Snapshot::Missing;
        if existed && !replace {
            return Err(Code::ErrConflict.into());
        }
        self.install(
            id,
            &host,
            &[Update {
                item: "mcp".into(),
                old,
                new,
            }],
            existed,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::claude_frontmatter;

    #[cfg(windows)]
    #[test]
    fn missing_symlink_privilege_suggests_copy_mode() {
        let error = super::symlink_error(std::io::Error::from_raw_os_error(1314));
        assert_eq!(error.code, crate::Code::ErrManualRequired);
        assert_eq!(error.params["reason"], "SYMLINK_PRIVILEGE");
        assert_eq!(error.params["hint"], "--copy-global");
        assert_eq!(
            super::symlink_error(std::io::Error::from_raw_os_error(2)).code,
            crate::Code::ErrIo
        );
    }

    #[test]
    fn frontmatter_preserves_crlf_and_is_idempotent() {
        for eol in ["\r\n", "\n"] {
            let source = format!("---{eol}name: example{eol}---{eol}body");
            let projected = claude_frontmatter(&source);
            assert_eq!(
                projected,
                format!(
                    "---{eol}disable-model-invocation: true{eol}name: example{eol}---{eol}body"
                )
            );
            assert_eq!(claude_frontmatter(&projected), projected);
            assert_eq!(
                claude_frontmatter(&projected.replace(": true", ": false")),
                projected
            );
        }
    }

    #[test]
    fn body_dividers_and_unclosed_frontmatter_are_untouched() {
        for source in ["body\n---\nmore\n---\n", "---\r\nunclosed", "plain"] {
            assert_eq!(claude_frontmatter(source), source);
        }
    }
}
