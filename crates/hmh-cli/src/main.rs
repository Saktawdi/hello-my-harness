#![forbid(unsafe_code)]
use clap::{Parser, Subcommand, ValueEnum, error::ErrorKind};
use hmh_core::{Code, Engine, Result, flywheel, project, source, uat, update};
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
    /// 检查或更新当前 hmh，替换前强制验证发布签名和 SHA256SUMS。
    SelfUpdate(SelfUpdate),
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
    /// 核算指令链，检查缓存盘、宿主 MCP 配置和运行期规则遮蔽。
    Doctor,
    /// 扫描 Git 索引和已跟踪文件的工作树内容。
    Preflight,
    /// 解释错误码、退出码和排查建议。
    Explain { code: String },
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
        /// Restrict the batch to a candidate ID from the preview. Repeat for multiple IDs.
        #[arg(long, value_name = "ID")]
        selected: Option<Vec<String>>,
    },
}

#[derive(clap::Args)]
struct SelfUpdate {
    /// 只查询版本和下载信息，不写入磁盘。
    #[arg(long)]
    check: bool,
    /// 指定发行版本，允许重装或降级。
    #[arg(long, value_name = "vX.Y.Z")]
    version: Option<String>,
    /// 跳过交互确认。非交互终端执行更新时必需。
    #[arg(long)]
    yes: bool,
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
        /// 只读预览每项操作，不写入文件、备份或软链。
        #[arg(long)]
        dry_run: bool,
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

#[derive(Clone, Copy, ValueEnum)]
enum ProjectMode {
    New,
    Existing,
    LocalOnly,
    Guest,
}

#[derive(Subcommand)]
enum Project {
    /// 仅更新注册表元数据；受管文档仍经 upgrade 更新。
    Update {
        path: Option<PathBuf>,
        #[arg(long)]
        stage: Option<Stage>,
        #[arg(long)]
        mode: Option<ProjectMode>,
        #[arg(long, conflicts_with = "clear_version_ssot")]
        version_ssot: Option<String>,
        #[arg(long)]
        clear_version_ssot: bool,
    },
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
    /// 查看接入状态、指令链字节数和预算等级。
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
    /// 自动解析至 Git 工作树根；仓库须直接忽略 uat-report/。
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
        #[arg(long)]
        origin: Option<String>,
    },
    /// 人工确认后变更类型或来源，不重新输入或显示已存明文。
    KeyUpdate {
        #[arg(long)]
        key: String,
        #[arg(long = "type")]
        kind: Option<Field>,
        #[arg(long, conflicts_with = "clear_origin")]
        origin: Option<String>,
        #[arg(long)]
        clear_origin: bool,
    },
    /// 隐藏录入口令并生成加密备份，文件不得已存在。
    Export { file: PathBuf },
    /// 隐藏录入口令并恢复加密备份；覆盖同名 Key 须显式确认。
    Import {
        file: PathBuf,
        #[arg(long)]
        replace: bool,
    },
    /// 站点授权提案、人工审批、生效列表和历史。
    #[command(subcommand)]
    Authorization(AuthorizationCommand),
    /// 只报告各键状态和用途。缺项返回 2，损坏返回 4。
    Status,
    /// 隐藏输入。用 --origin 和 --cdp 为指定旅程授权隔离测试页。
    #[command(
        after_help = "所有 UAT 调用均应传 Git 根目录 --cwd。先 init --journey <名称>，再由用户 edit 录入缺项。已有值改类型或来源用 key-update，免重输明文；站点审批用 authorization approve。"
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

#[derive(Subcommand)]
enum AuthorizationCommand {
    Request {
        #[arg(long, default_value = "default")]
        journey: String,
        #[arg(long)]
        origin: String,
        #[arg(long)]
        cdp: String,
    },
    List {
        #[arg(long)]
        journey: Option<String>,
        #[arg(long, conflicts_with = "active")]
        pending: bool,
        #[arg(long)]
        active: bool,
    },
    Approve {
        id: String,
        #[arg(long)]
        start_url: Option<String>,
    },
    Revoke {
        #[arg(long, required_unless_present = "journey", conflicts_with = "journey")]
        id: Option<String>,
        #[arg(long)]
        journey: Option<String>,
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
        Project::Update {
            path,
            stage,
            mode,
            version_ssot,
            clear_version_ssot,
        } => {
            let stage = stage.map(|s| match s {
                Stage::Prototype => project::Stage::Prototype,
                Stage::Mvp => project::Stage::Mvp,
                Stage::Production => project::Stage::Production,
            });
            let mode = mode.map(|m| match m {
                ProjectMode::New => project::Mode::New,
                ProjectMode::Existing => project::Mode::Existing,
                ProjectMode::LocalOnly => project::Mode::LocalOnly,
                ProjectMode::Guest => project::Mode::Guest,
            });
            Ok(
                json!({"project":e.project_update(&resolve(path), project::Update { stage, mode, version_ssot, clear_version_ssot, expected: None })?}),
            )
        }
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

fn confirm_action(message: &str) -> Result<()> {
    tty()?;
    let mut err = io::stderr().lock();
    write!(err, "{message} [yes/no] > ")?;
    err.flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    if !approved(&answer) {
        return Err(Code::ErrManualRequired.into());
    }
    Ok(())
}

fn authorization_command(e: &Engine, cwd: &Path, op: AuthorizationCommand) -> Result<Value> {
    match op {
        AuthorizationCommand::Request {
            journey,
            origin,
            cdp,
        } => Ok(json!({"request":e.uat_authorization_request(cwd, &journey, &origin, &cdp)?})),
        AuthorizationCommand::List {
            journey,
            pending,
            active,
        } => {
            let items: Vec<_> = e
                .uat_authorizations(cwd, journey.as_deref())?
                .into_iter()
                .filter(|item| {
                    (!pending || item.state == uat::AuthorizationState::Pending)
                        && (!active || item.state == uat::AuthorizationState::Approved)
                })
                .collect();
            Ok(json!({"authorizations":items}))
        }
        AuthorizationCommand::Approve { id, start_url } => {
            tty()?;
            let item = e
                .uat_authorizations(cwd, None)?
                .into_iter()
                .find(|item| item.id == id)
                .ok_or(Code::ErrArguments)?;
            confirm_action(&format!(
                "Approve isolated UAT {}",
                json!({"journey":item.journey,"origin":item.origin,"cdp":item.cdp})
            ))?;
            Ok(
                json!({"authorization":e.uat_authorization_approve(cwd, &item, start_url.as_deref())?}),
            )
        }
        AuthorizationCommand::Revoke { id, journey } => Ok(
            json!({"revoked":e.uat_authorization_revoke(cwd, id.as_deref(), journey.as_deref())?}),
        ),
    }
}

fn self_update_command(args: SelfUpdate, exe: &Path, origin: Option<&str>) -> Result<Value> {
    let release =
        update::check_self_update(env!("CARGO_PKG_VERSION"), args.version.as_deref(), origin)?;
    if args.check {
        return Ok(serde_json::to_value(release)?);
    }
    if !release.update_available && args.version.is_none() {
        return Ok(
            json!({"status":"up_to_date", "current":release.current, "latest":release.latest}),
        );
    }
    if !args.yes {
        tty().map_err(|_| {
            Code::ErrTtyRequired.with(json!({
                "hint":"请加 --yes 或在交互终端执行 hmh self-update"
            }))
        })?;
        let mut err = io::stderr().lock();
        write!(
            err,
            "hmh {} -> {}  {:?}  [y/N] ",
            release.current, release.latest, exe
        )?;
        err.flush()?;
        let mut answer = String::new();
        io::stdin().read_line(&mut answer)?;
        if !approved(&answer) {
            return Err(Code::ErrManualRequired.into());
        }
    }
    update::apply_self_update(&release, exe)?;
    Ok(json!({"status":"updated", "current":release.current, "latest":release.latest}))
}

fn uat_command(e: &Engine, cwd: &Path, op: Uat) -> Result<Value> {
    // Reject invalid endpoints before a prompt or a credential edit.
    match &op {
        Uat::Edit { cdp: Some(cdp), .. } | Uat::WaitLogin { cdp, .. } | Uat::Inject { cdp, .. } => {
            uat::validate_cdp_endpoint(cdp)?;
        }
        _ => (),
    }
    let root = uat::repository_root(cwd).map_err(|mut error| {
        if matches!(&op, Uat::Status) {
            error.params["keys"] = json!([]);
        }
        error
    })?;
    let cwd = root.as_path();
    match op {
        Uat::KeyUpdate {
            key,
            kind,
            origin,
            clear_origin,
        } => {
            uat::check_key(&key)?;
            let origin = origin.as_deref().map(uat::normalize_origin).transpose()?;
            let kind: Option<uat::Kind> = kind.map(Into::into);
            confirm_action(&format!(
                "Update stored key metadata {}",
                json!({"key":key,"type":kind,"origin":origin,"clear_origin":clear_origin})
            ))?;
            e.uat_key_update(
                cwd,
                &key,
                uat::KeyUpdate {
                    kind,
                    origin,
                    clear_origin,
                },
            )?;
            Ok(json!({"key":key,"status":"ready"}))
        }
        Uat::Export { file } => {
            let password = hidden("Backup passphrase (12+ bytes)")?;
            if *password != *hidden("Repeat backup passphrase")? {
                return Err(Code::ErrSecretFormat.into());
            }
            e.uat_export(cwd, &cwd.join(file), password)
        }
        Uat::Import { file, replace } => {
            confirm_action(if replace {
                "Import backup and replace conflicting keys in this repository"
            } else {
                "Import backup into this repository"
            })?;
            e.uat_import(cwd, &cwd.join(file), hidden("Backup passphrase")?, replace)
        }
        Uat::Authorization(op) => authorization_command(e, cwd, op),
        Uat::Init { journey } => e.uat_init(cwd, journey.as_deref()),
        Uat::Request {
            key,
            desc,
            kind,
            origin,
        } => {
            e.uat_request(
                cwd,
                &key,
                uat::Request {
                    desc,
                    kind: kind.into(),
                    origin,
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
            let missing = keys.iter().any(|s| s.status != uat::Readiness::Ready);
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
                            origin: origin.clone(),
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

fn explanation(code: Code) -> (&'static str, &'static [&'static str]) {
    use Code::*;
    match code {
        ErrIo => (
            "本地文件或系统 I/O 操作失败。",
            &["检查目标路径、权限和磁盘空间。"],
        ),
        ErrConfig => (
            "配置或结构化数据无效。",
            &["检查配置文件格式。", "核对配置字段类型和来源。"],
        ),
        ErrArguments => ("命令参数不符合当前命令契约。", &["运行对应命令的 --help。"]),
        ErrGit => (
            "Git 操作失败。",
            &[
                "确认当前目录是可访问的 Git 工作树。",
                "检查 Git 是否可执行。",
            ],
        ),
        ErrNetwork => (
            "网络请求失败。",
            &["检查网络、代理和远端地址。", "稍后重试。"],
        ),
        ErrPublicPat => (
            "公开源禁止使用 PAT。",
            &["移除 --auth pat。", "私有源再配置合适的认证方式。"],
        ),
        ErrTimeout => (
            "操作超时。",
            &["检查本地服务是否响应。", "缩小操作范围后重试。"],
        ),
        ErrKeyring => (
            "系统密钥环不可用或缺少条目。",
            &["检查系统密钥环服务。", "在交互终端重新录入凭据。"],
        ),
        ErrNotRepository => (
            "目标目录不是受支持的仓库。",
            &["切换到 Git 工作树或指定正确路径。"],
        ),
        ErrSourceInvalid => ("母库源内容或元数据无效。", &["检查源目录结构和版本标记。"]),
        ErrSourceMissing => (
            "请求的母库源不存在。",
            &["运行 hmh source list。", "检查源 ID 拼写。"],
        ),
        ErrSourceRef => (
            "母库源的固定引用不匹配。",
            &["同步到指定提交或标签。", "检查源的 --ref 设置。"],
        ),
        ErrHostUnknown => (
            "宿主 ID 未知。",
            &["使用 codex、claude、antigravity 或已注册的自定义 ID。"],
        ),
        ErrBackupMissing => (
            "请求的回滚备份不存在。",
            &[
                "用 hmh global status --host <HOST> 核对 backup。",
                "确认备份文件名。",
            ],
        ),
        ErrProjectMissing => (
            "项目尚未登记或找不到。",
            &["运行 hmh project list。", "核对 --cwd 指定的项目目录。"],
        ),
        ErrMcpInvalid => (
            "宿主 MCP 配置格式无效。",
            &[
                "检查 JSON 或 TOML 语法。",
                "确认 mcpServers 或 mcp_servers 是对象。",
            ],
        ),
        ErrManualRequired => (
            "需要人工确认或手工处理。",
            &["阅读回执中的 reason 和 hint。", "在交互终端重试。"],
        ),
        SecretMissing => (
            "验收凭据缺失。",
            &[
                "运行 hmh uat status 查看缺项。",
                "在本地终端运行 hmh uat edit。",
            ],
        ),
        ErrTtyRequired => (
            "当前操作需要交互终端。",
            &["在 TTY 中运行。", "非交互自更新请核对目标后加 --yes。"],
        ),
        ErrConflict => (
            "目标内容与预期状态冲突。",
            &[
                "先用 hmh global status 或 hmh project diff 核对差异。",
                "保留原文件，确认差异后再操作。",
            ],
        ),
        ErrAmbiguousSlot => (
            "项目文档槽位存在歧义。",
            &["检查同一槽位的多份文档。", "按提示保留唯一来源。"],
        ),
        ErrDriftConflict => (
            "文件在检查后被其他程序修改。",
            &["重新查看当前文件。", "确认变化后再次执行。"],
        ),
        ErrSourceInUse => ("源仍被项目或配置引用。", &["先移除引用或切换活动源。"]),
        ErrUnsafePath => (
            "路径安全检查拦截了操作。",
            &["检查软链、重解析点和路径边界。", "只使用受信目录。"],
        ),
        ErrChecksum => (
            "发行文件未通过 SHA-256 校验。",
            &[
                "核对同版 SHA256SUMS 中唯一匹配的原始文件名。",
                "从官方发行页重新下载，校验通过前不要运行。",
            ],
        ),
        ErrSignature => (
            "发布签名缺失、无效或没有内嵌受信公钥。",
            &[
                "查看 params.reason。",
                "使用已固定发布公钥的受信构建；签名失败时禁止自动替换。",
            ],
        ),
        ErrUatNotGitignored => (
            "UAT 报告目录未被 Git 忽略。",
            &["在仓库 .gitignore 中加入 /uat-report/。"],
        ),
        ErrUatTracked => (
            "UAT 报告目录已被 Git 跟踪。",
            &["用 git ls-files -- uat-report 检查已跟踪文件。"],
        ),
        ErrVaultIntegrity => (
            "本地 UAT 凭据库完整性校验失败。",
            &["停止分享相关文件。", "检查密钥环和仓库隔离状态。"],
        ),
        ErrSecretInput => (
            "输入包含不允许的凭据或敏感内容。",
            &["移除明文凭据。", "只在本地 TTY 的隐藏输入中录入密钥。"],
        ),
        ErrPreflight => (
            "预检发现敏感内容或其他安全问题。",
            &[
                "查看 params.issues 中的脱敏摘要。",
                "清理后重新运行 preflight。",
            ],
        ),
        ErrRedaction => (
            "脱敏失败或仍检测到敏感内容。",
            &["不要分享或归档该文件。", "在受信端重新脱敏并复核。"],
        ),
        ErrOrigin => (
            "来源或浏览器端点不在允许的安全边界内。",
            &[
                "使用 HTTPS 来源。",
                "CDP 仅允许 127.0.0.1、[::1] 或 localhost。",
            ],
        ),
        ErrCdp => (
            "浏览器 CDP 通信失败。",
            &["确认隔离浏览器已监听端点。", "检查端口和授权旅程是否一致。"],
        ),
        ErrReadOnly => (
            "当前操作需要可写的私有工作树。",
            &["换用可写 checkout。", "只读模式下使用预览或导出。"],
        ),
        ErrBudget => (
            "指令预算或资源上限被触发。",
            &["缩短指令链。", "检查 doctor 输出中的预算明细。"],
        ),
        ErrSecretFormat => ("凭据字段格式不符合安全约束。", &["检查键名、类型和长度。"]),
        ErrActiveJourney => (
            "仍有活动的 UAT 旅程阻止当前操作。",
            &["检查 params.journeys，完成并归档当前旅程。"],
        ),
        ErrUnsupported => ("当前平台或架构不受支持。", &["使用受支持的平台发行文件。"]),
    }
}

fn explain_command(input: &str) -> Result<Value> {
    let code: Code = serde_json::from_value(json!(input.trim().to_ascii_uppercase()))
        .map_err(|_| Code::ErrArguments)?;
    let (meaning, suggestions) = explanation(code);
    Ok(json!({
        "code": code,
        "meaning": meaning,
        "exit_code": status(code),
        "suggestions": suggestions
    }))
}

fn execute(cli: Cli, update_origin: Option<&str>) -> Result<Value> {
    let home = std::env::home_dir().ok_or(Code::ErrConfig)?;
    let e = Engine::new(home);
    let cwd = std::path::absolute(cli.cwd)?;
    match cli.command {
        Command::SelfUpdate(args) => {
            self_update_command(args, &std::env::current_exe()?, update_origin)
        }
        Command::Source(op) => source_command(&e, &cwd, op),
        Command::Global(op) => match op {
            Global::Sync {
                host,
                copy_global,
                replace_global,
                dry_run,
            } => {
                if dry_run {
                    e.global_sync_dry_run(&host, copy_global, replace_global)
                } else {
                    e.global_sync(&host, copy_global, replace_global)
                }
            }
            Global::Status { host, copy_global } => e.global_status(&host, copy_global),
            Global::Rollback { host, backup } => e.global_rollback(&host, backup.as_deref()),
        },
        Command::Project(op) => project_command(&e, &cwd, op),
        Command::Uat(op) => uat_command(&e, &cwd, op),
        Command::Doctor => e.doctor(&cwd),
        Command::Preflight => e.preflight(&cwd),
        Command::Explain { code } => explain_command(&code),
        Command::Flywheel {
            export,
            apply,
            checkout,
            selected,
        } => e.flywheel(flywheel::Options {
            export: export.map(|p| cwd.join(p)),
            apply,
            checkout: checkout.map(|p| cwd.join(p)),
            selected,
        }),
    }
}

fn status(code: Code) -> u8 {
    use Code::*;
    match code {
        SecretMissing | ErrManualRequired | ErrTtyRequired | ErrKeyring => 2,
        ErrConflict | ErrAmbiguousSlot | ErrDriftConflict | ErrSourceInUse | ErrActiveJourney => 3,
        ErrUatNotGitignored | ErrUatTracked | ErrUnsafePath | ErrSecretInput
        | ErrVaultIntegrity | ErrReadOnly | ErrPreflight | ErrOrigin | ErrRedaction
        | ErrSecretFormat | ErrBudget | ErrChecksum | ErrSignature => 4,
        _ => 1,
    }
}

fn event(command: &Command) -> (&'static str, bool) {
    match command {
        Command::SelfUpdate(args) => ("self-update", !args.check),
        Command::Source(v) => ("source", !matches!(v, Source::List | Source::Test { .. })),
        Command::Global(v) => (
            "global",
            matches!(
                v,
                Global::Sync { dry_run: false, .. } | Global::Rollback { .. }
            ),
        ),
        Command::Project(v) => (
            "project",
            matches!(
                v,
                Project::Init { guest: false, .. }
                    | Project::Update { .. }
                    | Project::Upgrade { .. }
                    | Project::Eject { .. }
            ),
        ),
        Command::Uat(v) => (
            "uat",
            !matches!(
                v,
                Uat::Status | Uat::Authorization(AuthorizationCommand::List { .. })
            ),
        ),
        Command::Doctor => ("doctor", false),
        Command::Preflight => ("preflight", false),
        Command::Explain { .. } => ("explain", false),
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
            (data, status(e.code))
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

pub(crate) fn main() -> ExitCode {
    run(None)
}

pub(crate) fn run(update_origin: Option<&str>) -> ExitCode {
    #[cfg(windows)]
    if !std::env::args_os()
        .any(|v| v == "--check" || v == "--dry-run" || v == "doctor" || v == "explain")
        && let Ok(exe) = std::env::current_exe()
    {
        update::cleanup_old_binary(&exe);
    }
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
    let result = std::panic::catch_unwind(|| execute(cli, update_origin))
        .unwrap_or_else(|_| Err(Code::ErrIo.into()));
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
        if mutation
            && let Ok(data) = &result
            && data["status"] != "up_to_date"
        {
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
    fn every_error_code_has_a_complete_explanation_and_its_real_exit_code() {
        for &code in super::Code::ALL {
            let name = super::json!(code);
            let response =
                super::explain_command(&name.as_str().unwrap().to_ascii_lowercase()).unwrap();
            assert_eq!(response["code"], name);
            assert_eq!(response["exit_code"], super::status(code));
            assert!(!response["meaning"].as_str().unwrap().is_empty());
            let tips = response["suggestions"].as_array().unwrap();
            assert!((1..=2).contains(&tips.len()));
            assert!(tips.iter().all(|v| !v.as_str().unwrap().is_empty()));
        }
    }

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
