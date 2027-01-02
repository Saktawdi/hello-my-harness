# hello-my-harness

**简体中文** | [English](./README.en.md)

面向 Codex、Claude Code 和 Antigravity 的 AI 编程工程规范母库，配有轻量级 Rust 命令行工具 `hmh`。

换一个编程助手，不必再手动维护三份规则。把代码审查、验收和发版约定放在一处，按需同步到各宿主的用户目录，项目自己的规则仍留在项目里。

可选伴生桌面端 [HMH Desk](https://github.com/Saktawdi/hmh-desk) 提供项目看板与 UAT 审批界面，沿用本机 `~/.hello-my-harness/` 数据。配合 `HMH Desk v0.1.4`，Agent 提交站点 `origin`、凭据类型等提案元数据，用户在本地录入凭据、对授权请求单次审批，并可查看或撤销授权。`hmh` CLI 也可独立使用。

## 核心特性

- **多宿主共用一套规范**。同一份全局规则和六个 Skills，按宿主写到对应位置。
- **同步可撤销**。默认保留冲突项，明确要求替换时先备份。CLI 可用一条命令回滚。
- **本地加密的 UAT 凭据库**。验收凭据按仓库隔离，主密钥由系统密钥环保管。
- **轻量单文件**。纯 Rust CLI 约 3.5–5 MB，无额外语言运行时依赖。两个 crate 均启用 `#![forbid(unsafe_code)]`。
- **可复用的核心库**。`hmh-core` 独立于终端和 UI，可直接接入其他 Rust 工具。

## 支持的宿主

| 宿主 | `--host` | 全局规则 | Skills 目录 |
| --- | --- | --- | --- |
| Codex | `codex` | `~/.codex/AGENTS.md` | `~/.agents/skills/` |
| Claude Code | `claude` | `~/.claude/CLAUDE.md` | `~/.claude/skills/` |
| Antigravity | `antigravity` | `~/.gemini/GEMINI.md` | `~/.gemini/config/skills/` |

## 快速开始

### 1. 仅安装 `hmh`（默认）

从 [最新发行版](https://github.com/Saktawdi/hello-my-harness/releases/latest) 下载对应平台的单文件和同版 `SHA256SUMS`。按[校验与安装命令](./INSTALL.md#获取-cli)核对原始文件名和 SHA-256，再改名放到隔离目录。安装 CLI 不绑定母库、不改宿主规则。只做浏览器验收也可以到此为止。

首次安装也可以直接复制下面对应平台的一键命令。它只接受 HTTPS，下载同一 `v0.1.4` 发行版的原始资产和 `SHA256SUMS`，要求摘要中恰好有一条完整匹配，再写入受信目录。目标文件已存在或是链接时命令会停止。

```bash
set -euo pipefail
version=v0.1.4; base="https://github.com/Saktawdi/hello-my-harness/releases/download/$version"
case "$(uname -s)-$(uname -m)" in Linux-x86_64) asset=hmh-x86_64-unknown-linux-gnu; hash_cmd=sha256sum;; Darwin-arm64) asset=hmh-aarch64-apple-darwin; hash_cmd=shasum;; *) echo 'unsupported platform' >&2; exit 1;; esac
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
curl --fail --silent --show-error --location --proto '=https' --tlsv1.2 "$base/$asset" -o "$tmp/$asset"
curl --fail --silent --show-error --location --proto '=https' --tlsv1.2 "$base/SHA256SUMS" -o "$tmp/SHA256SUMS"
expected=$(awk -v f="$asset" '$2==f && NF==2 {print $1}' "$tmp/SHA256SUMS"); test "$(printf '%s\n' "$expected" | wc -l)" -eq 1
if [ "$hash_cmd" = sha256sum ]; then actual=$(sha256sum "$tmp/$asset" | awk '{print $1}'); else actual=$(shasum -a 256 "$tmp/$asset" | awk '{print $1}'); fi; test "${actual,,}" = "${expected,,}"
bin="$HOME/.hello-my-harness/bin"; mkdir -p "$bin"; test ! -e "$bin/hmh" && test ! -L "$bin/hmh"; install -m 0755 "$tmp/$asset" "$bin/hmh"; "$bin/hmh" --version
```

```powershell
$ErrorActionPreference = 'Stop'
$version = 'v0.1.4'; $base = "https://github.com/Saktawdi/hello-my-harness/releases/download/$version"; $asset = 'hmh-x86_64-pc-windows-msvc.exe'; if (-not $base.StartsWith('https://')) { throw 'HTTPS required' }
$tmp = Join-Path ([IO.Path]::GetTempPath()) ("hmh-" + [guid]::NewGuid()); New-Item -ItemType Directory -Path $tmp | Out-Null
try { Invoke-WebRequest -Uri "$base/$asset" -OutFile (Join-Path $tmp $asset); Invoke-WebRequest -Uri "$base/SHA256SUMS" -OutFile (Join-Path $tmp 'SHA256SUMS'); $rows = @(Get-Content (Join-Path $tmp 'SHA256SUMS') | ForEach-Object { if ($_ -match '^(?<hash>[0-9a-fA-F]{64})[ \t]+[* ]?(?<name>[^ \t]+)\s*$' -and $Matches.name -ceq $asset) { $Matches.hash } }); if ($rows.Count -ne 1 -or ((Get-FileHash (Join-Path $tmp $asset) -Algorithm SHA256).Hash -ine $rows[0])) { throw 'SHA-256 mismatch' }; $bin = Join-Path $HOME '.hello-my-harness\bin'; New-Item -ItemType Directory -Path $bin -Force | Out-Null; $dest = Join-Path $bin 'hmh.exe'; if ($null -ne (Get-Item -LiteralPath $dest -Force -ErrorAction SilentlyContinue)) { throw "destination exists: $dest" }; Copy-Item -LiteralPath (Join-Path $tmp $asset) -Destination $dest; & $dest --version } finally { Remove-Item -LiteralPath $tmp -Recurse -Force -ErrorAction SilentlyContinue }
```

| 平台 | 下载文件 | 推荐安装路径 |
| --- | --- | --- |
| Windows x86_64 | `hmh-x86_64-pc-windows-msvc.exe` | `%USERPROFILE%\.hello-my-harness\bin\hmh.exe` |
| macOS ARM64 | `hmh-aarch64-apple-darwin` | `~/.hello-my-harness/bin/hmh` |
| Linux x86_64 | `hmh-x86_64-unknown-linux-gnu` | `~/.hello-my-harness/bin/hmh` |

也可以安装 **Rust 1.89+**，在仓库根目录从源码构建，再将 `target/release/` 下的 `hmh` 或 `hmh.exe` 放到上表位置。

```bash
cargo build --release --locked -p hmh-cli
```

macOS 和 Linux 需要执行 `chmod +x ~/.hello-my-harness/bin/hmh`。可将 `~/.hello-my-harness/bin` 加入用户级 `PATH`，Windows PowerShell 可运行下面这一行。未加入 PATH 时，直接使用受信目录中的绝对路径即可。

```powershell
$bin = [IO.Path]::GetFullPath("$HOME\.hello-my-harness\bin"); $path = [string][Environment]::GetEnvironmentVariable('Path', 'User'); if (($path -split ';') -notcontains $bin) { [Environment]::SetEnvironmentVariable('Path', (($path.TrimEnd(';') + ';' + $bin).Trim(';')), 'User') }
```

Unix 用 Bash 或 zsh 执行下行。重新开终端后核对实际路径和 `hmh --version`。代理安装可复制[仅安装 CLI 的提示词](./INSTALL.md#给-agent-的一键安装提示词)。

```bash
rc="${BASH_VERSION:+$HOME/.bashrc}"; rc="${rc:-${ZDOTDIR:-$HOME}/.zshrc}"; line='export PATH="$HOME/.hello-my-harness/bin:$PATH"'; grep -qxF "$line" "$rc" 2>/dev/null || printf '\n%s\n' "$line" >> "$rc"
```

### 升级已安装的 CLI

从 `v0.1.3` 起，只有显式运行 `hmh self-update` 才会联网检查或更新 CLI。更早版本请先按[安装指南](./INSTALL.md#获取-cli)手动升级一次。

| CLI 命令速查 | 用途 |
| --- | --- |
| `hmh self-update --check` | 只查版本，不写磁盘。加 `--json` 获取单行回执 |
| `hmh self-update [--yes]` | 确认版本和当前程序路径后更新。非交互终端需加 `--yes` |

两种命令都可加 `--version <vX.Y.Z>`。指定版本可重装或降级。替换前始终按原始文件名核对同版 `SHA256SUMS`。Windows 会将旧程序暂存为 `hmh.exe.old`，下次启动时自动尝试清理，`--check` 除外。详见[在线升级](./INSTALL.md#在线升级-cli)。

`v0.1.4` 起，自动替换先验证内嵌 Ed25519 公钥签署的 `SHA256SUMS.minisig` 及发行版本，再核对 SHA-256。缺公钥、缺签名或验签失败均返回 `ERR_SIGNATURE`（4），不降级为仅信任同源摘要。v0.1.3 用户应先人工安装受信的 v0.1.4。配置方式见[发布签名](./docs/release.md)，项目更新与 UAT 授权/备份接口见 [API 说明](./docs/uat-api.md)。上方 v0.1.4 下载命令在该版本发布后可用。

### 2. 可选同步全局规则与六个技能

仅在明确需要改宿主时执行。远程源需要 Git。先检查已有源，已注册同一母库时跳过 `add`。以下示例用复制模式检查 Codex，其他宿主可替换 `--host` 值。

```bash
hmh source add upstream https://github.com/Saktawdi/hello-my-harness.git
hmh source use upstream
hmh global status --host codex --copy-global
```

先用只读计划确认将执行的 `create`、`keep`、`conflict` 或 `backup_and_replace`：

```bash
hmh global sync --host codex --dry-run
```

仅在没有 `CONFLICT` 时运行同步。默认绝不覆盖。

```bash
hmh global sync --host codex --copy-global
```

状态显示冲突或同步退出码为 `3` 时，必须停下、保留原件并报告差异。若还链接到 `my-codex-harness` 等旧仓，先核对全部目标。只有在用户明确同意后，才用下行备份并一次切换规则和六个技能，避免混用两版。

```bash
hmh global sync --host codex --copy-global --replace-global
```

**仅在需要撤销时**运行下方命令。它会恢复该宿主最新的 CLI 备份。如果刚才没有改动文件，请跳过这一步，以免回退更早的改动。

```bash
hmh global rollback --host codex
```

### 备选方式 · 纯规范离线安装（无 CLI）

仅在不需要 `hmh` CLI 和浏览器 UAT 加密凭据库时使用。已有本地仓库时，可在仓库根目录用 Bash 或 Windows Git Bash 运行脚本。脚本不联网，默认只补缺失项并保留已有内容。

```bash
bash scripts/bootstrap.sh --copy-global --host codex
```

如已核对差异并明确同意先备份再替换，改用以下命令。脚本备份需[手动恢复](./INSTALL.md#全局冲突处理)。

```bash
bash scripts/bootstrap.sh --copy-global --host codex --replace-global
```

## 仓库导览

```text
global/           各宿主共用的全局规则
skills/           六个按需调用的工作流
templates/        项目规则与文档模板
scripts/          离线安装和项目初始化脚本
crates/hmh-core/  规范源、宿主同步、项目管理、验收与 CLI 自更新
crates/hmh-cli/   hmh 命令行入口
INSTALL.md        安装、冲突处理、回退与自动化参考
```

## 进阶使用与核心库复用

[安装指南](./INSTALL.md)涵盖脚本参数、项目初始化、冲突处理、回滚和自动化接口。另可查阅[变更工作流](./docs/change-workflow.md)与 [Codex 配置示例](./config/codex.config.toml.example)。

在 Rust 项目的 `Cargo.toml` 中按已发布的 Git 标签引入 [hmh-core](./crates/hmh-core/)，通过 `hmh_core::Engine` 调用核心功能。自更新接口位于 `hmh_core::update`。以下示例在 `v0.1.4` 标签发布后可用。

```toml
[dependencies]
hmh-core = { git = "https://github.com/Saktawdi/hello-my-harness.git", tag = "v0.1.4" }
```

## 开源协议

[MIT License](./LICENSE)
