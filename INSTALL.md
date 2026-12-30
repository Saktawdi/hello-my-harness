# 安装 hello-my-harness

把[公开仓库](https://github.com/Saktawdi/hello-my-harness)或本页链接连同下面这句话交给有本地文件权限的 Codex、Claude Code / Desktop 或 Antigravity。

> 请按仓库根目录的 INSTALL.md 为当前宿主安装 hello-my-harness。先核对来源、用户目录和已有配置，采用路线 A。只装个人规则和六个显式技能，保留冲突并列出差异。不要改当前业务仓库。完成后核验安装位置，说明生效方式与回退方法。

## 获取 CLI

仅用 Bash 安装规则和技能时可以跳过本节。使用 [CLI 同步](#使用-cli-管理宿主)或[验收助手](#验收助手契约)时，从 [GitHub Releases](https://github.com/Saktawdi/hello-my-harness/releases/latest) 下载对应平台的单文件和同一版的 `SHA256SUMS`。对照[文件名与安装位置](./README.md#1-获取-hmh)，先按原文件名核对 SHA-256，再改名安装。远程规范源需要 Git，使用加密凭据库需要可用的系统密钥环。

也可用 **Rust 1.89+** 在已核实的仓库根目录构建。

```bash
cargo build --release --locked -p hmh-cli
```

从 `target/release/` 取出构建产物。Unix 安装到 `~/.hello-my-harness/bin/hmh` 并赋予用户执行权限，Windows 安装到 `%USERPROFILE%\.hello-my-harness\bin\hmh.exe`。下文 `hmh` 代表核实过的固定绝对路径。运行 `hmh --version` 和 `hmh --help` 检查版本与命令。

## 给安装 Agent 的步骤

1. 核对仓库、分支或提交。优先复用可信的本地副本，检查工作区差异。新装默认使用 `https://github.com/Saktawdi/hello-my-harness`，用户指定其他来源时先核实地址。将母库放在业务项目之外的长期目录。地址、宿主或覆盖范围无法确定时先对齐。不要直接执行远端脚本。
2. 进入母库根，读 [README](README.md)、[全局约定](global/AGENTS.global.md) 和 [脚本](scripts/bootstrap.sh)。确认 Git、Bash、`HOME` 与实际宿主目录。Windows 用 Git Bash，核对 `HOME` 与 `%USERPROFILE%` 指向同一用户。路径有空格请加引号。
3. 对照下表检查已有普通文件、目录、软链及其目标。按用户选择执行一条安装路线。只安装指定宿主。未要求项目初始化时，**不传 `--target`**。
4. 逐项核对 `keep`、`link`、`copy` 和 `backup` 输出。检查规则内容或链接目标、六个 `SKILL.md` 及其引用。新开本地代码会话核实实际加载的规则和可点名的技能。报告已装、跳过、备份和未验证项。无宿主访问权限时只报告文件检查结果。

```bash
# 仅在需要新副本时执行。使用自己的分支仓库时，先取消下一行的注释并替换地址。
# export REPO_URL="https://github.com/YOUR-ACCOUNT/hello-my-harness.git"
git clone -- "${REPO_URL:-https://github.com/Saktawdi/hello-my-harness.git}" "$HOME/.hello-my-harness/repo" &&
  cd "$HOME/.hello-my-harness/repo" &&
  bash -n scripts/bootstrap.sh &&
  bash scripts/bootstrap.sh --help
```

## 脚本参数速查

在母库根目录执行 `bash scripts/bootstrap.sh` 时按下表选择参数。脚本只读写本地文件，不联网、不安装依赖、不初始化 Git、不提交或推送。上面的克隆和下载是独立的准备步骤。

| 用途 | 参数 | 约束 |
| --- | --- | --- |
| 查看帮助 | `-h`、`--help` | 显示用法并退出 |
| 全局安装 | `--link` 或 `--copy-global` | 选择软链或副本。只装个人规则和技能时省略 `--target` |
| 选择宿主 | `--host <宿主>` | `codex`（默认）、`claude`、`antigravity`，需搭配全局安装 |
| 备份替换 | `--replace-global` | 需搭配全局安装，详见[全局冲突处理](#全局冲突处理) |
| 初始化项目 | `--target <目录>`、`--stage <档位>` | 指定项目根。档位可选 `prototype`（默认）、`mvp`、`production` |
| 规格预设 | `--with-openspec` | 要求 `--target`，仅在缺少规格时写入 |
| 查看候选 | `--force` | 要求 `--target`。有差异时保留原文件，另写 `.harness-new` |
| 公开或本地 | `--public` 或 `--local-only` | 要求 `--target` 为已有 Git 工作树根。两者互斥，后者不能与全局安装或 `--force` 合用 |
| 初始化验收 | `--target <目录> --init-uat <旅程>` | 只搭配已有目标目录。旅程名由小写字母、数字和分隔用的单个连字符组成 |

## 宿主投影

| `--host` | 个人常驻规则 | 六个技能分别放入 |
| --- | --- | --- |
| `codex`（默认） | `~/.codex/AGENTS.md` | `~/.agents/skills/` |
| `claude`（Claude Code 与 Desktop 的本地代码会话） | `~/.claude/CLAUDE.md` | `~/.claude/skills/` |
| `antigravity` | `~/.gemini/GEMINI.md` | `~/.gemini/config/skills/` |

脚本只处理表中的默认位置。自定义用户目录、托管策略、覆盖文件或已有目录软链可能影响加载，先按宿主设置核对，必要时手工投影。禁止把全局规则复制到业务项目 `.codex/`。不同宿主对项目指令的发现方式不同，未自动加载时明确指向项目 `AGENTS.md`。

- `--link` 使用原生软链，更新母库会影响已链接的内容。Claude 技能始终生成独立副本，加入 `disable-model-invocation: true`。Codex 通过每份技能的 `agents/openai.yaml` 关闭隐式调用。
- `--copy-global` 生成副本，适用于 Windows 无软链权限的环境。副本更新需重新比对。技能中的共享文档链接指向长期保留的母库，移动母库后要重新核对链接。
- 六个流程均须用户点名。Antigravity 可能自动匹配描述，也会发现 `~/.agents/skills/`。自动发现不代表执行授权，未点名立即停止。需要从宿主层面完全禁用自动发现时，先核对共享技能目录，跳过批量安装，手工按下述冲突策略只投影规则，点名时提供母库内 `SKILL.md` 的路径。

## 全局冲突处理

### 路线 A · 默认保留

选择一种方式。已有同名文件或目录即使为空、链接已失效也保留，只补缺失项。`keep` 代表未动原件，不保证它已是当前版本。

```bash
bash scripts/bootstrap.sh --link --host codex
# Windows 没有软链权限时改用复制，按实际宿主替换参数
bash scripts/bootstrap.sh --copy-global --host claude
```

若用户希望增量合并，先展示差异和冲突，保留人工约定，获准后备份并只合并同意的部分。软链先确认真实归属，禁止通过链接写回另一份母库。脚本不会自动合并，也不会改个人服务配置或安装依赖。

### 路线 B · 备份后替换

仅在用户明确同意替换所选宿主的冲突项后执行。替换范围包括全局规则和六个同名技能，其他技能不动。`--replace-global` 必须搭配 `--link` 或 `--copy-global`。

```bash
bash scripts/bootstrap.sh --copy-global --host antigravity --replace-global
```

逐项先备份为 `<原名>.bak.<YYYYMMDD-HHMMSS>`。规则备份与原文件同级，技能目录备份放到 `skills/` 的上一级，避免被扫描。例如 `~/.codex/AGENTS.md.bak.20261230-153000` 和 `~/.agents/tailor.bak.20261230-153000`。旧链接只移动链接本身。备份重名时停止，不覆盖历史备份。

**回退**时按输出逐项核对，保留安装后新增的个人改动。移开本次创建的副本或解除已核实的链接，将对应备份移回原路径。原先缺失的项无需恢复。跨项安装不保证整批回滚，中途失败先查已完成项与备份。卸载也只处理本次安装的路径，勿删除链接目标或整个宿主目录。

### 使用 CLI 管理宿主

通过 `hmh source add <标识> <地址>` 注册母库。第一个源自动启用。已有其他源时，运行 `hmh source use <标识>` 切换。更新已注册的远程镜像用 `hmh source sync <标识>`，使用副本时还需重新同步到宿主。`--public` 和 `--private` 仅适用于本地源。HTTPS 匿名探测遇到 401 或 403 才转入私有源流程，网络故障和其他 HTTP 错误直接报告。公开仓库显式选择 `--auth pat` 会返回 `ERR_PUBLIC_PAT`，请省略该选项。

`hmh global sync --host <宿主>` 默认使用软链，`--copy-global` 使用副本。先用 `hmh global status --host <宿主>` 查看差异，副本模式下检查和同步都加 `--copy-global`。CLI 默认遇到冲突就停止整次同步，不写入其他缺失项。确认差异后，才在同步命令上加 `--replace-global` 备份并替换。

每次实际变更均返回 `backup`，首次安装也可撤销。若 `backup` 为 `null`，这次没有生成新备份。运行 `hmh global rollback --host <宿主> [--backup <文件名>]` 恢复指定清单，省略文件名时选最新清单。若检测到安装后的手工修改则停止。Bash 直接安装的备份沿用上面的手工回退流程。

## 可选的项目初始化

仅在用户另行指定本人主导的项目时执行。先核对归属、档位、文档指针和 Git 状态。**外部 PR 客场零写入**，禁止运行项目初始化、修改忽略项或擅改版本，遵守上游和 `CONTRIBUTING.md`，所有分支提交强制 `confirm`。

```bash
# 从零开始，默认 prototype
bash scripts/bootstrap.sh --target "../demo"
# 开发中的自有公开项目，已有 Git 工作树
bash scripts/bootstrap.sh --target "../demo-public" --stage mvp --public --with-openspec
# 存量维护，只保留本地新增文件
bash scripts/bootstrap.sh --target "../legacy" --stage production --local-only
```

- 先探测规格、架构、踩坑、变更日志四槽，复用 `doc/spec/`、`docs/architecture*`、`docs/lessons/`、`CHANGES.md` 等常见位置，将相对路径写入**新建**的 `AGENTS.md`。已有约定不改。非标准位置、外部存储、同槽多份或指针不明时先用 [$tailor](skills/tailor/SKILL.md) 核实，按需手工补缺，避免另建一份。
- 普通 `--target` 可创建目录。缺少对应资产时，补 `LESSONS.md`、`CHANGELOG.md`，`mvp` / `production` 再补 `ARCHITECTURE.md`。`--with-openspec` 只在缺规格时创建预设和目录。`--force` 仅为有差异的普通种子文件生成未占用的 `.harness-new` 供比对，不覆盖、不提交候选。
- `--public` 与 `--local-only` 互斥，均要求已有 Git 工作树根。用 `git rev-parse --git-path info/exclude` 定位本地排除表，保留原内容，自动复核规则。关联 Worktree 共用该表。已跟踪的文件不能靠忽略隐藏，遇到冲突先查清，不擅改索引。

### 公开与本地边界

- `--public` 保护个人 `LESSONS.md`、`openspec/changes/` 和 `uat-report/`。共享经验库仅作引用。可公开脱敏后的 `AGENTS.md`、`ARCHITECTURE.md`、`CHANGELOG.md` 和已确认的主规范。
- `--local-only` 排除本次新增的种子，保留已有团队文件，不与全局安装或 `--force` 合用。两者都不改团队 `.gitignore`。复查 `git status --short` 与 `git check-ignore -v`，确认私人文件未被跟踪。

## 验收助手契约

按[获取 CLI](#获取-cli)安装并验证受信程序。缺程序或无法隔离时标 `BLOCKED`，禁止搜索项目内的替代程序。

在 Git 项目根确认 `git ls-files -- uat-report` 无输出，`git check-ignore -v -- uat-report/` 命中根 `.gitignore` 或 `.git/info/exclude` 的直接目录规则。缺失时经授权加入 `/uat-report/` 再检查。用户级忽略和只匹配子项的 `uat-report/*` 都不够。非 Git 目录以 `--cwd` 的规范路径为根并派生独立标识，移动后标识会变化。Git 元数据损坏时停止。日后纳入版本管理前先忽略整个报告目录。

```bash
# 在母库根执行，目标路径可以有空格
bash scripts/bootstrap.sh --target "../demo" --init-uat shop-checkout
```

脚本调用 `hmh uat init --cwd <项目根> --journey <slug>`，透传标准输出、错误流与约定退出码。CLI 在 `uat-report/` 维护三行启动器 `uat-vault.cmd` 和 `uat-vault.sh`，只转到项目根执行 `hmh uat edit --cwd <项目根>`。已有异构启动器会触发冲突，先检查再处理。Agent 始终直接调用受信程序。

下列命令在目标根执行，或加全局 `--cwd <目录>`。`--json` 将回执压成单行。成功返回 `{"ok":true,...}`，失败返回 `{"ok":false,"code":"...","params":{...}}`。键名、用途、旅程和关键词只能写非敏感标识。字段类型为 `password`（默认）、`text`、`token`、`cookie`、`totp`。

| 命令 | 成功回执中的字段与约束 |
| --- | --- |
| `hmh uat init [--journey <slug>]` | `initialized` 和 `journey`。指定旅程才创建 `uat-report/active/<slug>/`。同名可续跑，另开前须归档 |
| `hmh uat request --key <键> --desc <用途> [--type <类型>]` | `key`。只把声明写入 `uat-report/uat-secrets.schema.json`，不接收字段值 |
| `hmh uat status` | `keys` 数组，每项仅 `key`、`desc`、`status`（`ready`、`missing`、`corrupt`）。单条损坏报 `ERR_VAULT_INTEGRITY`，仅缺项报 `SECRET_MISSING`，两者均在 `params.keys` 保留其余结果 |
| `hmh uat edit [--key <键> [--desc <用途>] [--type <类型>]] [--origin <测试页> [--cdp <本机端点>]] [--journey <slug>]` | `status=ready`。用户在 TTY 隐藏输入，省略键时补缺并重录损坏项。浏览器授权同时指定来源、端点和已初始化的旅程。已有值用 `--key` 重新绑定 |
| `hmh uat inject --cdp <本机端点> --key <键> [--journey <slug>] --selector <CSS或@ref>` | `key`、`action`。目标四选一，`--selector <CSS或@ref>` 支持输入框、`textarea` 和 `contenteditable`，可加 `--submit`、`--mask-after`。也可将选择器选项替换为 `--cookie <名>`、`--local-storage <名>`、`--header <头名>` 之一 |
| `hmh uat inject --cdp <本机端点> --restore-storage [--journey <slug>]` | `action=restored`。只在原授权有效期内向同一隔离页面恢复 `wait-login` 加密保存的同源 LocalStorage 和符合条件的本站 Cookie。不可与键或其他目标合用，重新授权后须重新登录 |
| `hmh uat wait-login --cdp <本机端点> --success-url <同源路径或地址> [--journey <slug>] [--timeout <秒>]` | `status=ready`。需要 TTY，用户接管登录。允许尾部 `*`，默认等待 120 秒，上限 900 秒 |
| `hmh uat redact <文件>` | `redacted` 布尔值。先原子替换 `uat-report/active/` 下 UTF-8 文本中的已知凭据，再检查通用敏感模式。失败时文件可能已部分脱敏，禁止分享或归档 |
| `hmh uat archive --keyword <关键词> [--journey <slug>]` | `archive` 为相对路径 `uat-report/archive/<关键词>-<YYYYMMDD>-<HHMMSS>/`。复查唯一活动旅程，失败保留原目录 |

`edit`、`inject`、`wait-login` 的默认旅程为 `default`。Git 工作树按规范化的 `git rev-parse --git-common-dir` 派生 `repo_id`，同仓库的工作树共享用户目录下的加密库，独立克隆分开。报告、授权和会话按工作树与旅程隔离。密文、密钥、程序本体与登录态不得进入报告目录。

`--header` 仅接受绑定来源的 `token` 类型和 `Authorization` 或 `X-*` 头名。完整头值由用户在 `edit` 中录入，只向授权页当前路径发一次同源 GET，不带查询串，不跟随重定向。凭据禁止经对话、参数、环境变量、剪贴板、文件或日志传递。授权前至登录结束全程停采，恢复前丢弃登录期缓冲。证据须先在受信端脱敏，`redact` 仅作补救与复核。完整流程见 [$browser-uat](skills/browser-uat/SKILL.md)。

### 退出码

`hmh` 和 `bash scripts/bootstrap.sh --target <目录> --init-uat <旅程>` 共用以下约定。

| 退出码 | 处理 |
| --- | --- |
| `0` | 命令成功，另行核对验收结果 |
| `1` | 通用错误，包括超时或缺程序。脚本将 CLI 未知退出码归入此类 |
| `2` | 缺少 UAT 凭据、非 TTY、密钥环不可用或需人工介入 |
| `3` | 文件、来源或活动旅程冲突，确认后再操作 |
| `4` | 防泄露或安全拦截，停止并核查隔离条件 |
