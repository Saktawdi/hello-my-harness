use crate::{
    Code, Engine, Result,
    doctor::{all_private_terms, scrub},
    registry::{Change, canonical, hash, present, transaction, under},
    source::{Kind, Visibility, git},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use similar::TextDiff;
use std::{collections::BTreeSet, fs, path::Path};
use zeroize::Zeroizing;

#[derive(Default, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    pub export: Option<std::path::PathBuf>,
    pub apply: Option<String>,
    pub checkout: Option<std::path::PathBuf>,
}

fn visit_rows(file: &Path, visit: &mut impl FnMut(String, &str)) -> Result<()> {
    let text = Zeroizing::new(fs::read_to_string(file)?);
    for line in text.lines().map(str::trim) {
        let row = if line.starts_with('|') {
            let fields: Vec<_> = line.trim_matches('|').split('|').map(str::trim).collect();
            if fields.len() < 3 || !fields[0].starts_with(|c: char| c.is_ascii_digit()) {
                continue;
            }
            fields[1..].join(" → ")
        } else if let Some(item) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
            item.into()
        } else {
            continue;
        };
        if !row.is_empty() {
            let row = Zeroizing::new(row);
            visit(hash(line), &row);
        }
    }
    Ok(())
}

pub(crate) fn visit_lessons(
    root: &Path,
    relative: &str,
    mut visit: impl FnMut(String, &str),
) -> Result<bool> {
    let path = under(root, relative)?;
    if path.is_dir() {
        for entry in fs::read_dir(&path)? {
            let entry = entry?;
            if entry.file_type()?.is_file()
                && entry
                    .path()
                    .extension()
                    .is_some_and(|s| s.eq_ignore_ascii_case("md"))
            {
                crate::registry::guard(&entry.path())?;
                visit_rows(&entry.path(), &mut visit)?;
            }
        }
    } else if path.is_file() {
        visit_rows(&path, &mut visit)?;
    } else {
        return Ok(false);
    }
    Ok(true)
}

impl Engine {
    pub fn flywheel(&self, opts: Options) -> Result<Value> {
        if opts.export.is_some() && opts.apply.is_some() {
            return Err(Code::ErrArguments.into());
        }
        let _lock = (opts.apply.is_some() || opts.export.is_some())
            .then(|| self.lock())
            .transpose()?;
        let cfg = self.config()?;
        let source = cfg.source(None)?;
        let terms = all_private_terms(self, &cfg.sources)?;
        let mut registry = self.projects()?;
        let mut entries = BTreeSet::new();
        let mut skipped = 0;
        for p in &mut registry.projects {
            let Some(rel) = &p.slots.lessons else {
                continue;
            };
            let found = visit_lessons(&p.path, rel, |fingerprint, raw| {
                if !p.lessons_seen.insert(fingerprint) {
                    return;
                }
                let clean = scrub(raw, &terms);
                if clean == "[REDACTED:PRIVATE_SOURCE]"
                    || clean.contains("```")
                    || clean.contains("<!--")
                    || clean.chars().any(|c| c.is_control())
                {
                    skipped += 1;
                    return;
                }
                entries.insert(format!("- {}", clean.replace(['<', '>'], "")));
            })?;
            if !found {
                skipped += 1;
            }
        }
        let markdown = entries.iter().map(|s| format!("{s}\n")).collect::<String>();
        let root = if let Some(ref dir) = opts.checkout {
            let path = canonical(dir)?;
            if source.kind != Kind::Git
                || source.visibility != Visibility::Private
                || !source.writable
                || git::text(&path, &["remote", "get-url", "origin"])? != source.url
                || path.starts_with(&self.data)
            {
                return Err(Code::ErrReadOnly.into());
            }
            crate::source::validate_tree(&path)?;
            path
        } else {
            source.root(self)?
        };
        let dest = under(&root, "LESSONS.md")?;
        let old = if present(&dest)? {
            Some(fs::read_to_string(&dest)?)
        } else {
            None
        };
        let mut updated = old.clone().unwrap_or_default();
        if !markdown.is_empty() {
            if updated.is_empty() {
                updated.push_str("# LESSONS\n");
            }
            if !updated.ends_with('\n') {
                updated.push('\n');
            }
            updated.push_str(&markdown);
        }
        // With an unterminated last line a unified patch repeats that existing
        // line. Exclude it from previews and refuse to export an inexact patch.
        let base = old.as_deref().unwrap_or_default();
        let missing_lf = !markdown.is_empty() && !base.is_empty() && !base.ends_with('\n');
        let diff = if missing_lf {
            markdown.lines().map(|s| format!("+{s}\n")).collect()
        } else {
            TextDiff::from_lines(base, &updated)
                .unified_diff()
                .context_radius(0)
                .header(
                    if old.is_some() {
                        "a/LESSONS.md"
                    } else {
                        "/dev/null"
                    },
                    "b/LESSONS.md",
                )
                .to_string()
        };
        let preview = hash(format!(
            "{}\n{}\n{}\n{}",
            source.id,
            root.display(),
            hash(old.as_deref().unwrap_or("")),
            diff
        ));
        let writable = source.writable && (source.kind == Kind::Local || opts.checkout.is_some());
        if let Some(ref expected) = opts.apply {
            if !writable {
                return Err(Code::ErrReadOnly.into());
            }
            if expected != &preview {
                return Err(Code::ErrDriftConflict.with(json!({"item":"preview"})));
            }
            if !entries.is_empty() {
                transaction(
                    &[Change {
                        path: dest,
                        before: old.map(String::into_bytes),
                        after: Some(updated.into_bytes()),
                    }],
                    || self.save_registry(&registry),
                )?;
            }
        } else if let Some(ref export) = opts.export {
            let out = std::path::absolute(export)?;
            if out.starts_with(&self.data) || out.starts_with(&root) {
                return Err(Code::ErrUnsafePath.into());
            }
            let data = match out.extension().and_then(|v| v.to_str()) {
                Some("md") => &markdown,
                Some("patch" | "diff") if missing_lf => return Err(Code::ErrRedaction.into()),
                Some("patch" | "diff") => &diff,
                _ => return Err(Code::ErrArguments.into()),
            };
            if present(&out)? {
                return Err(Code::ErrConflict.into());
            }
            transaction(
                &[Change {
                    path: out,
                    before: None,
                    after: Some(data.as_bytes().to_vec()),
                }],
                || self.save_registry(&registry),
            )?;
        }
        Ok(
            json!({"entries":entries.len(),"skipped":skipped,"diff":diff,"preview":preview,
            "writable":writable,"applied":opts.apply.is_some(),"exported":opts.export.is_some()}),
        )
    }
}
