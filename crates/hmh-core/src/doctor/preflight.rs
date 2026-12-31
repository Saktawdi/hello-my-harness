use crate::{
    Code, Engine, Result,
    registry::is_link,
    source::{Source, Visibility, git},
};
use regex_lite::Regex;
use serde_json::{Value, json};
use std::{collections::BTreeSet, fs, path::Path, sync::LazyLock};
use zeroize::Zeroizing;

static PATH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r#"(?i)(?:\b[a-z]:[\\/]|\\\\[^\\\s]+\\|/(?:home|users|root|private|volumes|mnt|tmp|var|opt|srv|media|workspace)/)[^\s"'`<>]*"#
).unwrap()
});
static SECRET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r#"(?i)(?:-----BEGIN (?:[A-Z0-9]+ )*PRIVATE KEY-----|(?:gh[pousr]_|github_pat_|sk-|AKIA|xox[bpars]-)[a-z0-9_.-]{10,}|(?:bearer|basic)\s+[a-z0-9_.=/+~-]{6,}|(?:password|passwd|api[_-]?key|token|secret|authorization|cookie|pat)["']?\s*[:=]\s*(?:"[^"\r\n$\[<{][^"\r\n]*"|'[^'\r\n$\[<{][^'\r\n]*'|[^\s"'`<>{}$\[]+)|https?://[^/\s@]+:[^/\s@]+@)"#
).unwrap()
});
static ADDRESS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)(?:https?://|ssh://|git@|[a-z0-9_.+-]+@)[^\s"'`<>]+|\b(?:\d{1,3}\.){3}\d{1,3}\b"#,
    )
    .unwrap()
});

pub(crate) fn sensitive(s: &str) -> bool {
    SECRET.is_match(s) || PATH.is_match(s)
}

pub(crate) fn all_private_terms(engine: &Engine, sources: &[Source]) -> Result<Vec<String>> {
    let mut terms = Vec::new();
    for source in sources {
        terms.extend(private_terms(engine, source)?);
    }
    Ok(terms)
}

fn private_terms(engine: &Engine, s: &Source) -> Result<Vec<String>> {
    if s.visibility != Visibility::Private {
        return Ok(Vec::new());
    }
    let mut terms = vec![s.url.clone()];
    if s.kind == crate::source::Kind::Git {
        terms.push(s.path(engine)?.to_string_lossy().into_owned());
    }
    if let Some(short) = s
        .url
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\', ':'])
        .next()
    {
        let repo = short.trim_end_matches(".git");
        if !repo.is_empty() {
            terms.push(repo.to_string());
        }
    }
    Ok(terms
        .into_iter()
        .map(|s| s.replace('\\', "/").to_lowercase())
        .collect())
}

fn normalize_private(text: &str) -> Zeroizing<String> {
    Zeroizing::new(text.replace("\\\\", "/").replace('\\', "/").to_lowercase())
}

fn private_match(text: &str, terms: &[String]) -> bool {
    if terms.is_empty() {
        return false;
    }
    let normalized = normalize_private(text);
    terms.iter().any(|needle| normalized.contains(needle))
}

pub(crate) fn scrub(line: &str, terms: &[String]) -> String {
    if private_match(line, terms) {
        return "[REDACTED:PRIVATE_SOURCE]".into();
    }
    // A credential may contain spaces or separators. Never forward the tail
    // of the field after a match, even if a quote is missing.
    let text = if let Some(hit) = SECRET.find(line) {
        format!("{}[REDACTED:SECRET]", &line[..hit.start()])
    } else {
        line.to_owned()
    };
    let text = ADDRESS.replace_all(&text, "[REDACTED:ADDRESS]");
    PATH.replace_all(&text, "[REDACTED:PATH]").into_owned()
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
enum Rule {
    AbsolutePath,
    PlaintextCredential,
    PrivateSource,
    UnsafePath,
    ErrUatNotGitignored,
}

impl Rule {
    fn issue(self, path: &str, line: usize) -> Value {
        // Even an apparently harmless excerpt may include part of a credential.
        let summary = match self {
            Self::AbsolutePath => "[REDACTED:PATH] 请改用相对路径",
            Self::PlaintextCredential => "[REDACTED:SECRET] 请移除明文凭据",
            Self::PrivateSource => "[REDACTED:PRIVATE_SOURCE] 请移除私有来源信息",
            Self::UnsafePath => "[REDACTED:PATH] 无法安全访问父目录",
            Self::ErrUatNotGitignored => "请忽略验收目录并确保其未被跟踪",
        };
        json!({"code":self, "file":path, "path":path, "line":line, "rule":self, "summary":summary})
    }
}

// Merge identical findings from the index and worktree, retaining distinct
// lines and rules. Count only the newlines since the previous match.
type Hits = BTreeSet<(usize, Rule)>;

fn record_lines(hits: &mut Hits, rule: Rule, text: &str, starts: impl Iterator<Item = usize>) {
    let (mut offset, mut line) = (0, 1);
    for start in starts {
        line += text[offset..start].bytes().filter(|&b| b == b'\n').count();
        hits.insert((line, rule));
        offset = start;
    }
}

fn inspect(bytes: &[u8], terms: &[String], hits: &mut Hits) {
    // Windows tools can write UTF-16 text with a byte order mark.
    let wide;
    let utf8;
    let decoded = if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
        let words = bytes[2..].as_chunks::<2>().0.iter().map(|&b| {
            if bytes[0] == 0xff {
                u16::from_le_bytes(b)
            } else {
                u16::from_be_bytes(b)
            }
        });
        wide = Zeroizing::new(
            char::decode_utf16(words)
                .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
                .collect::<String>(),
        );
        wide.as_str()
    } else {
        utf8 = String::from_utf8_lossy(bytes);
        utf8.as_ref()
    };
    // Match across line breaks, e.g. a credential assignment split after '='.
    for (rule, pattern) in [
        (Rule::AbsolutePath, &*PATH),
        (Rule::PlaintextCredential, &*SECRET),
    ] {
        record_lines(
            hits,
            rule,
            decoded,
            pattern.find_iter(decoded).map(|m| m.start()),
        );
    }
    if !terms.is_empty() {
        let normalized = normalize_private(decoded);
        for term in terms {
            record_lines(
                hits,
                Rule::PrivateSource,
                &normalized,
                normalized.match_indices(term).map(|(i, _)| i),
            );
        }
    }
}

impl Engine {
    pub fn preflight(&self, cwd: &Path) -> Result<Value> {
        let repo = git::root(cwd)?;
        let reg = self.projects()?;
        let config = self.config()?;
        let associated = reg.projects.iter().find(|p| p.path == repo);
        let terms = if let Some(p) = associated {
            private_terms(self, config.source(Some(&p.source_id))?)?
        } else {
            all_private_terms(self, &config.sources)?
        };
        let mut issues = Vec::new();
        if !git::ignored(&repo, "uat-report/")? || git::tracked(&repo, "uat-report")? {
            // Path-only findings are anchored at line 1.
            issues.push(Rule::ErrUatNotGitignored.issue("uat-report/", 1));
        }
        let dir = repo.clone();
        let (scanned, issues) = git::visit_index(
            &repo,
            (0usize, issues),
            move |(scanned, issues), path, blob| {
                let mut hits = Hits::new();
                inspect(path.as_bytes(), &terms, &mut hits);
                let display = if hits.is_empty() { path } else { "[REDACTED]" };
                if let Some(content) = blob {
                    inspect(content, &terms, &mut hits);
                    let file = dir.join(path);
                    if crate::registry::guard(file.parent().ok_or(Code::ErrUnsafePath)?).is_err() {
                        hits.insert((1, Rule::UnsafePath));
                    } else if crate::registry::present(&file)? {
                        let meta = fs::symlink_metadata(&file)?;
                        if is_link(&meta) {
                            inspect(
                                fs::read_link(&file)?.to_string_lossy().as_bytes(),
                                &terms,
                                &mut hits,
                            );
                        } else if meta.is_file() {
                            if meta.len() > 128 << 20 {
                                return Err(
                                    Code::ErrPreflight.with(json!({"reason":"FILE_TOO_LARGE"}))
                                );
                            }
                            let actual = Zeroizing::new(fs::read(file)?);
                            if actual.as_slice() != content {
                                inspect(&actual, &terms, &mut hits);
                            }
                        }
                    }
                }
                *scanned += 1;
                for (line, rule) in hits {
                    issues.push(rule.issue(display, line));
                }
                Ok(())
            },
        )?;
        let report = json!({"scanned":scanned,"issues":issues});
        if !issues.is_empty() {
            return Err(Code::ErrPreflight.with(report));
        }
        Ok(report)
    }
}
