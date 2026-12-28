# my-codex-harness

个人 Codex 工程母库。把稳定偏好放在全局，把真实命令和边界留在项目，只有经过验证、换个项目依然有用的经验才回到母库。

**从一个项目开始**。在母库根目录打开 Git Bash 或 Bash，先将 `../demo` 换成目标项目路径。以下命令适合需要 OpenSpec 的存量项目。

```bash
bash scripts/bootstrap.sh --target ../demo --stage mvp --with-openspec
```

脚本向目标写入可编辑的 `AGENTS.md`、`LESSONS.md`、`CHANGELOG.md`，MVP / Production 另注入 `ARCHITECTURE.md`，可选注入 `openspec/`。不带 `--link` 就不会碰个人目录。它不安装依赖、不改 Codex 配置、不初始化项目 Git、不提交或推送。

## 安装与选择范围

将母库放在长期保留的目录。需要从私有仓库安装到新机器时，登录有权限的 GitHub 账号，在目标父目录执行 `gh repo clone my-codex-harness`，再进入 `my-codex-harness`。已有本地副本可直接使用。Windows 使用 Git Bash，路径写作 `/d/project/...` 或 `D:/project/...`，有空格就加引号。

### 只给项目播种

```bash
# 新的小型原型，默认阶段为 prototype
bash scripts/bootstrap.sh --target "../my prototype"

# 升档时生成可比对的候选。手工合并有价值的差异，保留项目自己的事实。
bash scripts/bootstrap.sh --target ../demo --stage production --with-openspec --force
```

| 参数 | 行为 |
| --- | --- |
| `--target DIR` | 明确项目根目录，缺失时创建。目标已有文件默认显示 `keep` |
| `--stage prototype\|mvp\|production` | 渲染阶段。MVP / Production 写入分层日志提醒，并为缺少 `ARCHITECTURE.md` 的项目注入骨架。已有项目升档用 `$tailor` 合并 |
| `--with-openspec` | 在新项目放入[轻量预设](presets/openspec/config.yaml)、`specs/` 和 `changes/`。既有配置和外部存储指针保持原状 |
| `--force` | 只为内容不同的普通文件生成同名 `.harness-new` 候选，原文件、软链、已有候选都保留。比对后自行处理候选，不要提交它们 |
| `--link` | 显式安装个人软链。可单独运行，也可与项目注入合用。`--force` 不替换软链 |

没有安装软链时，在目标项目的 Codex 对话中直接说明“请读取母库绝对路径下的 `skills/tailor/SKILL.md`，按它校准当前项目”。其他技能也可按路径调用。

### 可选的个人安装

先看[全局约定](global/AGENTS.global.md)，确定需要长期启用后再在母库根执行 `bash scripts/bootstrap.sh --link`。该命令只创建以下缺失的链接。

- `~/.codex/AGENTS.md` 指向 `global/AGENTS.global.md`。
- `~/.agents/skills/` 下逐个链接 `skills/` 中含 `SKILL.md` 的目录，新增技能也会自动发现。已有同名路径及其他技能保留。技能里的相对引用以母库中的真实 `SKILL.md` 所在目录为准。

同名文件即使为空也保留。需要合并时先审差异并妥善保存原件，再处理同名路径。Windows 缺少原生软链权限会报错，此时可直接按路径用技能。迁移或卸载时先核实每个链接的实际目标，只解除本次创建的链接，保留源文件与已有目录。若使用自定义 `CODEX_HOME`，请手动核对全局指令位置，脚本按默认目录安装。

[配置参考](config/codex.config.toml.example) 逐段合并即可。Context7、DeepWiki、Playwright 默认关闭，Chrome DevTools 和 Serena MCP 默认保留为注释。按需启用后用 `codex mcp list` 核对。用 [Serena](https://oraios.github.io/serena/02-usage/030_clients.html#codex-cli-and-via-chatgpt-app) 前确认激活了目标仓库，再查符号与引用。Profile 和 Magpie 只提供注释示例。不要把本机密钥、登录数据或整个个人配置放进母库。

## 大项目文档怎么分层

| 放在哪里 | 写什么 | 什么时候读 |
| --- | --- | --- |
| 根目录 `AGENTS.md` | 阶段、真实命令、架构红线、大改动前置体检和文档指针。种子最多 80 行 | 开始项目任务时 |
| 子目录 `AGENTS.md` | 本域生效范围、职责与入口、局部依赖、2–4 条硬约束及已知雷区。种子最多 40 行 | 进入该子域工作时 |
| 根目录 `ARCHITECTURE.md` | 依赖方向、公共轮子索引、核心域地图和实际架构门禁 | 查边界、复用入口或审架构时 |
| `LESSONS.md` 与 `openspec/` | 真实踩坑以及本次变更的范围、验收与主规范 | 与当前模块或变更相关时 |

子目录约定按需生成，脚本不会遍历项目写入。[Codex 自动发现](https://learn.chatgpt.com/docs/agent-configuration/agents-md)的是项目根到当前工作目录的指令链。从仓库根启动时，改子域前仍应主动查看目标路径上的局部指令。`$tailor` 分路径核算合并字节数，默认以 8 KiB 提醒整理，给 32 KiB 的默认上限保留余量。`ARCHITECTURE.md` 按需查阅，不加入自动加载或回退名单。

跨模块、改公开契约或核心依赖、迁移存量前，用 Serena 或本地语言服务追踪上下游。参考[改动前体检流程](docs/change-workflow.md#大改动前体检)给出 10 行以内的体检单。用户确认后写码。

## 日常四阶段飞轮

1. **播种**。选择项目根和阶段，运行一次脚本。存量项目有自己的 `AGENTS.md` 时先读原文。需要比较才加 `--force`。
2. **裁剪、开发与验收**。在项目里调用 `$tailor`，最多回答三题，核实真实命令、架构索引与局部规则。按[变更工作流](docs/change-workflow.md) 选择 Track。先审 Plan 再写码，微改走快速通道。有界面的功能完成后或发版前，新开黑盒会话执行 `$browser-uat`。发版时按[双轨版本与 Git 规范](docs/versioning-and-git.md) 准备变更。
3. **反哺**。迭代结束后用 `$compound-and-prune Mode A` 复盘。真实踩坑放进项目 `LESSONS.md`。只有能说清其他项目在什么条件下也会踩坑，才提出去除私有信息的母库补丁，审过再合入。
4. **修剪**。每两周按需运行 `$compound-and-prune Mode B`。对照实际符号、依赖和近期故障，修剪过期的公共入口索引与子目录规则，归档验收完成的 OpenSpec 变更。无证据不加规则，不自动安排定时任务。

## 五个技能

斜杠写法用作工作流简称。安装后，在 Codex CLI 用 `/skills` 选择或在提示中用 `$` 点名。未安装时按上面的方式提供完整文件路径。

| 工作流 | 可直接使用的提示 |
| --- | --- |
| [/tailor](skills/tailor/SKILL.md) | `$tailor 把项目升到 MVP，只保留能核实的命令，保留人工规则。` |
| [/arch-design](skills/arch-design/SKILL.md) | `$arch-design 设计导出任务模块。先联网看同类实现，讲清边界、日志和成本，等我拍板。` |
| [/browser-uat](skills/browser-uat/SKILL.md) | `$browser-uat 按 MVP 验收预发布环境的筛选和导出。用测试账号，逐项给操作路径、截图、Console 和 Network 证据。` |
| [/release-version](skills/release-version/SKILL.md) | `$release-version 检查本次修复，产品版不变。给出版本映射、提交和 Tag 草案。` |
| [/compound-and-prune](skills/compound-and-prune/SKILL.md) | `$compound-and-prune Mode A 复盘本轮故障。` 或 `$compound-and-prune Mode B 做双周修剪。` |

## 按任务选流程，按阶段选验证强度

| 任务 | 路径 | 验收 |
| --- | --- | --- |
| 明确微改或一次性脚本 | Track 0 直接实现 | 针对性检查与 `/diff` |
| 已有模块增量 | Track 1 单目标 OpenSpec，明确 Non-goals，审 Plan | `/diff`、`/review`、严格校验、归档 |
| 新项目或新核心模块 | Track 2 查 GitHub，确认设计与分步 Plan | 每步演示并核对契约和维护成本 |

Prototype 先强类型或 Build，再目测主路径。MVP 增加关键失败路径和接口冒烟。两档都禁止主动堆重单测，只为真实踩过的核心故障补极简回归。Production 按发布风险检查兼容、迁移和回滚。

有界面的功能验收在干净会话中执行 [浏览器 UAT](skills/browser-uat/SKILL.md)。只带目标 URL、测试账号和需求或 OpenSpec 验收标准，使用隔离浏览器。按档位走完必查项，保存双视口截图和诊断结果。只有通过门禁并提供真实证据才能放行。无界面的项目继续用真实请求或任务结果验收。

[日志规范](docs/logging-standard.md) 适用于中大型项目、MVP、Production 和所有 Track 2 的架构评审。业务记录状态变化，系统切面收敛慢请求、异常、超时和启停，按链路 ID 关联。探活和静态资源静默，所有输出集中脱敏。Track 0 无需日志框架。

## 技术栈示例

| 场景 | 首选参考 | 核实后可用的轻验证 |
| --- | --- | --- |
| Web 与交互 | TypeScript、React、Tailwind CSS、shadcn/ui、pnpm。内容与 SEO 看 Next.js，工具与强交互看 TanStack Start 或 Vite。轻量 TS API / MCP 看 Hono | `pnpm exec tsc --noEmit`、已有 `pnpm run build`、浏览器主路径 |
| AI、数据与重逻辑 | 强类型 Python、FastAPI、Pydantic、uv、Ruff，按项目选择 pyright 或 mypy | `uv run ruff check .`，再选 `uv run pyright` 或 `uv run mypy <源码目录>`，本地请求冒烟 |

双端项目优先从实际 OpenAPI 契约自动生成 TS 客户端，检查生成差异后跑前端类型门禁。生成器和命令从仓库核实，避免手改生成物。以上示例不会注入成固定依赖。

## 维护母库

项目种子见[根 AGENTS](templates/AGENTS.seed.md)、[子目录 AGENTS](templates/AGENTS.subdir.seed.md)、[ARCHITECTURE](templates/ARCHITECTURE.seed.md)、[LESSONS](templates/LESSONS.seed.md)和 [CHANGELOG](templates/CHANGELOG.seed.md)。改动[注入脚本](scripts/bootstrap.sh)或模板后，在母库根执行以下轻检查。

```bash
bash -n scripts/bootstrap.sh &&
  test "$(wc -l < templates/AGENTS.seed.md)" -le 80 &&
  test "$(wc -l < templates/AGENTS.subdir.seed.md)" -le 40 &&
  wc -l templates/*.seed.md
```

在临时项目分别注入三个档位，核对只有 MVP / Production 新建 `ARCHITECTURE.md`。再用已有文件的临时目标复跑，检查原件保留。显式 `--force` 只产生供比较的 `.harness-new` 候选。

需要复核 OpenSpec 时，在临时项目注入 `--with-openspec`。安装有对应 CLI 时运行 `openspec lifecycle actions` 检查五个钩子，再按变更手册走一次归档。预设已用 OpenSpec 2.4.2 验证，旧版缺少钩子命令时由代理按手册执行。脚本不会安装 CLI。
