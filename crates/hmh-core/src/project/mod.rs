mod slots;
use crate::{
    Code, Engine, Result,
    registry::{Change, canonical, guard, hash, path_id, present, transaction, under},
    source::{git, revision},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use similar::TextDiff;
pub use slots::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    #[default]
    New,
    Existing,
    LocalOnly,
    Guest,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum Stage {
    #[default]
    Prototype,
    #[serde(rename = "MVP")]
    Mvp,
    Production,
}

#[derive(Default, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Init {
    pub mode: Mode,
    pub stage: Stage,
    pub version_ssot: Option<String>,
    pub with_openspec: bool,
    pub public: bool,
    pub source: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub path: PathBuf,
    pub mode: Mode,
    pub stage: Stage,
    pub source_id: String,
    pub baseline_commit: String,
    pub slots: Slots,
    pub version_ssot: Option<String>,
    pub managed: BTreeMap<String, String>,
    #[serde(default)]
    pub exclusions: Vec<String>,
    #[serde(default)]
    pub created_dirs: Vec<String>,
    #[serde(default)]
    pub lessons_seen: BTreeSet<String>,
    #[serde(flatten)]
    pub extensions: BTreeMap<String, Value>,
}

/// Registry-only patch. Pass the last observed project in `expected` to reject stale UI edits.
/// Managed documents and exclusion rules remain governed by the existing upgrade workflow.
#[derive(Default, Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Update {
    pub stage: Option<Stage>,
    pub mode: Option<Mode>,
    pub version_ssot: Option<String>,
    pub clear_version_ssot: bool,
    pub expected: Option<Project>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Drift {
    UpToDate,
    DriftBehind,
    DriftLocal,
    DriftMissing,
    DriftConflict,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Difference {
    pub path: String,
    pub state: Drift,
    pub diff: Option<String>,
}

fn template(file: &str) -> Result<&'static str> {
    match file {
        "AGENTS.md" => Ok("templates/AGENTS.md"),
        "LESSONS.md" => Ok("templates/LESSONS.seed.md"),
        "ARCHITECTURE.md" => Ok("templates/ARCHITECTURE.seed.md"),
        "CHANGELOG.md" => Ok("templates/CHANGELOG.seed.md"),
        "openspec/config.yaml" => Ok("presets/openspec/config.yaml"),
        _ => Err(Code::ErrUnsafePath.into()),
    }
}

const DEFAULTS: &str = include_str!("../../../../templates/project.defaults");

impl Project {
    fn render(&self, file: &str, mut text: String, defaults: &str) -> Result<String> {
        if file != "AGENTS.md" {
            return Ok(text);
        }
        let field = |key: &str| {
            defaults
                .lines()
                .filter_map(|line| line.split_once('='))
                .find_map(|(k, value)| (k == key && !value.is_empty()).then_some(value))
                .ok_or(Code::ErrSourceInvalid)
        };
        let stage = match self.stage {
            Stage::Prototype => "Prototype",
            Stage::Mvp => "MVP",
            Stage::Production => "Production",
        };
        let log = field(if self.stage == Stage::Prototype {
            "LOG_PROTOTYPE"
        } else {
            "LOG_STANDARD"
        })?;
        let disabled = field("DISABLED")?;
        let ssot = field("VERSION_SSOT")?;
        // Older templates contained the default placeholder verbatim.
        if let Some(value) = &self.version_ssot {
            text = text.replace(ssot, value);
        }
        for (marker, value) in [
            ("STAGE", Some(stage)),
            ("LOGGING", Some(log)),
            ("VERSION_SSOT", self.version_ssot.as_deref().or(Some(ssot))),
            ("SPEC", self.slots.spec.as_deref()),
            ("ARCH", self.slots.architecture.as_deref()),
            ("LESSONS", self.slots.lessons.as_deref()),
            ("CHANGELOG", self.slots.changelog.as_deref()),
        ] {
            text = text.replace(&format!("{{{{{marker}}}}}"), value.unwrap_or(disabled));
        }
        Ok(text)
    }
    fn desired(&self, src: &Path, file: &str) -> Result<String> {
        let seed = under(src, template(file)?)?;
        if !seed.is_file() {
            return Err(Code::ErrSourceInvalid.into());
        }
        let defaults = under(src, "templates/project.defaults")?;
        let content = if file == "AGENTS.md" && present(&defaults)? {
            Some(fs::read_to_string(defaults)?)
        } else {
            None
        };
        self.render(
            file,
            fs::read_to_string(seed)?,
            content.as_deref().unwrap_or(DEFAULTS),
        )
    }
    fn block(&self) -> Result<String> {
        let id = path_id(&self.path)?;
        let mut s = format!("\n# hmh begin {id}\n");
        for p in &self.exclusions {
            if !matches!(
                p.as_str(),
                "uat-report/" | "openspec/" | "openspec/changes/"
            ) {
                template(p)?;
            }
            s.push_str(&format!("/{p}\n"));
        }
        Ok(format!("{s}# hmh end {id}\n"))
    }
    fn exclusion_change(&self, add: bool) -> Result<Change> {
        let path = git::excludes(&self.path)?;
        guard(&path)?;
        let before = if present(&path)? {
            Some(fs::read(&path)?)
        } else {
            None
        };
        let old = std::str::from_utf8(before.as_deref().unwrap_or_default())
            .map_err(|_| Code::ErrConflict)?;
        let block = self.block()?;
        let after = if add {
            if old.contains(&format!("# hmh begin {}", path_id(&self.path)?)) {
                return Err(Code::ErrConflict.into());
            }
            format!("{old}{block}")
        } else {
            if old.matches(&block).count() != 1 {
                return Err(Code::ErrDriftConflict.with(json!({"item":"info/exclude"})));
            }
            old.replacen(&block, "", 1)
        };
        Ok(Change {
            path,
            before,
            after: Some(after.into_bytes()),
        })
    }

    fn changes(&self, src: &Path, show: bool) -> Result<Vec<(Difference, Change)>> {
        let mut result = Vec::new();
        for (file, baseline) in &self.managed {
            let target = self.desired(src, file)?;
            let path = under(&self.path, file)?;
            let before = if present(&path)? {
                Some(fs::read(&path)?)
            } else {
                None
            };
            let edited = before.as_ref().is_some_and(|v| hash(v) != *baseline);
            let behind = hash(&target) != *baseline;
            let state = match (before.is_some(), edited, behind) {
                (false, _, _) => Drift::DriftMissing,
                (_, true, true) => Drift::DriftConflict,
                (_, true, false) => Drift::DriftLocal,
                (_, false, true) => Drift::DriftBehind,
                _ => Drift::UpToDate,
            };
            // Never echo local edits (possibly private notes) in a template diff.
            let diff = if show && behind {
                let previous = if !edited && before.is_some() {
                    before
                        .as_ref()
                        .and_then(|b| String::from_utf8(b.clone()).ok())
                } else if self.baseline_commit.bytes().all(|b| b.is_ascii_hexdigit()) {
                    let rev = format!("{}:{}", self.baseline_commit, template(file)?);
                    git::run(src, &["show", &rev])
                        .ok()
                        .and_then(|v| String::from_utf8(v).ok())
                        .and_then(|s| self.render(file, s, DEFAULTS).ok())
                        .filter(|s| hash(s) == *baseline)
                } else {
                    None
                };
                previous.map(|old| {
                    TextDiff::from_lines(&old, &target)
                        .unified_diff()
                        .header(&format!("a/{file}"), &format!("b/{file}"))
                        .to_string()
                })
            } else {
                None
            };
            result.push((
                Difference {
                    path: file.clone(),
                    state,
                    diff,
                },
                Change {
                    path,
                    before,
                    after: Some(target.into_bytes()),
                },
            ));
        }
        Ok(result)
    }
}

impl Engine {
    pub fn project_update(&self, path: &Path, update: Update) -> Result<Project> {
        if update.version_ssot.is_some() && update.clear_version_ssot
            || update.stage.is_none()
                && update.mode.is_none()
                && update.version_ssot.is_none()
                && !update.clear_version_ssot
            || update.version_ssot.as_ref().is_some_and(|s| {
                s.trim().is_empty()
                    || s.contains(['`', '\r', '\n'])
                    || s.len() > 256
                    || crate::doctor::sensitive(s)
            })
        {
            return Err(Code::ErrArguments.into());
        }
        let path = canonical(path)?;
        let _lock = self.lock()?;
        let registry_path = self.data.join("projects.json");
        guard(&registry_path)?;
        let before = if present(&registry_path)? {
            Some(fs::read(&registry_path)?)
        } else {
            None
        };
        let mut registry = self.projects()?;
        let project = registry
            .projects
            .iter_mut()
            .find(|project| project.path == path)
            .ok_or(Code::ErrProjectMissing)?;
        if update
            .expected
            .as_ref()
            .is_some_and(|expected| expected != project)
        {
            return Err(Code::ErrDriftConflict.with(json!({"reason":"PROJECT_CHANGED"})));
        }
        if let Some(stage) = update.stage {
            project.stage = stage;
        }
        if let Some(mode) = update.mode {
            project.mode = mode;
        }
        if update.clear_version_ssot {
            project.version_ssot = None;
        } else if let Some(ssot) = update.version_ssot {
            project.version_ssot = Some(ssot);
        }
        let result = project.clone();
        transaction(
            &[Change {
                path: registry_path,
                before,
                after: Some(serde_json::to_vec_pretty(&registry)?),
            }],
            || Ok(()),
        )?;
        Ok(result)
    }

    pub(crate) fn current_instruction_budget(&self, path: &Path) -> Result<Budget> {
        let root = git::root(path).unwrap_or_else(|_| path.to_owned());
        let (limit, fallbacks) = self.instruction_settings();
        instruction_budget(&root, path, limit, &fallbacks)
    }

    fn check_instructions(&self, path: &Path, proposed: Option<u64>) -> Result<Budget> {
        let root = git::root(path).unwrap_or_else(|_| path.to_owned());
        let (limit, fallbacks) = self.instruction_settings();
        let budget = slots::measure(&root, path, limit, &fallbacks, proposed)?;
        if budget.level == Level::Limit || proposed.is_some_and(|n| n > 32768) {
            return Err(Code::ErrBudget.with(json!({"instructions":budget})));
        }
        Ok(budget)
    }

    pub fn project_init(&self, path: &Path, opt: Init) -> Result<Value> {
        let absolute = std::path::absolute(path)?;
        if opt.mode == Mode::Guest {
            return Ok(
                json!({"mode":opt.mode,"slots":probe(&canonical(&absolute)?)?,"written":[]}),
            );
        }
        if opt.public && opt.mode == Mode::LocalOnly
            || opt.version_ssot.as_ref().is_some_and(|s| {
                s.contains(['`', '\r', '\n']) || s.len() > 256 || crate::doctor::sensitive(s)
            })
        {
            return Err(Code::ErrArguments.into());
        }
        let _lock = self.lock()?;
        let c = self.config()?;
        let source = c.source(opt.source.as_deref())?;
        let src = source.root(self)?;
        guard(&absolute)?;
        if absolute.parent().is_none()
            || absolute == self.home
            || self.home.starts_with(&absolute)
            || absolute.starts_with(&src)
            || absolute.starts_with(&self.data)
            || absolute.components().any(|p| {
                matches!(
                    p.as_os_str().to_string_lossy().to_lowercase().as_str(),
                    ".git" | ".codex" | ".claude" | ".agents" | ".gemini" | ".hello-my-harness"
                )
            })
        {
            return Err(Code::ErrUnsafePath.into());
        }
        if opt.public || opt.mode == Mode::LocalOnly {
            if git::root(&absolute)? != canonical(&absolute)? {
                return Err(Code::ErrNotRepository.into());
            }
        } else {
            fs::create_dir_all(&absolute)?;
        }
        let path = canonical(&absolute)?;
        let mut r = self.projects()?;
        if let Some(p) = r.projects.iter().find(|p| p.path == path) {
            if p.source_id != source.id
                || p.mode != opt.mode
                || p.stage != opt.stage
                || opt
                    .version_ssot
                    .as_ref()
                    .is_some_and(|s| p.version_ssot.as_ref() != Some(s))
            {
                return Err(Code::ErrConflict.into());
            }
            return Ok(json!({"project":p,"written":[]}));
        }
        let mut slots = probe(&path)?;
        let mut targets = Vec::new();
        let mut dirs = Vec::new();
        if slots.spec.is_none() && opt.with_openspec {
            slots.spec = Some("openspec/".into());
            dirs.extend([
                "openspec".to_string(),
                "openspec/specs".into(),
                "openspec/changes".into(),
            ]);
            targets.push("openspec/config.yaml");
        }
        if slots.architecture.is_none() && opt.stage != Stage::Prototype {
            slots.architecture = Some("ARCHITECTURE.md".into());
            targets.push("ARCHITECTURE.md");
        }
        if slots.lessons.is_none() {
            slots.lessons = Some("LESSONS.md".into());
            targets.push("LESSONS.md");
        }
        if slots.changelog.is_none() {
            slots.changelog = Some("CHANGELOG.md".into());
            targets.push("CHANGELOG.md");
        }
        if !present(&under(&path, "AGENTS.md")?)? {
            targets.push("AGENTS.md");
        }
        let mut exclusions = Vec::new();
        if opt.mode == Mode::LocalOnly {
            for t in &targets {
                exclusions.push(if t.starts_with("openspec/") {
                    "openspec/"
                } else {
                    *t
                });
            }
        } else if opt.public {
            if targets.contains(&"LESSONS.md") {
                exclusions.push("LESSONS.md");
            }
            exclusions.extend(["openspec/changes/", "uat-report/"]);
        }
        for t in &exclusions {
            if git::tracked(&path, t)? {
                return Err(Code::ErrConflict.into());
            }
        }
        let mut p = Project {
            path: path.clone(),
            mode: opt.mode,
            stage: opt.stage,
            source_id: source.id.clone(),
            baseline_commit: revision(&src)?,
            slots,
            version_ssot: opt.version_ssot,
            managed: BTreeMap::new(),
            exclusions: exclusions.iter().map(|s| s.to_string()).collect(),
            created_dirs: dirs,
            lessons_seen: BTreeSet::new(),
            extensions: BTreeMap::new(),
        };
        // Only additions made after onboarding belong in the first preview.
        if let Some(rel) = &p.slots.lessons {
            crate::flywheel::visit_lessons(&path, rel, |fingerprint, _| {
                p.lessons_seen.insert(fingerprint);
            })?;
        }
        let mut seeds = Vec::new();
        let mut proposed = None;
        for file in &targets {
            let content = p.desired(&src, file)?;
            if *file == "AGENTS.md" {
                proposed = Some(content.len() as u64);
            }
            p.managed.insert(file.to_string(), hash(&content));
            seeds.push(Change {
                path: under(&path, file)?,
                before: None,
                after: Some(content.into_bytes()),
            });
        }
        let exclude = if exclusions.is_empty() {
            vec![]
        } else {
            vec![p.exclusion_change(true)?]
        };
        let budget = self.check_instructions(&path, proposed)?;
        let result = json!({"project":p,"written":targets,"instructions":budget});
        let dirs = p.created_dirs.clone();
        r.projects.push(p);
        transaction(&exclude, || {
            for target in exclusions {
                if !git::ignored(&path, target)? {
                    return Err(Code::ErrUnsafePath.into());
                }
            }
            let mut created = Vec::new();
            let saved = (|| {
                for d in &dirs {
                    let dir = under(&path, d)?;
                    fs::create_dir(&dir)?;
                    created.push(dir);
                }
                transaction(&seeds, || self.save_registry(&r))
            })();
            if saved.is_err() {
                for d in created.iter().rev() {
                    let _ = fs::remove_dir(d);
                }
            }
            saved
        })?;
        Ok(result)
    }

    pub fn project_status(&self, path: &Path, diff: bool) -> Result<Value> {
        let path = canonical(path)?;
        let r = self.projects()?;
        let p = r
            .projects
            .iter()
            .find(|p| p.path == path)
            .ok_or(Code::ErrProjectMissing)?;
        let src = self.config()?.source(Some(&p.source_id))?.root(self)?;
        let differences: Vec<_> = p.changes(&src, diff)?.into_iter().map(|v| v.0).collect();
        let budget = self.current_instruction_budget(&path)?;
        let mut report = json!({
            "baseline_commit":p.baseline_commit, "latest_commit":revision(&src)?, "slots":p.slots,
            "mode":p.mode, "version_ssot":p.version_ssot, "files":differences, "budget":budget
        });
        // Status reports overruns without triggering the doctor/init LIMIT gate.
        if budget.level == Level::Limit {
            report["budget"]["level"] = json!("OVER");
        }
        Ok(report)
    }

    pub fn project_upgrade(&self, path: &Path) -> Result<Value> {
        let _lock = self.lock()?;
        let path = canonical(path)?;
        let mut r = self.projects()?;
        let p = r
            .projects
            .iter_mut()
            .find(|p| p.path == path)
            .ok_or(Code::ErrProjectMissing)?;
        let src = self.config()?.source(Some(&p.source_id))?.root(self)?;
        let mut updates = Vec::new();
        let mut written = Vec::new();
        let mut proposed = None;
        for (d, ch) in p.changes(&src, false)? {
            match d.state {
                Drift::DriftConflict | Drift::DriftMissing => {
                    return Err(Code::ErrDriftConflict.with(json!({"file":d.path,"item":d.path})));
                }
                Drift::DriftBehind => {
                    let bytes = ch.after.as_ref().ok_or(Code::ErrSourceInvalid)?;
                    if d.path == "AGENTS.md" {
                        proposed = Some(bytes.len() as u64);
                    }
                    if p.mode == Mode::LocalOnly
                        && (git::tracked(&path, &d.path)? || !git::ignored(&path, &d.path)?)
                    {
                        return Err(Code::ErrConflict.into());
                    }
                    p.managed.insert(d.path.clone(), hash(bytes));
                    written.push(d.path);
                    updates.push(ch);
                }
                _ => (),
            }
        }
        p.baseline_commit = revision(&src)?;
        let budget = self.check_instructions(&path, proposed)?;
        let out =
            json!({"baseline_commit":p.baseline_commit,"written":written,"instructions":budget});
        transaction(&updates, || self.save_registry(&r))?;
        Ok(out)
    }

    pub fn project_eject(&self, path: &Path) -> Result<Value> {
        let _lock = self.lock()?;
        let path = canonical(path)?;
        let mut r = self.projects()?;
        let pos = r
            .projects
            .iter()
            .position(|p| p.path == path)
            .ok_or(Code::ErrProjectMissing)?;
        let p = r.projects.remove(pos);
        let mut changes = Vec::new();
        let mut removed = Vec::new();
        for (file, digest) in &p.managed {
            template(file)?;
            let dest = under(&path, file)?;
            if !present(&dest)? {
                continue;
            }
            let bytes = fs::read(&dest)?;
            if hash(&bytes) != *digest || (p.mode == Mode::LocalOnly && git::tracked(&path, file)?)
            {
                return Err(Code::ErrDriftConflict.with(json!({"file":file,"item":file})));
            }
            changes.push(Change {
                path: dest,
                before: Some(bytes),
                after: None,
            });
            removed.push(file);
        }
        if !p.exclusions.is_empty() {
            let mut ch = p.exclusion_change(false)?;
            // Retaining archives must not make them visible to the index.
            if p.exclusions.iter().any(|s| s == "uat-report/") && path.join("uat-report").exists() {
                ch.after
                    .as_mut()
                    .ok_or(Code::ErrConfig)?
                    .extend_from_slice(b"\n/uat-report/\n");
            }
            changes.push(ch);
        }
        for d in &p.created_dirs {
            if !matches!(
                d.as_str(),
                "openspec" | "openspec/specs" | "openspec/changes"
            ) {
                return Err(Code::ErrUnsafePath.into());
            }
            under(&path, d)?;
        }
        transaction(&changes, || self.save_registry(&r))?;
        for d in p.created_dirs.iter().rev() {
            let _ = fs::remove_dir(under(&path, d)?);
        }
        Ok(json!({"removed":removed}))
    }
}
