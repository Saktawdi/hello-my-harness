# 变更工作流

**Track 决定怎么做，阶段决定验证多深。** 先读项目约定、`LESSONS.md`、当前分支和本次涉及的文件。一次交付只解决一个能说明验收结果的目标。

| 路径 | 怎么识别 | 最小交付 |
| --- | --- | --- |
| Track 0 · 快速通道 | 一次性脚本、文案或样式微调、原因和修法都明确的单点修复 | 改动、针对性检查、`/diff` |
| Track 1 · Brownfield | 存量功能、复杂 Bug、局部重构 | 单目标 OpenSpec 变更、审过的 Plan、实现、验证、归档 |
| Track 2 · Greenfield | 新项目、新核心模块、重新划定核心职责 | `$arch-design` 调研与轻量方案、人类定案、分步交付 |

一个已有页面换按钮文案走 Track 0，给已有导出加筛选走 Track 1，首次设计可复用的导出任务服务走 Track 2。发现要改契约、迁移数据或跨模块扩展时，先重新定级并与用户对齐。

## 大改动前体检

Track 1 / 2 涉及跨模块、公开契约、核心依赖或存量迁移时，在审 Plan 前完成体检。沿目标目录的指令链阅读局部约定，参考已有的 `ARCHITECTURE.md` 并按实际代码核对依赖方向与公共入口。

有 Serena 时，先确认已激活目标仓库。用 `find_symbol` 定位定义，用 `find_referencing_symbols` 查上游调用方，适用时用 `find_implementations` 查下游实现，再从定义追踪依赖。也可用 Serena 中可用的等价接口或本地语言服务。没有索引或索引不全时，沿实际导入、导出、动态注册及配置人工核对，注明未核实的路径和影响。

按[根种子中的体检单](../templates/AGENTS.seed.md#大改动前置体检)用 10 行以内记录目标、证据、复用与隔离、涉及目录、验证和回退。体检单可并入同一次 Plan 确认。未获确认先停在勘查与设计，Track 0 保持快速通道。

## Track 0 · 直接做

确认边界清楚且可局部验证。读相邻代码，完成最小改动，目测或跑一次真实输入，检查 `/diff`。免 OpenSpec、架构稿和重测试。脚本保持简洁输出，已有服务沿用现有日志切面。

## Track 1 · 一个目标，一次变更

1. **对齐**。把交付粒度、现象与预期、受影响的入口和契约、验收场景、Non-goals 讲清楚，歧义先问。复杂故障先取得复现证据。新依赖和疑难排错先检索 GitHub 及对应版本文档。
2. **开变更**。在项目根查 `openspec list` 与 `openspec list --specs`，复用同目标的活动变更，确认主规范位置。若项目尚未使用 OpenSpec，按 [README](../README.md) 注入预设。CLI 不可用时先给出计划草稿，说明缺口，不能把草稿当作已建变更。
3. **写 Plan**。按 `openspec instructions` 提供的模板写短提案、差量规范、设计与任务清单。提案必须写目标、影响和显式 Non-goals。规范描述可观察的 WHEN/THEN 场景。复用现有能力路径，纯内部重构没有行为增量时遵照当前 schema 的无增量机制，勿编造需求。
4. **先审再写**。向用户展示最少步骤、关键取舍、风险、验证与回退。中大型或 MVP / Production 复用已确认的[日志设计](logging-standard.md)，缺失时先用 `$arch-design` 补齐相关部分。用户确认 Plan 后再逐项实现，完成一项标一项。新增目标另开变更。
5. **复核与归档**。按阶段验证，`/diff` 查范围、遗漏和意外文件，`/review` 查行为回归、契约、并发、异常和维护成本。涉及界面功能时按下文执行浏览器验收。修正问题，核实任务、验收和差量后严格校验。仅归档已完成且无冲突的指定变更，检查主规范与活动列表。

以下命令以“给现有导出加状态筛选”为例。替换变更 ID，分阶段执行。`status` 只能说明材料就绪程度，不能代替实现验收。

```bash
change=filter-export-by-status
openspec new change "$change"
openspec status --change "$change"
openspec instructions proposal --change "$change"
# 按 status 指引，分别获取 specs、design、tasks 的 instructions 并完成文档。
# 例外范围包含“不改文件格式、不引入队列”。在这里请人审 Plan。
```

完成实现、验证和两轮审查后再执行下列步骤。前一步失败即停止，保留现场。禁止用跳过校验、强行勾选任务或批量归档来清空列表。

```bash
openspec validate "$change" --strict &&
  openspec archive "$change" &&
  openspec validate --all --strict &&
  openspec list
```

[轻量预设](../presets/openspec/config.yaml) 提供创建前、实现前后、归档前后五个钩子。用 `openspec lifecycle actions` 查指令。由代理在对应时点执行检查，`mode: auto` 不授予写代码、提交或推送的权限。仅运行普通 CLI 命令时、旧版本没有 `lifecycle` 时，按上述步骤手动执行同等检查。

## Track 2 · 先做架构决策

1. 对齐首条用户路径、当前规模、运行环境、成本约束和 Non-goals。调用 `$arch-design`，联网搜成熟 GitHub 项目，找具体模块、交互与契约依据。结合 DeepWiki 与 Context7 验证版本。离线只列待查项，恢复调研后定案。
2. 用一页讲清模块职责、依赖方向、藏在接口后的复杂度、数据流和错误契约。比较维护与上手成本，说明放弃方案的代价、回退点以及日志切面、脱敏与链路传播。同步起草 `ARCHITECTURE.md` 的依赖方向和公共入口等四张表，按需写中大型子域的局部约定。Prototype 也要做最小设计，无需为写设计先装框架。
3. 给出第一条可独立演示的路径和后续分步 Plan。**用户拍板后才编码**。每一步按当前阶段验证、`/diff` 和 `/review`。已有 OpenSpec 的项目按单目标管理、验收和归档。新项目稳定后的增量转入 Track 1。

## 验证与复盘

| 阶段 | 优先做 | 增加验证的依据 |
| --- | --- | --- |
| Prototype | 真实强类型或 Build，目测主路径，非 UI 跑一次真实输入 | 已发生的核心故障，留一个最小复现 |
| MVP | 受影响的类型与 Build、关键成功与失败路径、跨端契约差异 | 仅给踩过的核心链路补最小回归 |
| Production | 保留既有 CI，按风险加兼容、权限、迁移和回滚检查 | 结合故障影响、可恢复性与变更范围选择专项验证 |

原型与 MVP 禁止主动堆重单测、覆盖率指标或大型测试设施。开发中界面用 Playwright 或浏览器目测冒烟，后端看真实请求或任务结果。没有快捷指令时查 `git diff`、`git diff --cached` 与未跟踪文件，再从用户和维护者视角各审一次。报告未能验证的部分。

涉及分层或契约的变更，按影响范围执行 `ARCHITECTURE.md` 中已核实的机械门禁和现有 CI 检查。没有对应命令时标明缺口，并按实际依赖与公开契约复核。

有界面的功能完成后或发版前，新开干净会话执行 [$browser-uat](../skills/browser-uat/SKILL.md)。用隔离浏览器从用户界面按阶段取证，核对 Console 与 Network 门禁。有 OpenSpec 的变更先记录验收结果，`BLOCKED` 的变更待复验通过后再归档。

确有教训时用 `$compound-and-prune` Mode A 提炼，一条规则对应一次真实问题。双周用 Mode B 清理失效项与遗漏归档。需要发版才走[双轨版本流程](versioning-and-git.md)。
