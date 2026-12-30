# hello-my-harness

**简体中文** | [English](./README.en.md)

面向 Codex、Claude Code 和 Antigravity 的 AI 编程工程规范母库，配有轻量级 Rust 命令行工具 `hmh`。

换一个编程助手，不必再手动维护三份规则。把代码审查、验收和发版约定放在一处，按需同步到各宿主的用户目录，项目自己的规则仍留在项目里。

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

### 1. 获取 `hmh`

从 [最新发行版](https://github.com/Saktawdi/hello-my-harness/releases/latest) 下载对应的单文件和 `SHA256SUMS`。先按原文件名核对 SHA-256，再改名放到推荐路径。

| 平台 | 下载文件 | 推荐安装路径 |
| --- | --- | --- |
| Windows x86_64 | `hmh-x86_64-pc-windows-msvc.exe` | `%USERPROFILE%\.hello-my-harness\bin\hmh.exe` |
| macOS ARM64 | `hmh-aarch64-apple-darwin` | `~/.hello-my-harness/bin/hmh` |
| Linux x86_64 | `hmh-x86_64-unknown-linux-gnu` | `~/.hello-my-harness/bin/hmh` |

也可以安装 **Rust 1.89+**，在仓库根目录从源码构建，再将 `target/release/` 下的 `hmh` 或 `hmh.exe` 放到上表位置。

```bash
cargo build --release --locked -p hmh-cli
```

在 macOS 和 Linux 上执行 `chmod +x ~/.hello-my-harness/bin/hmh`。将安装目录加入 `PATH`，运行 `hmh --help` 确认安装。

### 2. 添加规范源并同步

远程源需要 Git。以下命令将规则和 Skills 复制到 Codex 的用户目录，无需创建软链。使用其他宿主时，把 `codex` 换成上表对应的 `--host` 值。

```bash
hmh source add upstream https://github.com/Saktawdi/hello-my-harness.git
hmh source use upstream
hmh global sync --host codex --copy-global
```

新开宿主会话，检查全局规则和六个 Skills。**仅在需要撤销时**运行下方命令。它会恢复该宿主最新的 CLI 备份。如果刚才没有改动文件，请跳过这一步，以免回退更早的改动。

```bash
hmh global rollback --host codex
```

### 备选方式 · 离线安装

已有本地仓库时，可在仓库根目录用 Bash 或 Windows Git Bash 运行脚本。脚本不联网。默认只补缺失项，保留已有内容。

```bash
bash scripts/bootstrap.sh --copy-global --host codex
```

如已核对差异并决定先备份再替换，改用以下命令。脚本备份需[手动恢复](./INSTALL.md#全局冲突处理)。

```bash
bash scripts/bootstrap.sh --copy-global --host codex --replace-global
```

## 仓库导览

```text
global/           各宿主共用的全局规则
skills/           六个按需调用的工作流
templates/        项目规则与文档模板
scripts/          离线安装和项目初始化脚本
crates/hmh-core/  规范源、宿主同步、项目管理与验收逻辑
crates/hmh-cli/   hmh 命令行入口
INSTALL.md        安装、冲突处理、回退与自动化参考
```

## 进阶使用与核心库复用

[安装指南](./INSTALL.md)涵盖脚本参数、项目初始化、冲突处理、回滚和自动化接口。另可查阅[变更工作流](./docs/change-workflow.md)与 [Codex 配置示例](./config/codex.config.toml.example)。

在 Rust 项目的 `Cargo.toml` 中按已发布的 Git 标签引入 [hmh-core](./crates/hmh-core/)，通过 `hmh_core::Engine` 调用核心功能。以下示例在 `v0.1.1` 标签发布后可用。

```toml
[dependencies]
hmh-core = { git = "https://github.com/Saktawdi/hello-my-harness.git", tag = "v0.1.1" }
```

## 开源协议

[MIT License](./LICENSE)
