use crate::{
    Code, Result,
    registry::{guard, under},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{fs, path::Path};

#[derive(Clone, Default, Serialize, Deserialize, Debug, PartialEq, Eq)]
pub struct Slots {
    pub spec: Option<String>,
    pub architecture: Option<String>,
    pub lessons: Option<String>,
    pub changelog: Option<String>,
}

fn assign(slot: &mut Option<String>, path: String) -> Result<()> {
    if let Some(old) = slot {
        return Err(Code::ErrAmbiguousSlot.with(json!({"paths":[old,path]})));
    }
    *slot = Some(path);
    Ok(())
}

pub fn probe(root: &Path) -> Result<Slots> {
    let mut slots = Slots::default();
    for prefix in ["", "doc/", "docs/"] {
        let dir = root.join(prefix);
        guard(&dir)?;
        if !dir.is_dir() {
            continue;
        }
        for item in fs::read_dir(dir)? {
            let item = item?;
            let Ok(base) = item.file_name().into_string() else {
                continue;
            };
            let lower = base.to_ascii_lowercase();
            let slot = match lower.as_str() {
                "openspec" if !prefix.is_empty() => continue,
                "openspec" | "spec" | "specs" | "spec.md" | "specs.md" => &mut slots.spec,
                "architecture" | "architecture.md" => &mut slots.architecture,
                _ if !prefix.is_empty() && lower.starts_with("architecture") => {
                    &mut slots.architecture
                }
                "lessons" | "lessons.md" => &mut slots.lessons,
                "changelog" | "changelog.md" | "changelog.rst" | "changes.md" => {
                    &mut slots.changelog
                }
                _ => continue,
            };
            let mut relative = format!("{prefix}{base}");
            if under(root, &relative)?.is_dir() {
                relative.push('/');
            }
            assign(slot, relative)?;
        }
    }
    Ok(slots)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Level {
    Ok,
    Warn,
    #[serde(alias = "OVER")]
    Limit,
    Disabled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Budget {
    pub bytes: u64,
    pub limit: u64,
    pub warning: u64,
    pub level: Level,
    pub files: Vec<(String, u64)>,
}

pub fn instruction_budget(
    root: &Path,
    cwd: &Path,
    limit: u64,
    fallbacks: &[String],
) -> Result<Budget> {
    measure(root, cwd, limit, fallbacks, None)
}

pub(super) fn measure(
    root: &Path,
    cwd: &Path,
    limit: u64,
    fallbacks: &[String],
    proposed_bytes: Option<u64>,
) -> Result<Budget> {
    let tail = cwd.strip_prefix(root).map_err(|_| Code::ErrUnsafePath)?;
    let mut dir = root.to_owned();
    let mut files = Vec::new();
    for part in std::iter::once(None).chain(tail.iter().map(Some)) {
        if let Some(component) = part {
            dir.push(component);
        }
        for file in ["AGENTS.override.md", "AGENTS.md"]
            .into_iter()
            .chain(fallbacks.iter().map(String::as_str))
        {
            if file.contains(['/', '\\']) {
                return Err(Code::ErrUnsafePath.into());
            }
            let candidate = under(&dir, file)?;
            let proposed = proposed_bytes.filter(|_| dir == cwd && file == "AGENTS.md");
            if proposed.is_some() || candidate.is_file() {
                let bytes = match proposed {
                    Some(size) => size,
                    None => candidate.metadata()?.len(),
                };
                if bytes == 0 {
                    continue;
                }
                let rel = candidate
                    .strip_prefix(root)
                    .map_err(|_| Code::ErrUnsafePath)?
                    .to_string_lossy()
                    .replace('\\', "/");
                files.push((rel, bytes));
                break;
            }
        }
    }
    let bytes =
        files.iter().map(|(_, size)| size).sum::<u64>() + 2 * files.len().saturating_sub(1) as u64;
    let warning = 8192.min(limit / 4);
    let level = if limit == 0 {
        Level::Disabled
    } else if bytes > limit {
        Level::Limit
    } else if bytes >= warning {
        Level::Warn
    } else {
        Level::Ok
    };
    Ok(Budget {
        bytes,
        limit,
        warning,
        level,
        files,
    })
}
