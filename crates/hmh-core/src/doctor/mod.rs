mod preflight;
use crate::{
    Code, Engine, Result,
    project::instruction_budget,
    registry::{canonical, guard},
    source::git,
};
pub(crate) use preflight::{all_private_terms, scrub, sensitive};
use serde_json::{Value, json};
use std::{
    env, fs,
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

    pub fn doctor(&self, cwd: &Path) -> Result<Value> {
        let cwd = canonical(cwd)?;
        let root = git::root(&cwd).unwrap_or_else(|_| cwd.clone());
        let (limit, fallbacks) = self.instruction_settings();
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
        let budget = instruction_budget(&root, &cwd, limit, &fallbacks)?;
        let report = json!({"instructions":budget,"mcp":mcp,"caches":self.caches()});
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
