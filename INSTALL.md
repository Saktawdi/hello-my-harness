# 安装 hello-my-harness

[English guide](./INSTALL.en.md) · [获取 CLI](#获取-cli) · [可选宿主同步](#可选宿主同步) · [CLI 命令速查](#cli-命令速查) · [验收助手契约](#验收助手契约)

**默认只安装 `hmh`。** 下载、校验和运行程序不需要绑定规范源，也不会改动宿主规则或业务仓库。只需浏览器验收时，装完 CLI 即可跳到[验收助手契约](#验收助手契约)。

## 给 Agent 的一键安装提示词

把[公开仓库](https://github.com/Saktawdi/hello-my-harness)或本页链接和所需的一段提示词交给有本地权限的助手。

### 提示词 1（默认，仅 CLI）

> 请按 INSTALL.md 下载适合本机的 hmh 和同版 SHA256SUMS，核对原始文件名与 SHA-256，安装到用户目录的 .hello-my-harness/bin/。已有文件或 PATH 冲突请停下报告。核对实际路径和 hmh --version，说明可选的用户 PATH 配置。不要绑定源、同步全局规则、改业务仓库或拉起嵌套 Codex / Claude 会话。

### 提示词 2（可选，同步一个宿主）

> 请使用已核验的 hmh，按 INSTALL.md 为 Codex 绑定官方母库并检查全局规则和六个技能。先看 global status，使用复制模式。只在没有冲突时同步。遇到 CONFLICT、旧仓链接或退出码 3 必须停下，列出差异和可选的回退办法。未经我明确同意，禁止使用 --replace-global。不要改业务仓库或启动嵌套会话。

### 提示词 3（备选，纯文本离线安装）

> 请在已核实的本地母库按 INSTALL.md 使用 scripts/bootstrap.sh，只安装个人规则和六个显式技能。先检查已有文件和链接，遇到冲突停下报告。不要安装 CLI、配置凭据或改当前业务仓库。说明目标路径与手工回退方法。

## 获取 CLI

从[发行页](https://github.com/Saktawdi/hello-my-harness/releases/latest)选择平台，把单文件及**同一版本的 `SHA256SUMS`** 下载到业务仓库之外的空目录。保留原文件名，在下载目录执行对应命令。校验失败、缺行、重名、安装目标已有文件或指向未知目录时停止。先人工核实旧版本和链接，再决定是否备份升级。

| 平台 | 下载文件 | 受信安装路径 |
| --- | --- | --- |
| Windows x86_64 | `hmh-x86_64-pc-windows-msvc.exe` | `%USERPROFILE%\.hello-my-harness\bin\hmh.exe` |
| macOS ARM64 | `hmh-aarch64-apple-darwin` | `~/.hello-my-harness/bin/hmh` |
| Linux x86_64 | `hmh-x86_64-unknown-linux-gnu` | `~/.hello-my-harness/bin/hmh` |

### Windows PowerShell

首行为独立可复制的校验命令。校验成功后再安装。`Copy` 的最后一个参数禁止覆盖。

```powershell
$asset = 'hmh-x86_64-pc-windows-msvc.exe'; $sum = @(Get-Content -LiteralPath .\SHA256SUMS -ErrorAction Stop | Where-Object { $_ -cmatch '^[0-9a-fA-F]{64} [ *]hmh-x86_64-pc-windows-msvc\.exe$' }); if ($sum.Count -ne 1 -or (Get-FileHash -LiteralPath $asset -Algorithm SHA256 -ErrorAction Stop).Hash -ne $sum[0].Substring(0,64)) { throw 'SHA-256 mismatch' }
$bin = Join-Path $HOME '.hello-my-harness\bin'
New-Item -ItemType Directory -Path $bin -Force -ErrorAction Stop | Out-Null
[IO.File]::Copy((Resolve-Path -LiteralPath $asset).Path, (Join-Path $bin 'hmh.exe'), $false)
& (Join-Path $bin 'hmh.exe') --version
```

### macOS 和 Linux

用 Bash 执行。按系统选择下载文件，第二行校验唯一匹配的记录。安装与校验放在同一组命令中，任一步失败都会停止。

```bash
(set -euo pipefail
case "$(uname -s)-$(uname -m)" in Linux-x86_64) asset=hmh-x86_64-unknown-linux-gnu; sha=(sha256sum);; Darwin-arm64) asset=hmh-aarch64-apple-darwin; sha=(shasum -a 256);; *) exit 1;; esac
expected=$(awk -v f="$asset" '$2==f && NF==2 {print $1}' SHA256SUMS); actual=$("${sha[@]}" "$asset"); test -n "$expected"; test "$expected" = "${actual%% *}"; echo 'SHA-256 OK'
bin="$HOME/.hello-my-harness/bin"
mkdir -p "$bin"
test ! -e "$bin/hmh"; test ! -L "$bin/hmh"
install -m 700 "$asset" "$bin/hmh"
"$bin/hmh" --version)
```

也可以在已核实的母库根用 **Rust 1.89+** 执行 `cargo build --release --locked -p hmh-cli`，将本机构建的 `target/release/hmh` 或 `hmh.exe` 放入上表对应位置。核对 `hmh --version` 与所选版本一致。

### 可选的用户 PATH

以下命令各执行一次即可。未加入时直接用受信绝对路径。Windows PowerShell 只更新当前用户配置。

```powershell
$bin = [IO.Path]::GetFullPath("$HOME\.hello-my-harness\bin"); $path = [string][Environment]::GetEnvironmentVariable('Path', 'User'); if (($path -split ';') -notcontains $bin) { [Environment]::SetEnvironmentVariable('Path', (($path.TrimEnd(';') + ';' + $bin).Trim(';')), 'User') }
```

Bash 或 zsh 在相应启动文件中加入一行。

```bash
rc="${BASH_VERSION:+$HOME/.bashrc}"; rc="${rc:-${ZDOTDIR:-$HOME}/.zshrc}"; line='export PATH="$HOME/.hello-my-harness/bin:$PATH"'; grep -qxF "$line" "$rc" 2>/dev/null || printf '\n%s\n' "$line" >> "$rc"
```

重新打开终端，用 `Get-Command hmh -All` 或 `command -v hmh` 核对实际位置，再运行 `hmh --version` 和 `hmh --help`。**仅装 CLI 到此结束。**

## 可选宿主同步

仅在用户明确要改动宿主时执行。远程源需要 Git。已有同名源先用 `hmh source list` 确认来源和活动标识，按需跳过 `add`。下例使用 Windows 也适用的复制模式，其他宿主见[宿主投影](#宿主投影)。

```bash
hmh source add upstream https://github.com/Saktawdi/hello-my-harness.git
hmh source use upstream
hmh global status --host codex --copy-global
```

检查 `items` 中的 `rule` 和六个技能。`CURRENT` 无需变更，`MISSING` 可补齐。**即使状态命令返回 0，出现 `CONFLICT` 也必须先停下**，列出目标路径、链接指向和差异，交用户选择。确认无冲突才执行下行。

```bash
hmh global sync --host codex --copy-global
```

默认绝不覆盖。同步返回 **退出码 `3`** 时，整批停止，保留原件，报告 `params.items`，禁止自动重试或追加替换参数。只有用户明确同意备份接管后，才能执行下一条命令。

```bash
hmh global sync --host codex --copy-global --replace-global
```

### 旧仓升级提醒

发现 `AGENTS.md` 或技能链接仍指向 `my-codex-harness` 等旧仓时，先核对新旧源和手工修改，备份后一次性切换规则与六个技能，避免混用两版。Windows Junction 作为冲突项处理，替换只动链接本身。父目录是软链或重解析点时，查看 `params.path` 和 `params.reason`，与用户确认实际管理位置，不穿透写入。

记录本次 `sync` 返回的 `backup`。需要撤销时，优先用 `hmh global rollback --host codex --backup <BACKUP>` 指定原文件名。若本次 `backup` 为 `null`，不要回滚更早的快照。手工修改触发 `ERR_DRIFT_CONFLICT` 时检查 `params.item`。

## 给安装 Agent 的执行约束

1. 确认目标平台、用户目录、来源和安装范围。不要直接执行远端脚本。仅装 CLI 无须克隆母库，也不运行 `source`、`global`、`project` 或 `bootstrap.sh`。
2. 同步前核对宿主目录、已有规则和六个技能的实际指向。使用脚本时先读 [README](README.md)、[全局约定](global/AGENTS.global.md) 和[脚本](scripts/bootstrap.sh)。未另行要求项目初始化时禁止传 `--target`。
3. **禁止拉起嵌套临时 Codex 或 Claude 会话。** 快速核验只需 `hmh --version`、静态路径和软链检查（`Get-Item`、`readlink`），以及业务仓库前后的 `git status --short`。实际同步后再用相同宿主和模式复查 `global status`。报告已安装、保留、冲突、备份与未验证项。

## CLI 命令速查

按 `hmh --help` 和各级 `--help` 核对。下表省略 `hmh` 前缀。所有命令都支持 `--cwd <CWD>`（默认 `.`）、`--json` 和 `--diagnostics`。诊断只在标准错误流输出经过筛选的业务或系统事件，标准输出保留回执。方括号表示可选参数。

| 命令 | 用途与选项 |
| --- | --- |
| `source add <ID> <URL>` | 注册本地路径或远程源。可选 `--auth <none/git/ssh/pat>`、`--ref <PIN>`、`--read-only`。仅本地源可二选一指定 `--public` 或 `--private` |
| `source list`、`source use <ID>`、`source remove <ID>` | 列表、切换或移除指定源 |
| `source test [ID]`、`source sync [ID]` | 探测或更新指定源，省略时使用活动源 |
| `global status [--host <HOST>] [--copy-global]` | 查看目标状态，默认宿主为 `codex` |
| `global sync [--host <HOST>] [--copy-global] [--replace-global]` | 默认使用软链，替换前必须经人工确认 |
| `global rollback [--host <HOST>] [--backup <BACKUP>]` | 按文件名或最近一次快照回退 |
| `project init [PATH]` | 可选 `--stage <prototype/mvp/production>`、`--source <SOURCE>`、`--version-ssot <VERSION_SSOT>`、`--with-openspec`、`--public`。`--existing`、`--local-only`、`--guest` 互斥。`--guest` 只探测，不能搭配后三项写入选项，`--local-only` 与 `--public` 互斥 |
| `project status [PATH]`、`project diff [PATH]` | 查看接入状态和变更差异 |
| `project upgrade [PATH]`、`project eject [PATH]`、`project list` | 升级、退出或列出登记项目 |
| `doctor`、`preflight` | 分别检查指令预算、磁盘和 MCP 配置，以及 Git 索引和受跟踪工作区文件的敏感信息 |
| `flywheel [--export <EXPORT>] [--apply <APPLY>] [--checkout <CHECKOUT>]` | 默认预览。导出与按已审指纹应用互斥，按需指定可写的私有副本 |
| `uat init`、`request`、`status`、`edit`、`inject`、`wait-login`、`redact`、`archive` | 必选参数和回执见[验收助手契约](#验收助手契约) |

## 纯规范离线安装（备选，无 CLI）

只需要个人规则和六个技能时，在已核实的母库根使用 Bash。Windows 使用 Git Bash 时先核对 `HOME` 与 `%USERPROFILE%`。此路径不安装 CLI，无法单独提供加密凭据库。已有配置先查差异，按[全局冲突处理](#全局冲突处理)决定是否继续。

## 脚本参数速查

在母库根目录执行 `bash scripts/bootstrap.sh` 时按下表选择参数。脚本只读写本地文件，不联网、不安装依赖、不初始化 Git、不提交或推送。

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

通过 `hmh source add <ID> <URL>` 注册母库。第一个源自动启用。已有其他源时，运行 `hmh source use <ID>` 切换。更新已注册的远程镜像用 `hmh source sync [ID]`，使用副本时还需重新同步到宿主。`--public` 和 `--private` 仅适用于本地源。HTTPS 匿名探测遇到 401 或 403 才转入私有源流程，网络故障和其他 HTTP 错误直接报告。公开仓库显式选择 `--auth pat` 会返回 `ERR_PUBLIC_PAT`，请省略该选项。

`hmh global sync --host <HOST>` 默认使用软链，`--copy-global` 使用副本。先用 `hmh global status --host <HOST>` 查看差异，副本模式下检查和同步都加 `--copy-global`。CLI 默认遇到冲突就停止整次同步，不写入其他缺失项。确认差异后，才在同步命令上加 `--replace-global` 备份并替换。

`global status` 的 `backup` 表示最近可选的备份名，无备份时为 `null`。`global sync` 的 `backup` 只代表本次新建的快照，无变更时为 `null`。首次安装也可撤销。运行 `hmh global rollback --host <HOST> [--backup <BACKUP>]` 恢复指定清单，省略文件名时选最新清单。若检测到安装后的手工修改则停止。Bash 直接安装的备份沿用上面的手工回退流程。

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

先查 `PATH` 中的 `hmh`，再查[受信安装路径](#获取-cli)。始终核对实际位置，禁止使用项目内的同名程序。无 CLI 时免登录页面可按 [browser-uat](skills/browser-uat/SKILL.md) 做无凭据验收。依赖登录时先安装，无法隔离时标 `BLOCKED`。

在 Git 项目根确认 `git ls-files -- uat-report` 无输出，`git -c core.excludesFile=/dev/null check-ignore -v -- uat-report/` 命中根 `.gitignore` 或 `.git/info/exclude` 的直接目录规则。缺失时在自有仓经授权加入 `/uat-report/` 再检查。用户级忽略和只匹配子项的 `uat-report/*` 都不够。非 Git 目录以 `--cwd` 的规范路径为根并派生独立标识，移动后标识会变化。Git 元数据损坏时停止。日后纳入版本管理前先忽略整个报告目录。

```bash
# 在母库根执行，目标路径可以有空格
bash scripts/bootstrap.sh --target "../demo" --init-uat shop-checkout
```

脚本用固定安装路径调用 `hmh uat init --cwd <CWD> --journey <JOURNEY>`，透传标准输出、错误流与约定退出码。生成的 `uat-report/uat-vault.cmd` 和 `uat-vault.sh` 先找 PATH，未命中再回退到受信目录。它们只执行 `hmh uat edit --cwd <CWD>` 编辑密钥。授权浏览器需在用户终端另带 `--origin`、`--cdp` 和目标 `--journey`。旧版或异构启动器触发退出码 `3`，按 `params.item` 核对并经确认备份移开，再重跑初始化。

下列命令在目标根执行，或加全局 `--cwd <目录>`。`--json` 将回执压成单行。成功返回 `{"ok":true,...}`，失败返回 `{"ok":false,"code":"...","params":{...}}`。键名、用途、旅程和关键词只能写非敏感标识。字段类型为 `password`（默认）、`text`、`token`、`cookie`、`totp`。

| 命令 | 成功回执中的字段与约束 |
| --- | --- |
| `hmh uat init [--journey <JOURNEY>]` | `initialized` 和 `journey`。指定旅程才创建 `uat-report/active/<JOURNEY>/`。同名可续跑，另开前须归档 |
| `hmh uat request --key <KEY> --desc <DESC> [--type <KIND>]` | `key`。只把声明写入 `uat-report/uat-secrets.schema.json`，不接收字段值 |
| `hmh uat status` | `keys` 数组，每项仅 `key`、`desc`、`status`（`ready`、`missing`、`corrupt`）。错误回执同时保留 `params.keys`。损坏报 `ERR_VAULT_INTEGRITY`（4），缺项报 `SECRET_MISSING`（2）。若 `params.reason` 是 `KEYRING_MISSING`，先恢复原密钥环条目，不重建密钥 |
| `hmh uat edit [--key <KEY> [--desc <DESC>] [--type <KIND>]] [--origin <ORIGIN> [--cdp <CDP>]] [--journey <JOURNEY>]` | `status=ready`。用户在 TTY 隐藏输入，省略键时补缺并重录损坏项。浏览器授权同时指定来源、端点和已初始化的旅程。已有值用 `--key` 重新绑定 |
| `hmh uat inject --cdp <CDP> --key <KEY> [--journey <JOURNEY>] --selector <SELECTOR>` | `key`、`action`。目标四选一，`--selector <SELECTOR>` 支持输入框、`textarea` 和 `contenteditable`，可加 `--submit`、`--mask-after`。也可将选择器选项替换为 `--cookie <COOKIE>`、`--local-storage <LOCAL_STORAGE>`、`--header <HEADER>` 之一 |
| `hmh uat inject --cdp <CDP> --restore-storage [--journey <JOURNEY>]` | `action=restored`。只在原授权有效期内向同一隔离页面恢复 `wait-login` 加密保存的同源 LocalStorage 和符合条件的本站 Cookie。不可与键或其他目标合用，重新授权后须重新登录 |
| `hmh uat wait-login --cdp <CDP> --success-url <SUCCESS_URL> [--journey <JOURNEY>] [--timeout <TIMEOUT>]` | `status=ready`。需要 TTY，用户接管登录。允许尾部 `*`，默认等待 120 秒，上限 900 秒 |
| `hmh uat redact <FILE>` | `redacted` 布尔值。先原子替换 `uat-report/active/` 下 UTF-8 文本中的已知凭据，再检查通用敏感模式。失败时文件可能已部分脱敏，禁止分享或归档 |
| `hmh uat archive --keyword <KEYWORD> [--journey <JOURNEY>]` | 关键词限 1–32 位字母、数字或 `-`。`archive` 为相对路径 `uat-report/archive/<KEYWORD>-<YYYYMMDD>-<HHMMSS>/`。只统计活动目录，冲突看 `params.journeys`，失败保留原目录 |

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
