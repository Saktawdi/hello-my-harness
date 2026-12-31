#![forbid(unsafe_code)]
use clap::{Parser, Subcommand, ValueEnum, error::ErrorKind};
use hmh_core::{Code, Engine, Error, Result, flywheel, project, source, uat};
use serde_json::{Value, json};
use std::{
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

#[derive(Parser)]
#[command(
    name = "hmh",
    version,
    about = "管理母库、宿主规则、项目接入与隔离 UAT",
    after_help = "退出码  0 成功  1 通用错误  2 缺少凭据、非 TTY 或需人工介入  3 冲突需确认  4 防泄露或安全拦截",
    disable_help_subcommand = true
)]
struct Cli {
    /// 每次调用只输出一行 JSON 回执。
    #[arg(global = true, long)]
    json: bool,
    /// 以此目录为命令工作目录。
    #[arg(global = true, long, default_value = ".")]
    cwd: PathBuf,
    /// Emit only allow-listed structured events on stderr.
    #[arg(global = true, long)]
    diagnostics: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// 管理本地直连目录和远程 Git 镜像。
    #[command(subcommand)]
    Source(Source),
    /// 投影全局规则与技能，检查冲突和回滚备份。
    #[command(subcommand)]
    Global(Global),
    /// 探测文档槽位，接入、升级或退出项目。
    #[command(subcommand)]
    Project(Project),
    /// 管理仓库凭据与各工作树的验收记录。
    #[command(subcommand)]
    Uat(Uat),
    /// 核算指令链，检查缓存盘和宿主 MCP 配置。
    Doctor,
    /// 扫描 Git 索引和已跟踪文件的工作树内容。
    Preflight,
    /// 预览自接入以来新增的脱敏经验。
    Flywheel {
        /// Export a local .md, .patch or .diff without modifying the source.
        #[arg(long, conflicts_with = "apply")]
        export: Option<PathBuf>,
        /// Apply only the reviewed preview fingerprint.
        #[arg(long)]
        apply: Option<String>,
        /// A writable private checkout with matching origin, outside the mirror.
        #[arg(long)]
        checkout: Option<PathBuf>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum Auth {
    None,
    Git,
    Ssh,
    Pat,
}
#[derive(Subcommand)]
enum Source {
    /// 注册本地目录、HTTPS URL 或 SSH 地址。PAT 仅允许在终端隐藏输入。
    Add {
        id: String,
        url: String,
        /// HTTPS 公开仓库请省略 PAT，显式使用会返回 ERR_PUBLIC_PAT。
        #[arg(long, alias = "auth-mode")]
        auth: Option<Auth>,
        /// 跟踪分支或锁定标签、提交。
        #[arg(long = "ref", alias = "ref-pin")]
        pin: Option<String>,
        /// 仅用于本地源，标记为公开。
        #[arg(long, conflicts_with = "private")]
        public: bool,
        /// 仅用于本地源，标记为私有（默认）。
        #[arg(long)]
        private: bool,
        #[arg(long)]
        read_only: bool,
    },
    List,
    Use {
        id: String,
    },
    Sync {
        id: Option<String>,
    },
    Test {
        id: Option<String>,
    },
    Remove {
        id: String,
    },
}

#[derive(Subcommand)]
enum Global {
    /// 默认使用软链。宿主可选 codex、claude、antigravity 或自定义 ID。
    Sync {
        #[arg(long, default_value = "codex")]
        host: String,
        /// 复制规则和技能，适合没有软链权限的系统。
        #[arg(long)]
        copy_global: bool,
        /// 替换冲突项，替换前生成可回滚快照。
        #[arg(long)]
        replace_global: bool,
    },
    Status {
        #[arg(long, default_value = "codex")]
        host: String,
        #[arg(long)]
        copy_global: bool,
    },
    Rollback {
        #[arg(long, default_value = "codex")]
        host: String,
        #[arg(long)]
        backup: Option<String>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum Stage {
    Prototype,
    Mvp,
    Production,
}

#[derive(Subcommand)]
enum Project {
    /// 默认接入新项目。--existing 复用原有文档，--local-only 排除新增文件，--guest 仅探测。
    Init {
        path: Option<PathBuf>,
        #[arg(long, default_value = "prototype")]
        stage: Stage,
        #[arg(long,conflicts_with_all=["guest","existing","public"])]
        local_only: bool,
        #[arg(long,conflicts_with_all=["existing","public","with_openspec","version_ssot"])]
        guest: bool,
        #[arg(long)]
        existing: bool,
        #[arg(long)]
        public: bool,
        #[arg(long)]
        with_openspec: bool,
        #[arg(long)]
        version_ssot: Option<String>,
        #[arg(long)]
        source: Option<String>,
    },
    Status {
        path: Option<PathBuf>,
    },
    Diff {
        path: Option<PathBuf>,
    },
    Upgrade {
        path: Option<PathBuf>,
    },
    Eject {
        path: Option<PathBuf>,
    },
    List,
}

#[derive(Clone, Copy, ValueEnum)]
enum Field {
    Password,
    Text,
    Token,
    Cookie,
    Totp,
}
impl From<Field> for uat::Kind {
    fn from(value: Field) -> Self {
        match value {
            Field::Password => Self::Password,
            Field::Text => Self::Text,
            Field::Token => Self::Token,
            Field::Cookie => Self::Cookie,
            Field::Totp => Self::Totp,
        }
    }
}

#[derive(Subcommand)]
enum Uat {
    /// Git 项目须直接忽略 uat-report/。非 Git 目录以 --cwd 为根。
    Init {
        #[arg(long)]
        journey: Option<String>,
    },
    /// 仅登记用途和类型，值通过 edit 输入。
    Request {
        #[arg(long)]
        key: String,
        #[arg(long)]
        desc: String,
        #[arg(long = "type", default_value = "password")]
        kind: Field,
    },
    /// 只报告各键状态和用途。缺项返回 2，损坏返回 4。
    Status,
    /// 隐藏输入。用 --origin 和 --cdp 为指定旅程授权隔离测试页。
    #[command(
        after_help = "浏览器验收先执行 init --journey <名称>，再在终端执行 edit --journey <名称> --origin <测试页地址> --cdp <本机端点>。已有值可用 --key 重新录入并绑定来源。"
    )]
    Edit {
        #[arg(long)]
        key: Option<String>,
        #[arg(long, requires = "key")]
        desc: Option<String>,
        #[arg(long = "type", requires = "key")]
        kind: Option<Field>,
        #[arg(long)]
        origin: Option<String>,
        #[arg(long, requires = "origin")]
        cdp: Option<String>,
        #[arg(long, default_value = "default")]
        journey: String,
    },
    /// 仅限已授权的隔离测试页。支持 CSS、@ref、Cookie、LocalStorage、单次同源 Authorization 或 X-* 请求头。
    Inject {
        #[arg(long)]
        cdp: String,
        #[arg(
            long,
            required_unless_present = "restore_storage",
            conflicts_with = "restore_storage"
        )]
        key: Option<String>,
        /// 仅在同一有效授权的隔离页面恢复 wait-login 保存的状态。
        #[arg(long, group = "destination")]
        restore_storage: bool,
        #[arg(long, default_value = "default")]
        journey: String,
        #[arg(long, group = "destination")]
        selector: Option<String>,
        #[arg(long, group = "destination")]
        cookie: Option<String>,
        #[arg(long, group = "destination")]
        local_storage: Option<String>,
        #[arg(long, group = "destination")]
        header: Option<String>,
        #[arg(long, requires = "selector")]
        submit: bool,
        #[arg(long, requires = "selector")]
        mask_after: bool,
    },
    /// 等待人工完成登录。成功地址支持同源路径和末尾通配符 *。
    WaitLogin {
        #[arg(long)]
        cdp: String,
        #[arg(long)]
        success_url: String,
        #[arg(long, default_value = "default")]
        journey: String,
        #[arg(long, default_value_t = 120)]
        timeout: u64,
    },
    /// 原地脱敏 uat-report/active/ 下的 UTF-8 报告。
    Redact { file: PathBuf },
    /// 复查并原子归档当前旅程。
    Archive {
        #[arg(long)]
        journey: Option<String>,
        #[arg(long)]
        keyword: String,
    },
}

fn tty() -> Result<()> {
    if !io::stdin().is_terminal() || !io::stderr().is_terminal() {
        return Err(Code::ErrTtyRequired.into());
    }
    Ok(())
}

fn hidden(label: &str) -> Result<Zeroizing<String>> {
    tty()?;
    let mut err = io::stderr().lock();
    write!(err, "{label} > ")?;
    err.flush()?;
    drop(err);
    let value = Zeroizing::new(rpassword::read_password().map_err(|_| Code::ErrManualRequired)?);
    if value.is_empty() {
        return Err(Code::ErrSecretFormat.into());
    }
    Ok(value)
}

fn source_command(e: &Engine, cwd: &Path, op: Source) -> Result<Value> {
    match op {
        Source::Add {
            id,
            url,
            auth,
            pin,
            public,
            private,
            read_only,
        } => {
            let auth = auth.map(|v| match v {
                Auth::None => source::Auth::None,
                Auth::Git => source::Auth::Git,
                Auth::Ssh => source::Auth::Ssh,
                Auth::Pat => source::Auth::Pat,
            });
            let url = if url.starts_with("git@") || url.contains("://") {
                url
            } else {
                cwd.join(url).to_string_lossy().into_owned()
            };
            let mut s = source::Source::new(id, url, auth, pin)?;
            if s.kind == source::Kind::Local {
                if public {
                    s.visibility = source::Visibility::Public;
                }
            } else if public || private {
                return Err(Code::ErrArguments.into());
            }
            s.writable = !read_only;
            let token = (s.auth_mode == source::Auth::Pat)
                .then(|| hidden("PAT"))
                .transpose()?;
            Ok(json!(e.source_add(s, token)?))
        }
        Source::List => {
            let c = e.config()?;
            Ok(json!({"sources":c.sources,"active_source":c.active_source}))
        }
        Source::Test { id } => Ok(json!(e.source_test(id.as_deref())?)),
        Source::Sync { id } => Ok(json!(e.source_sync(id.as_deref())?)),
        Source::Use { id } => {
            e.source_use(&id)?;
            Ok(json!({"active_source":id}))
        }
        Source::Remove { id } => {
            e.source_remove(&id)?;
            Ok(json!({"removed":id}))
        }
    }
}

fn project_command(e: &Engine, cwd: &Path, op: Project) -> Result<Value> {
    let resolve = |path: Option<PathBuf>| path.map_or_else(|| cwd.to_owned(), |p| cwd.join(p));
    match op {
        Project::Init {
            path,
            stage,
            local_only,
            guest,
            existing,
            public,
            with_openspec,
            version_ssot,
            source,
        } => {
            let mode = if guest {
                project::Mode::Guest
            } else if local_only {
                project::Mode::LocalOnly
            } else if existing {
                project::Mode::Existing
            } else {
                project::Mode::New
            };
            let stage = match stage {
                Stage::Prototype => project::Stage::Prototype,
                Stage::Mvp => project::Stage::Mvp,
                Stage::Production => project::Stage::Production,
            };
            e.project_init(
                &resolve(path),
                project::Init {
                    mode,
                    stage,
                    version_ssot,
                    with_openspec,
                    public,
                    source,
                },
            )
        }
        Project::Status { path } => e.project_status(&resolve(path), false),
        Project::Diff { path } => e.project_status(&resolve(path), true),
        Project::Upgrade { path } => e.project_upgrade(&resolve(path)),
        Project::Eject { path } => e.project_eject(&resolve(path)),
        Project::List => Ok(json!(e.projects()?)),
    }
}

fn approved(input: &str) -> bool {
    let input = input.trim();
    input.eq_ignore_ascii_case("y") || input.eq_ignore_ascii_case("yes")
}

fn uat_command(e: &Engine, cwd: &Path, op: Uat) -> Result<Value> {
    match op {
        Uat::Init { journey } => e.uat_init(cwd, journey.as_deref()),
        Uat::Request { key, desc, kind } => {
            e.uat_request(
                cwd,
                &key,
                uat::Request {
                    desc,
                    kind: kind.into(),
                },
            )?;
            Ok(json!({"key":key}))
        }
        Uat::Status => {
            let keys = e.uat_status(cwd).map_err(|mut err| {
                if err.params.get("keys").is_none() {
                    err.params["keys"] = json!([]);
                }
                err
            })?;
            let missing = keys.iter().any(|s| s.status == uat::Readiness::Missing);
            let corrupt = keys.iter().any(|s| s.status == uat::Readiness::Corrupt);
            let report = json!({"keys":keys});
            if corrupt {
                return Err(Code::ErrVaultIntegrity.with(report));
            }
            if missing {
                return Err(Code::SecretMissing.with(report));
            }
            Ok(report)
        }
        Uat::Edit {
            key,
            desc,
            kind,
            origin,
            cdp,
            journey,
        } => {
            if let Some(key) = key.as_deref() {
                uat::check_key(key)?;
            }
            tty()?;
            let fields = e.uat_status(cwd)?;
            if let Some(ref url) = origin {
                if url.chars().any(char::is_control) || url.contains(['@', '?', '#']) {
                    return Err(Code::ErrOrigin.into());
                }
                let mut err = io::stderr().lock();
                write!(err, "Authorize isolated UAT for {url} [yes/no] > ")?;
                err.flush()?;
                let mut confirm = String::new();
                io::stdin().read_line(&mut confirm)?;
                if !approved(&confirm) {
                    return Err(Code::ErrManualRequired.into());
                }
            }
            if let Some(key) = key {
                let field =
                    if desc.is_some() || kind.is_some() || !fields.iter().any(|s| s.key == key) {
                        Some(uat::Request {
                            desc: desc.unwrap_or_else(|| key.clone()),
                            kind: kind.unwrap_or(Field::Password).into(),
                        })
                    } else {
                        None
                    };
                e.uat_edit(cwd, &key, field, hidden(&key)?, origin.as_deref())?;
            } else {
                for field in fields
                    .into_iter()
                    .filter(|f| f.status != uat::Readiness::Ready)
                {
                    e.uat_edit(
                        cwd,
                        &field.key,
                        None,
                        hidden(&field.key)?,
                        origin.as_deref(),
                    )?;
                }
            }
            if let (Some(url), Some(cdp)) = (origin, cdp) {
                e.uat_authorize(cwd, &journey, &cdp, &url)?;
            }
            Ok(json!({"status":"ready"}))
        }
        Uat::Inject {
            cdp,
            key,
            restore_storage,
            journey,
            selector,
            cookie,
            local_storage,
            header,
            submit,
            mask_after,
        } => {
            use uat::Destination::*;
            if restore_storage {
                return e.uat_restore_storage(cwd, &journey, &cdp);
            }
            let destination = selector
                .as_deref()
                .map(Field)
                .or_else(|| cookie.as_deref().map(Cookie))
                .or_else(|| local_storage.as_deref().map(LocalStorage))
                .or_else(|| header.as_deref().map(Header))
                .ok_or(Code::ErrArguments)?;
            e.uat_inject(
                cwd,
                uat::Injection {
                    journey: &journey,
                    cdp: &cdp,
                    key: key.as_deref().ok_or(Code::ErrArguments)?,
                    destination,
                    submit,
                    mask_after,
                },
            )
        }
        Uat::WaitLogin {
            cdp,
            success_url,
            journey,
            timeout,
        } => {
            tty()?;
            e.uat_wait_login(
                cwd,
                &journey,
                &cdp,
                &success_url,
                Duration::from_secs(timeout),
            )
        }
        Uat::Redact { file } => e.uat_redact(cwd, &file),
        Uat::Archive { journey, keyword } => e.uat_archive(cwd, journey.as_deref(), &keyword),
    }
}

fn execute(cli: Cli) -> Result<Value> {
    let home = std::env::home_dir().ok_or(Code::ErrConfig)?;
    let e = Engine::new(home);
    let cwd = std::path::absolute(cli.cwd)?;
    match cli.command {
        Command::Source(op) => source_command(&e, &cwd, op),
        Command::Global(op) => match op {
            Global::Sync {
                host,
                copy_global,
                replace_global,
            } => e.global_sync(&host, copy_global, replace_global),
            Global::Status { host, copy_global } => e.global_status(&host, copy_global),
            Global::Rollback { host, backup } => e.global_rollback(&host, backup.as_deref()),
        },
        Command::Project(op) => project_command(&e, &cwd, op),
        Command::Uat(op) => uat_command(&e, &cwd, op),
        Command::Doctor => e.doctor(&cwd),
        Command::Preflight => e.preflight(&cwd),
        Command::Flywheel {
            export,
            apply,
            checkout,
        } => e.flywheel(flywheel::Options {
            export: export.map(|p| cwd.join(p)),
            apply,
            checkout: checkout.map(|p| cwd.join(p)),
        }),
    }
}

fn status(e: &Error) -> u8 {
    use Code::*;
    match e.code {
        SecretMissing | ErrManualRequired | ErrTtyRequired | ErrKeyring => 2,
        ErrConflict | ErrAmbiguousSlot | ErrDriftConflict | ErrSourceInUse | ErrActiveJourney => 3,
        ErrUatNotGitignored | ErrUatTracked | ErrUnsafePath | ErrSecretInput
        | ErrVaultIntegrity | ErrReadOnly | ErrPreflight | ErrOrigin | ErrRedaction
        | ErrSecretFormat | ErrBudget => 4,
        _ => 1,
    }
}

fn event(command: &Command) -> (&'static str, bool) {
    match command {
        Command::Source(v) => ("source", !matches!(v, Source::List | Source::Test { .. })),
        Command::Global(v) => ("global", !matches!(v, Global::Status { .. })),
        Command::Project(v) => (
            "project",
            matches!(
                v,
                Project::Init { guest: false, .. }
                    | Project::Upgrade { .. }
                    | Project::Eject { .. }
            ),
        ),
        Command::Uat(v) => ("uat", !matches!(v, Uat::Status)),
        Command::Doctor => ("doctor", false),
        Command::Preflight => ("preflight", false),
        Command::Flywheel { apply, export, .. } => {
            ("flywheel", apply.is_some() || export.is_some())
        }
    }
}

fn emit(mut result: Result<Value>, compact: bool) -> ExitCode {
    let (data, exit) = match &mut result {
        Ok(v) => {
            v["ok"] = json!(true);
            (v.take(), 0)
        }
        Err(e) => {
            let mut data = json!({"ok":false,"code":e.code,"params":e.params});
            // Status consumers can always read `keys`. Retain params.keys for
            // existing clients that dispatch on the error envelope.
            if let Some(keys) = e.params.get("keys") {
                data["keys"] = keys.clone();
            }
            (data, status(e))
        }
    };
    let mut output = io::stdout().lock();
    let payload = if compact {
        serde_json::to_string(&data)
    } else {
        serde_json::to_string_pretty(&data)
    };
    if payload.is_err() || writeln!(output, "{}", payload.unwrap_or_default()).is_err() {
        return ExitCode::FAILURE;
    }
    ExitCode::from(exit)
}

fn main() -> ExitCode {
    let compact = std::env::args_os().any(|v| v == "--json");
    #[cfg(not(debug_assertions))]
    std::panic::set_hook(Box::new(|_| {}));
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(e) if matches!(e.kind(), ErrorKind::DisplayHelp | ErrorKind::DisplayVersion) => {
            if compact {
                return emit(Ok(json!({"help":e.to_string()})), true);
            }
            let _ = e.print();
            return ExitCode::SUCCESS;
        }
        Err(_) => return emit(Err(Code::ErrArguments.into()), compact),
    };
    let diagnostics = cli.diagnostics;
    let (op, mutation) = event(&cli.command);
    let start = Instant::now();
    let result =
        std::panic::catch_unwind(|| execute(cli)).unwrap_or_else(|_| Err(Code::ErrIo.into()));
    if diagnostics {
        let duration = start.elapsed().as_millis();
        let now = chrono::Utc::now();
        let trace = format!("{}-{}", std::process::id(), now.timestamp_micros());
        let record = |channel: &str, level: &str, action: &str| {
            let line = json!({"time":now.to_rfc3339(),"channel":channel,"event":action,"level":level,
                "operation":op,"result":result.as_ref().err().map(|e|e.code),"duration_ms":duration,
                "trace_id":trace,"request_id":trace});
            let _ = writeln!(io::stderr().lock(), "{line}");
        };
        if result.is_ok() && mutation {
            record("business", "info", "change.completed");
        }
        if result.is_err() {
            record("system", "error", "command.failed");
        } else if duration > 2000 {
            record("system", "warn", "command.slow");
        }
    }
    emit(result, compact)
}

#[cfg(test)]
mod tests {
    #[test]
    fn consent_requires_an_explicit_affirmative() {
        for answer in ["y", "Y\r\n", " YES ", "yEs"] {
            assert!(super::approved(answer));
        }
        for answer in ["", "n", "yes please", "yeah", "1"] {
            assert!(!super::approved(answer));
        }
    }
}
