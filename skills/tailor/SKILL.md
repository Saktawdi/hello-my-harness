---
name: tailor
description: 仅在用户点名 $tailor 或 /tailor 时，识别项目归属与文档槽位，复用已有资产，裁剪项目约定并核实命令和指令体积。
---

# 裁剪项目约定

仅响应用户点名。先只读核实项目根、归属、公开范围、实际分支与 Git 差异。读上游规范、`CONTRIBUTING.md`、各层约定、README、CI、锁文件、清单、入口与契约。跳过依赖、产物和凭据。查清软链指向，不经项目写到母库或宿主目录。

## 先定场景，再探测四槽

| 场景 | 写入边界 |
| --- | --- |
| 从 0 开始 | 确认目标与档位，按需播种。小型 Prototype 不强建架构表，规格按需启用。 |
| 开发中 | 先读已有规则与四槽，沿用原结构。只补授权缺口，已有约定先给合并差异。 |
| 存量维护 | 用 `--local-only`，只为本轮新增文件写 `.git/info/exclude` 并验证，不动已跟踪内容和团队 `.gitignore`。 |
| 外部 PR 客场 | 非本人主导时立即切换为零写入。以上游和 `CONTRIBUTING.md` 为最高项目约束，只在会话中报告。禁止运行安装、改忽略项、注入文件或擅改版本。任何分支强制 `confirm`，先审差异再提交。 |

写入前按项目指针、目录索引、文件内容和引用关系核实四槽。下列是候选位置，不限于固定文件名。

| 槽位 | 等价资产示例 | 缺失且获准时 |
| --- | --- | --- |
| 规格 | `doc/spec/`、`docs/specs/`、`specs/`、`openspec/` 或外部存储指针 | 按需 `--with-openspec` |
| 架构 | `docs/architecture*`、`doc/architecture/`、`ARCHITECTURE.md` | MVP / Production 用架构骨架 |
| 踩坑 | `docs/lessons/`、`doc/lessons.md`、`LESSONS.md` | 按隐私边界创建本地记录 |
| 变更日志 | `docs/changelog.md`、`CHANGELOG.md`、`CHANGES.md` | 建立 `CHANGELOG.md` |

命中即原地复用，将四槽的相对路径写入项目 `AGENTS.md`，缺项标明未启用。已有文件先提交合并建议，批准后再改。多个候选冲突、存在未识别的等价资产或指针失效时，暂停对应写入，勿用脚本另建一套。

**公开仓库**。可分享脱敏的 `AGENTS.md`（保留外部 PR 约束）、`ARCHITECTURE.md` 与 `CHANGELOG.md` 或其等价资产。个人 `LESSONS.md`、草稿 `openspec/changes/`、`uat-report/` 必须本地忽略。按实际路径用 `git rev-parse --git-path info/exclude` 找本地排除表，`git ls-files` 查已跟踪内容，`git check-ignore -v` 查有效规则。已跟踪不能靠忽略隐藏，不写个人内容、不改索引。共享经验库只引用，私有内容留在会话中。外部 PR 不做任何安装或排除写入。

## 对齐后裁剪

1. **分轮对齐**。按[全局铁律第 1 条](../../global/AGENTS.global.md#三条工程铁律)自查事实，只问当前 Frontier 上独立且必答的取舍。选项编号并附 `➡️ 推荐` 与理由，按答复继续，复述阶段、路径、范围、Non-goals 和验收条件，确认后再写。
2. **填写项目决策**。核对 `git_commit_mode`，保留已有授权，未明确时用 `confirm`。按发布单元填写 Version SSoT，列清权威清单路径、字段、派生文件和同步命令。Monorepo 标明统一或独立发版。缺来源标待核实，不造版本。
3. **校准命令**。逐条对应到配置文件、脚本名与工作目录。优先已有的项目命令，记录验证过、仅查到定义和缺失三种状态。多包仓库指明从哪一层运行。没有项目代码时保留最小目标与待定项，可建议用户点名 `$arch-design`，不凭空创建脚手架。
   - Web 候选为 pnpm、TypeScript、React、Tailwind CSS、shadcn/ui。内容和 SEO 看 Next.js，交互工具看 TanStack Start 或 Vite，小型 TS API/MCP 看 Hono。确认项目有 tsc 和适用配置再采用 `pnpm exec tsc --noEmit`。有专用脚本或项目引用时遵循仓库。
   - AI / 数据后端候选为 uv、FastAPI、Pydantic、Ruff，类型检查按已有配置选 pyright 或 mypy。双端确认 OpenAPI 导出、TS 客户端生成脚本和差异检查。偏好只作线索，不驱动迁移。
4. **分层裁剪**。按[根骨架](../../templates/AGENTS.md)保留档位、真实命令、架构红线、大改动前的符号引用追踪与 10 行以内的《改动前体检单》、四槽指针。将任务范围、Non-goals 与验证细节放在计划或变更中。全局约定只装在宿主用户目录，严禁放入业务项目 `.codex/`。
   - 有界面的项目核实冒烟入口，交付时提示功能完成后或发版前新开黑盒会话执行 `$browser-uat`，按档位留存截图与 Console、Network 证据。
   - 普通 Prototype 只要求输出简洁、无敏感信息，不强制框架。Track 2 或中大型项目仍在架构阶段明确日志设计。Track 0 不引入框架。
   - **MVP / Production 自动写入**一条结合项目入口的日志提醒。按母库 [日志规范](../../docs/logging-standard.md) 区分 `business` 业务跃迁与 `system` 入口切面，透传 `request_id` / `trace_id`，统一脱敏。探活与静态资源静默，关闭逐条 URL 输出，正式代码禁散落 `console.log` / `print`。未知的中间件位置标待核，缺方案先补设计。把关键约束直接写入项目，避免失效的母库相对链接。
5. **校准架构**。大项目或进入 MVP / Production 时，按架构指针检查缺失、占位和过期项。用符号定义、引用、实际目录和 CI 核对依赖方向、公共轮子唯一入口、业务域和机械门禁。按[四表骨架](../../templates/ARCHITECTURE.seed.md)给出增量差异，只应用授权改动，缺依据标待核。
6. **检查局部规则**。仅当中大型子域有独立约束时，按[子目录骨架](../../templates/AGENTS.subdir.seed.md)建议下沉到本域 `AGENTS.md`，同步架构地图。检查同目录覆盖文件和上级约定，避免重复、冲突或写入不会生效的文件。

## 检查指令体积

1. 记录实际行数，以根文件 80 行、子目录文件 40 行为裁剪目标。确认 Codex 生效的项目根和配置。对当前工作目录和含候选指令文件的各目录，分别计算从项目根经过所有中间层到该目录的指令体积。没有识别到项目根时只检查该启动目录。
2. 每层按 `AGENTS.override.md`、`AGENTS.md`、已配置的 `project_doc_fallback_filenames` 查找，最多计入一个文件。遇到空白覆盖文件时核对实际加载来源，不能假定同目录的下一个文件已生效。用 `wc -c <path>` 实测文件字节数，Windows PowerShell 用 `(Get-Item -LiteralPath '<path>').Length`。可为相邻文件间预留两个换行字节。`ARCHITECTURE.md` 按需查阅，若被配置为回退文件要提示并按实际加载计入。
3. 对照 `project_doc_max_bytes`（默认 32 KiB），以 8 KiB 为整理提醒。有效上限更低且大于零时，按其四分之一提醒。指令未启用时注明原因。超出目标优先去重、把长说明移到按需文档，再复测。不得为达标删除人工规则或调高上限。无法核实的配置、未覆盖目录或仍超出目标的路径明确列出。
4. 交付时报告场景、四槽命中、忽略依据、阶段、提交模式、命令来源、缺口与 `/diff`，列出最大路径及逐文件行数、字节数、合计和余量。只改授权的项目文档，按[里程碑提交规范](../../docs/versioning-and-git.md#提交与分支)审查，不提交本地文件。
