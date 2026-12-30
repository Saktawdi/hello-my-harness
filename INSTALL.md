# 安装 hello-my-harness

把仓库的 GitHub 链接或本页链接连同下面这句话交给有本地文件权限的 Codex、Claude Code / Desktop 或 Antigravity。

> 请按仓库根目录的 INSTALL.md 为当前宿主安装 hello-my-harness。先核对来源、用户目录和已有配置，采用路线 A。只装个人规则和六个显式技能，保留冲突并列出差异。不要改当前业务仓库。完成后核验安装位置，说明生效方式与回退方法。

## 给安装 Agent 的步骤

1. 核对用户指定的仓库、分支或提交。优先复用可信的本地副本，检查工作区差异。新装时用用户给出的克隆地址，将母库放在业务项目之外的长期目录。地址、宿主或覆盖范围无法确定时先对齐。不要直接执行远端脚本。
2. 进入母库根，读 [README](README.md)、[全局约定](global/AGENTS.global.md) 和 [脚本](scripts/bootstrap.sh)。确认 Git、Bash、`HOME` 与实际宿主目录。Windows 用 Git Bash，核对 `HOME` 与 `%USERPROFILE%` 指向同一用户。路径有空格请加引号。
3. 对照下表检查已有普通文件、目录、软链及其目标。按用户选择执行一条安装路线。只安装指定宿主。未要求项目初始化时，**不传 `--target`**。
4. 逐项核对 `keep`、`link`、`copy` 和 `backup` 输出。检查规则内容或链接目标、六个 `SKILL.md` 及其引用。新开本地代码会话核实实际加载的规则和可点名的技能。报告已装、跳过、备份和未验证项。无宿主访问权限时只报告文件检查结果。

```bash
# 仅当需要新副本时，先把 REPO_URL 设为核对过的 GitHub 克隆地址
git clone -- "${REPO_URL:?请先指定仓库地址}" "$HOME/.hello-my-harness/repo"
cd "$HOME/.hello-my-harness/repo"
bash -n scripts/bootstrap.sh
bash scripts/bootstrap.sh --help
```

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
- `--public` 保护个人 `LESSONS.md`、`openspec/changes/` 和 `uat-report/`。共享经验库仅作引用。`--local-only` 排除本次新增的种子，保留已有团队文件，不与全局安装或 `--force` 合用。两者都不改团队 `.gitignore`。按[公开与本地边界](README.md#公开与本地边界)复查 `git status --short` 与 `git check-ignore -v`。

## 验收助手契约

Phase 0 只定义外部单文件程序 `~/.hello-my-harness/bin/hmh` 的调用方式。Windows 使用 `%USERPROFILE%\.hello-my-harness\bin\hmh.exe`。母库不含实现，不下载、编译或安装程序。下文 `hmh` 仅指用户已核实来源的固定绝对路径。缺程序、未核实来源或不能保证隔离时，对应验收标 `BLOCKED`，禁止搜索项目内同名程序或回退到明文。

在**项目根**确认 `git ls-files -- uat-report` 无输出，`git check-ignore -v -- uat-report/` 命中根 `.gitignore` 或 `.git/info/exclude` 中直接忽略整个目录的规则。缺失时经授权添加 `/uat-report/` 再检查。用户级忽略及只匹配子项的 `uat-report/*` 都不够。遇到已跟踪产物、路径越界、软链或未忽略则拒绝初始化。

```bash
# 从母库根启动，只做验收初始化。Monorepo 用 <app>-<journey-slug>
bash scripts/bootstrap.sh --target "../demo" --init-uat shop-checkout
```

脚本只调用 `init`，屏蔽其输出，复查隔离与 `uat-report/active/<journey-slug>/` 后，在 `uat-report/` 顶层放两个各三行的 `uat-vault.cmd` 和 `uat-vault.sh`。它们只切换到项目根并转发非敏感参数及退出码。Agent 直接调用受信全局路径。无验收授权时不执行本节。

| 命令 | 契约 |
| --- | --- |
| `hmh uat init --journey <slug>` | 复核工作树及忽略规则，准备独立轮次。已有活动旅程先确定续跑或归档 |
| `hmh uat request --journey <slug>` | 在本机受信界面请求测试环境与角色授权，选择 `totp` 或人工接管 |
| `hmh uat status --journey <slug>` | 只报告状态枚举 |
| `hmh uat edit --journey <slug>` | 用户在受信界面录入或更新，Agent 不观察 |
| `hmh uat inject --journey <slug>` | 只用于已授权来源与隔离会话，`totp` 留在受信端 |
| `hmh uat wait-login --journey <slug>` | 人工接管时停止浏览器操作，等待用户完成 |
| `hmh uat redact --journey <slug>` | 受信端内存中脱敏并复核，仅保存通过检查的成品 |
| `hmh uat archive --journey <slug> --keyword <简短关键词>` | 复检后归档到 `uat-report/archive/<简短关键词>-<YYYYMMDD>-<HHMMSS>/`。冲突或失败保留活动目录 |

外部程序以 `git rev-parse --git-common-dir` 的规范化真实绝对路径派生不透明的 `repo_id`。同仓库 Worktree 共享用户目录下的加密存储，独立克隆分开。授权、会话与报告按工作树和旅程隔离。不得把密文、程序本体、配置、登录态或密钥放进报告目录。

**三道防泄露铁门**适用于所有命令和异常路径。

1. 凭据只进受信输入端，禁止经消息、参数、环境变量、剪贴板、文件或日志传递。程序物理禁用明文输出与导出开关，输出仅准固定状态、错误码或安全相对路径。
2. 授权前至登录结束全程停采，关闭截图、录屏、快照、DOM、Console、Network 及追踪。人工接管期间停止浏览器操作。恢复前丢弃登录期缓冲。
3. 画面、诊断和报告先在受信端内存中脱敏，通过后才能落盘或展示。脱敏失败禁止写入和归档。完整流程见 [$browser-uat](skills/browser-uat/SKILL.md)。

| 退出码 | 处理 |
| --- | --- |
| `0` | 当前命令成功，仍须独立核对验收结果 |
| `10` | 待人工，交还控制，只允许 `status` 或 `wait-login` |
| `20` | 取消或超时，停止本轮 |
| `30` | 安全拒绝，停止并排查隔离条件 |
| `40` | 依赖缺失或执行错误，停止并报告缺口 |
| 其他 | 一律阻断，初始化脚本转为 `40` |
