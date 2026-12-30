# hello-my-harness

一份可投影到 Codex、Claude Code / Desktop 和 Antigravity 的个人工程约定。母库包含规范、模板、Bash 安装脚本、Rust 核心库 `hmh-core` 与命令行工具 `hmh`。

- [全局规则](global/AGENTS.global.md)和项目 `AGENTS*.md` 被动常驻。前者只装入宿主用户目录，绝不放进业务项目 `.codex/`。后者记录项目命令、边界与事实来源。
- [六个主动技能](#六个主动技能)只在用户点名时执行。长流程和检查表按需查阅，不自动串联。
- [安装指南](INSTALL.md)可连同 GitHub 链接直接交给 Agent。先确认宿主与安装范围，默认保留已有文件。

## 从哪里开始

需要 CLI 时，从本仓库 GitHub Releases 选择对应平台的单文件程序，核对 `SHA256SUMS` 后按[安装指南](INSTALL.md#验收助手契约)放到受信目录。也可以从审过的源码运行 `cargo build --release --locked -p hmh-cli`。预编译程序不随仓库分发。

`hmh` 与 `bootstrap.sh --init-uat` 共用退出码。`0` 成功，`1` 通用错误，`2` 缺凭据、非 TTY 或需人工介入，`3` 冲突需确认，`4` 防泄露或安全拦截。`hmh --json` 输出单行回执。

把母库放在业务项目之外的长期目录。在母库根用 Bash 或 Windows Git Bash 运行。以下命令按需单选，替换目标路径。脚本不安装依赖、不初始化 Git、不提交或推送。

```bash
# 仅安装个人配置，--host 可选 codex、claude、antigravity
bash scripts/bootstrap.sh --link --host codex

# Windows 无原生软链权限时
bash scripts/bootstrap.sh --copy-global --host codex

# 仅初始化本人主导的小型原型
bash scripts/bootstrap.sh --target "../my prototype"

# 已有 Git 工作树的公开项目，按需启用规格
bash scripts/bootstrap.sh --target "../demo" --stage mvp --public --with-openspec
```

个人规则分别投影到 `~/.codex/AGENTS.md`、`~/.claude/CLAUDE.md` 或 `~/.gemini/GEMINI.md`。[路线 A](INSTALL.md#全局冲突处理)默认保留冲突，可审差异后增量合并。明确选路线 B 才用 `--replace-global` 逐项备份后替换。不安装时也可提供母库 `skills/<名称>/SKILL.md` 的绝对路径并明确点名。

[Codex 配置参考](config/codex.config.toml.example)只供按需合并。不要把账号、密钥或整个个人配置复制进母库。

## 先找四个逻辑槽位

先读项目指针和文档内容。脚本只探测常见路径，新建 `AGENTS.md` 时写入实际相对路径。命中即原地复用。已有约定、非标准目录、外部存储或多份候选交给 `$tailor` 核实后再决定如何合并。

| 槽位 | 可复用的资产示例 | 缺失时 |
| --- | --- | --- |
| 规格 | `doc/spec/`、`docs/specs/`、`openspec/` | `--with-openspec` 才创建[预设](presets/openspec/config.yaml)和目录 |
| 架构 | `docs/architecture*`、`ARCHITECTURE.md` | `mvp`、`production` 补[架构骨架](templates/ARCHITECTURE.seed.md) |
| 踩坑 | `docs/lessons/`、`LESSONS.md` | 按隐私边界补[经验表](templates/LESSONS.seed.md) |
| 变更日志 | `CHANGES.md`、`docs/changelog.md` | 补[变更日志](templates/CHANGELOG.seed.md) |

## 公开与本地边界

| 场景 | 写入范围 |
| --- | --- |
| 从 0 开始 | 确定项目根与阶段，用 `--target` 补缺。默认 `prototype` |
| 开发中 | 复用现有四槽，保留手写规则。升档可用 `--force` 比对未占用的 `.harness-new`，不提交候选 |
| 存量维护 | `--local-only` 用 `.git/info/exclude` 隔离新增文件，保留团队 `.gitignore` 与已跟踪内容 |
| 外部 PR 客场 | 对母库安装与注入保持零写入，以上游和 `CONTRIBUTING.md` 为准。禁止改忽略项或擅改版本，提交强制 `confirm` |

本人主导的公开仓库使用 `--public`。可分享脱敏的 `AGENTS.md`（含外部 PR 约束）、`ARCHITECTURE.md`、`CHANGELOG.md` 及已确认的主规范。个人 `LESSONS.md`、草稿 `openspec/changes/`、`uat-report/` 必须本地忽略并确认未跟踪。既有共享经验库只作引用，勿写私人记录。

## 大项目文档怎么分层

| 放在哪里 | 写什么 | 什么时候读 |
| --- | --- | --- |
| 根目录 `AGENTS.md` | 阶段、真实命令、架构红线、大改动前置体检和文档指针。种子最多 80 行 | 开始项目任务时 |
| 子目录 `AGENTS.md` | 本域生效范围、职责与入口、局部依赖、2–4 条硬约束及已知雷区。种子最多 40 行 | 进入该子域工作时 |
| 根目录 `ARCHITECTURE.md` | 依赖方向、公共轮子索引、核心域地图和实际架构门禁 | 查边界、复用入口或审架构时 |
| `LESSONS.md` 与 `openspec/` | 真实踩坑以及本次变更的范围、验收与主规范 | 与当前模块或变更相关时 |

子目录约定按需生成，脚本不会遍历项目写入。改子域前主动查看目标路径上的局部指令。`$tailor` 分路径核算合并字节数，以 8 KiB 提醒整理，给 Codex 的 32 KiB 默认上限保留余量。`ARCHITECTURE.md` 按需查阅，不加入自动加载或回退名单。

跨模块、改公开契约或核心依赖、迁移存量前，用 Serena 或本地语言服务追踪上下游。参考[改动前体检流程](docs/change-workflow.md#大改动前体检)给出 10 行以内的体检单。用户确认后写码。

## 日常工作流程

1. **播种**。先核对归属、已有 `AGENTS.md` 和四槽。本人主导且存在缺口时选择项目根和阶段，按需运行脚本。需要比较才加 `--force`。
2. **裁剪、开发与验收**。用 `$tailor` 核实命令、架构索引和局部规则。按[全局铁律第 1 条](global/AGENTS.global.md#三条工程铁律)沿决策树前沿分轮对齐，Agent 自查事实，用户决定取舍，不限总题数。按[变更工作流](docs/change-workflow.md)选 Track，先审 Plan 再写码，微改走快速通道。有界面的功能完成后或发版前，新开黑盒会话执行 `$browser-uat`。
3. **反哺**。迭代结束后用 `$compound-and-prune Mode A` 复盘。真实踩坑放进项目 `LESSONS.md`。只有能说清其他项目在什么条件下也会踩坑，才提出去除私有信息的母库补丁，审过再合入。
4. **修剪**。每两周按需运行 `$compound-and-prune Mode B`。对照实际符号、依赖和近期故障，修剪过期的公共入口索引与子目录规则，归档验收完成的 OpenSpec 变更。无证据不加规则，不自动安排定时任务。

## 六个主动技能

斜杠写法用作工作流简称。下表用 `$` 示意显式点名，按宿主选择技能或给出完整文件路径。

| 工作流 | 可直接使用的提示 |
| --- | --- |
| [/tailor](skills/tailor/SKILL.md) | `$tailor 把项目升到 MVP，只保留能核实的命令，保留人工规则。` |
| [/arch-design](skills/arch-design/SKILL.md) | `$arch-design 设计导出任务模块。先联网看同类实现，讲清边界、日志和成本，等我拍板。` |
| [/arch-audit](skills/arch-audit/SKILL.md) | `$arch-audit 只读体检近 30 天的热点模块，按证据分级，给出候选报告后停止。` |
| [/browser-uat](skills/browser-uat/SKILL.md) | `$browser-uat 按 MVP 验收预发布环境的筛选和导出。用测试账号，逐项给操作路径、截图、Console 和 Network 证据。` |
| [/release-version](skills/release-version/SKILL.md) | `$release-version 核对本次修复，给出版本变化、CHANGELOG、提交和 Tag 草案。` |
| [/compound-and-prune](skills/compound-and-prune/SKILL.md) | `$compound-and-prune Mode A 复盘本轮故障。` 或 `$compound-and-prune Mode B 做双周修剪。` |

## 单轨版本 `vX.Y.Z`

清单写 `X.Y.Z`，Git Tag 与对外统一用 `vX.Y.Z`，只增不退，不复用已发布号。有效改动可按项目 `AGENTS.md` 的 Version SSoT 主动同步并汇报，Monorepo 按发布单元处理。提交单独按 `git_commit_mode` 审查。

文档、修复、小功能和 UI 微调升 `Z`，可向上跳号。除进位外，仅大模块调整或较重大新功能升 `Y`，每次发布原则上只 `Y+1`，同时清零 `Z`。`Y/Z` 各取 `0–999`，满位提示下次进位。`X+1` 需明确同意并清零低位，打 Tag、推送、发布分别授权。详见[版本与 Git 规范](docs/versioning-and-git.md)。

## 按任务选流程，按阶段选验证强度

| 任务 | 路径 | 验收 |
| --- | --- | --- |
| 明确微改或一次性脚本 | Track 0 直接实现 | 针对性检查与 `/diff` |
| 已有模块增量 | Track 1 复用规格体系，单目标变更，明确 Non-goals，审 Plan | `/diff`、`/review`、严格校验、归档 |
| 新项目或新核心模块 | Track 2 查 GitHub，确认设计与分步 Plan | 每步演示并核对契约和维护成本 |

Prototype 先强类型或 Build，再目测主路径。MVP 增加关键失败路径和接口冒烟。两档都禁止主动堆重单测，只为真实踩过的核心故障补极简回归。Production 按发布风险检查兼容、迁移和回滚。

有界面的功能验收在干净会话中点名[浏览器 UAT](skills/browser-uat/SKILL.md)。只带脱敏入口、测试角色和验收标准，使用隔离浏览器。按档位核对双视口、Console 与 Network。只保留脱敏证据，缺少[验收条件](INSTALL.md#验收助手契约)时阻断。无界面的项目用真实请求或任务结果验收。

[日志规范](docs/logging-standard.md) 适用于中大型项目、MVP、Production 和所有 Track 2 的架构评审。业务记录状态变化，系统切面收敛慢请求、异常、超时和启停，按链路 ID 关联。探活和静态资源静默，所有输出集中脱敏。Track 0 无需日志框架。

## 技术栈示例

| 场景 | 首选参考 | 核实后可用的轻验证 |
| --- | --- | --- |
| Web 与交互 | TypeScript、React、Tailwind CSS、shadcn/ui、pnpm。内容与 SEO 看 Next.js，工具与强交互看 TanStack Start 或 Vite。轻量 TS API / MCP 看 Hono | `pnpm exec tsc --noEmit`、已有 `pnpm run build`、浏览器主路径 |
| AI、数据与重逻辑 | 强类型 Python、FastAPI、Pydantic、uv、Ruff，按项目选择 pyright 或 mypy | `uv run ruff check .`，再选 `uv run pyright` 或 `uv run mypy <源码目录>`，本地请求冒烟 |

双端项目优先从实际 OpenAPI 契约自动生成 TS 客户端，检查生成差异后跑前端类型门禁。生成器和命令从仓库核实，避免手改生成物。以上示例不会注入成固定依赖。

## 维护母库

改动[安装脚本](scripts/bootstrap.sh)、[根 AGENTS](templates/AGENTS.md)、[子目录 AGENTS](templates/AGENTS.subdir.seed.md)或技能后，在母库根核对语法、数量和体积。

```bash
bash -n scripts/bootstrap.sh
set -- skills/*/SKILL.md
test "$#" -eq 6
wc -lc global/AGENTS.global.md templates/AGENTS*.md "$@"
```

校验六份 frontmatter 的名称、描述和显式调用策略。用临时项目分别跑三个档位，核对四槽复用、指针、重复执行和忽略规则。另用临时用户目录测试三宿主保留冲突、复制、链接和备份。检查工作区与暂存差异，包含新增文件。

需要复核 OpenSpec 时，在临时项目注入 `--with-openspec`。安装有对应 CLI 时运行 `openspec lifecycle actions` 检查五个钩子，再按变更手册走一次归档。预设已用 OpenSpec 2.4.2 验证，旧版缺少钩子命令时由代理按手册执行。脚本不会安装 CLI。
