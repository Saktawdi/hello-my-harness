mod preflight;
use crate::{
    Code, Engine, Result,
    registry::{canonical, guard, is_link},
};
pub(crate) use preflight::{all_private_terms, scrub, sensitive};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
};
use zeroize::Zeroizing;

pub fn validate_mcp(path: &Path, text: &str) -> Result<()> {
    if path.extension().is_some_and(|x| x == "toml") {
        let table = text
            .parse::<toml::Table>()
            .map_err(|_| Code::ErrMcpInvalid)?;
        if table.get("mcp_servers").is_some_and(|v| !v.is_table()) {
            return Err(Code::ErrMcpInvalid.into());
        }
    } else {
        let val = serde_json::from_str::<Value>(text).map_err(|_| Code::ErrMcpInvalid)?;
        if !val.is_object() || val.get("mcpServers").is_some_and(|v| !v.is_object()) {
            return Err(Code::ErrMcpInvalid.into());
        }
    }
    Ok(())
}

fn variable(key: &str, fallback: impl Into<PathBuf>) -> PathBuf {
    env::var_os(key)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| fallback.into())
}

fn system_volume(path: &Path) -> Option<bool> {
    let existing = path.ancestors().find(|p| p.exists())?;
    let actual = canonical(existing).ok()?;
    #[cfg(windows)]
    {
        let sys = canonical(&PathBuf::from(env::var_os("SystemRoot")?)).ok()?;
        let drive = |p: &Path| {
            p.components()
                .next()
                .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
        };
        Some(drive(&sys) == drive(&actual))
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let root = if cfg!(target_os = "macos") && Path::new("/System/Volumes/Data").exists() {
            "/System/Volumes/Data"
        } else {
            "/"
        };
        Some(fs::metadata(root).ok()?.dev() == actual.metadata().ok()?.dev())
    }
}

fn exceeds_200_lines(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    let Ok(file) = fs::File::open(path) else {
        return false;
    };
    let mut reader = BufReader::new(file);
    // Stop at the first byte of line 201, without retaining any instructions.
    (0..200).all(|_| matches!(reader.skip_until(b'\n'), Ok(1..)))
        && reader.fill_buf().is_ok_and(|buf| !buf.is_empty())
}

impl Engine {
    fn caches(&self) -> Vec<Value> {
        let win = cfg!(windows);
        let base = if win {
            variable("LOCALAPPDATA", self.home.join("AppData/Local"))
        } else if cfg!(target_os = "macos") {
            self.home.join("Library/Caches")
        } else {
            variable("XDG_CACHE_HOME", self.home.join(".cache"))
        };
        let npm = if win {
            base.join("npm-cache")
        } else {
            self.home.join(".npm")
        };
        let pnpm = if win {
            base.join("pnpm/store")
        } else if cfg!(target_os = "macos") {
            self.home.join("Library/pnpm/store")
        } else {
            variable("XDG_DATA_HOME", self.home.join(".local/share")).join("pnpm/store")
        };
        let npm = variable("npm_config_cache", variable("NPM_CONFIG_CACHE", npm));
        let pnpm = variable("npm_config_store_dir", variable("PNPM_STORE_DIR", pnpm));
        let cargo = variable("CARGO_HOME", self.home.join(".cargo"));
        let paths = [
            (
                "playwright",
                variable("PLAYWRIGHT_BROWSERS_PATH", base.join("ms-playwright")),
            ),
            (
                "uv",
                variable(
                    "UV_CACHE_DIR",
                    base.join(if win { "uv/cache" } else { "uv" }),
                ),
            ),
            ("npm", npm),
            ("pnpm", pnpm),
            ("cargo", cargo.join("registry")),
            ("cargo-git", cargo.join("git")),
            (
                "pip",
                variable(
                    "PIP_CACHE_DIR",
                    base.join(if win { "pip/Cache" } else { "pip" }),
                ),
            ),
        ];
        paths.into_iter().map(|(tool, path)| {
            json!({"tool":tool,"path":path,"exists":path.exists(),"system_disk":system_volume(&path)})
        }).collect()
    }

    pub(crate) fn instruction_settings(&self) -> (u64, Vec<String>) {
        let path = self.home.join(".codex/config.toml");
        let mut limit = 32768;
        let mut fallbacks = Vec::new();
        if guard(&path).is_ok()
            && path.is_file()
            && let Ok(text) = fs::read_to_string(path).map(Zeroizing::new)
            && let Ok(config) = text.parse::<toml::Table>()
        {
            if let Some(n) = config
                .get("project_doc_max_bytes")
                .and_then(|v| v.as_integer())
            {
                limit = limit.min(n.max(0) as u64);
            }
            if let Some(list) = config
                .get("project_doc_fallback_filenames")
                .and_then(|v| v.as_array())
            {
                fallbacks.extend(list.iter().filter_map(|v| v.as_str().map(String::from)));
            }
        }
        (limit, fallbacks)
    }

    pub(crate) fn runtime_warnings(&self, project: &Path, codex_home: &Path) -> Vec<Value> {
        let mut warnings = Vec::new();
        let default = self.home.join(".codex");
        let custom = codex_home != default
            && !matches!((canonical(codex_home), canonical(&default)), (Ok(a), Ok(b)) if a == b);
        if custom {
            warnings.push(json!({
                "host":"codex", "level":"warning", "code":"CODEX_HOME_NON_DEFAULT",
                "message":"CODEX_HOME 指向非默认目录，请核对 ~/.codex 中同步的规则是否生效。"
            }));
        }
        let mut override_warning = |scope: &str, path: &str| {
            warnings.push(json!({
                "host":"codex", "level":"warning", "code":"CODEX_AGENTS_OVERRIDE",
                "scope":scope, "path":path,
                "message":"Codex 会优先使用 AGENTS.override.md，忽略同目录的 AGENTS.md。"
            }));
        };
        let override_exists =
            |path: &Path| fs::symlink_metadata(path).is_ok_and(|m| m.is_file() || is_link(&m));
        if override_exists(&codex_home.join("AGENTS.override.md")) {
            override_warning(
                "global",
                if custom {
                    "$CODEX_HOME/AGENTS.override.md"
                } else {
                    "~/.codex/AGENTS.override.md"
                },
            );
        }
        // Check each project-level directory without following links. Empty override
        // files still take precedence and must be visible in the warning list.
        let root = crate::source::git::root(project).unwrap_or_else(|_| project.to_owned());
        for dir in project.ancestors().take_while(|dir| dir.starts_with(&root)) {
            let path = dir.join("AGENTS.override.md");
            if override_exists(&path) {
                let display = path.strip_prefix(&root).map_or_else(
                    |_| path.to_string_lossy().into_owned(),
                    |rel| rel.to_string_lossy().replace('\\', "/"),
                );
                override_warning("project", &display);
            }
        }

        let shared = self.home.join(".gemini/config/skills");
        if let Ok(entries) = fs::read_dir(self.home.join(".gemini/skills")) {
            let mut names: Vec<_> = entries
                .flatten()
                .filter_map(|entry| {
                    let name = entry.file_name().into_string().ok()?;
                    (entry.path().join("SKILL.md").is_file()
                        && shared.join(&name).join("SKILL.md").is_file())
                    .then_some(name)
                })
                .collect();
            names.sort_unstable();
            for name in names {
                warnings.push(json!({
                    "host":"antigravity", "level":"warning", "code":"ANTIGRAVITY_SKILL_SHADOWED",
                    "skill":name,
                    "message":"Antigravity CLI 优先使用 ~/.gemini/skills/，可能遮蔽 ~/.gemini/config/skills/ 中的同名技能。"
                }));
            }
        }
        if exceeds_200_lines(&self.home.join(".claude/CLAUDE.md")) {
            warnings.push(json!({
                "host":"claude", "level":"warning", "code":"CLAUDE_MD_LONG", "path":"~/.claude/CLAUDE.md",
                "message":"CLAUDE.md 超过 200 行，可考虑把低频细节移到按需查阅的文档。"
            }));
        }
        warnings
    }

    pub fn doctor(&self, cwd: &Path) -> Result<Value> {
        let cwd = canonical(cwd)?;
        let mut mcp = Vec::new();
        for (id, h) in self.hosts()? {
            let Some(path) = h.mcp else { continue };
            let status = if guard(&path).is_err() {
                "UNSAFE"
            } else if !path.exists() {
                "MISSING"
            } else if let Ok(text) = fs::read_to_string(&path) {
                let text = Zeroizing::new(text);
                if validate_mcp(&path, &text).is_err() {
                    "INVALID"
                } else {
                    "VALID"
                }
            } else {
                "UNREADABLE"
            };
            mcp.push(json!({"host":id,"status":status}));
        }
        let budget = self.current_instruction_budget(&cwd)?;
        let warnings =
            self.runtime_warnings(&cwd, &variable("CODEX_HOME", self.home.join(".codex")));
        let report =
            json!({"instructions":budget,"mcp":mcp,"caches":self.caches(),"warnings":warnings});
        if budget.level == crate::project::Level::Limit {
            return Err(Code::ErrBudget.with(report));
        }
        if mcp
            .iter()
            .any(|m| !matches!(m["status"].as_str(), Some("VALID" | "MISSING")))
        {
            return Err(Code::ErrMcpInvalid.with(report));
        }
        Ok(report)
    }
}
