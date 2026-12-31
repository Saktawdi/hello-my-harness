# v0.1.4 UAT 与项目元数据 API

所有核心接口属于 `hmh_core::Engine`，接受值并返回值，不读取终端。调用端负责取得用户对审批、Key 元数据变更和备份恢复的明确确认。CLI 的敏感输入与审批强制本地 TTY，无口令参数或环境变量通道。维持退出码 0 / 1 / 2 / 3 / 4，JSON 回执不包含凭据值。

## 项目元数据

`project_update(path, project::Update)` 返回更新后的 `Project`。可选 `stage`、`mode`、`version_ssot`；`clear_version_ssot=true` 显式清空来源，与设置来源互斥。传入最近读取的完整 `Project` 作为 `expected`，可使过期的桌面编辑返回 `ERR_DRIFT_CONFLICT`。注册表中的扩展字段保留，复用稳定 `.lock`、原子替换与文件快照冲突检查。

接口仅改注册表，受管文档与 Git 排除规则按既有升级流程处理。CLI 为 `hmh project update [PATH] [--stage prototype|mvp|production] [--mode new|existing|local-only|guest] [--version-ssot <来源> | --clear-version-ssot]`，至少提供一个修改。

## 仓库身份与 Vault

所有 UAT 接口将 `cwd` 解析为 Git 工作树根。普通目录、裸仓或损坏的 Git 元数据不再回退到独立目录会话。仓库身份来自规范化的绝对 `git-common-dir`，同仓各 worktree 共享密文；submodule 使用自己的公共 Git 目录。重建 worktree 不改变公共目录时继续使用原 Vault，证据与授权仍按当前工作树隔离。调用 Agent 必须始终传根目录 `--cwd`。

现有稳定 sidecar `.hello-my-harness/.lock` 使用系统跨进程 advisory lock；所有 Vault、声明、授权历史的读改写共用该锁。注入与吊销也串行化；等待人工登录时释放锁，保存前重新核对授权。数据文件通过临时文件刷新、原子替换和原始快照检查保存，不能锁住随替换而变化的 JSON inode。

Vault v2 用 HKDF-SHA256 从系统钥匙串的 256 位主密钥派生仓库、凭据名和用途独立的密钥域；凭据、授权及登录状态使用不同用途。AES-256-GCM 的 AAD 包含密文版本、`repo_id`、Key、类型与绑定 `origin`。每次重加密从系统 CSPRNG 生成新的 96 位 Nonce；不同记录还具有独立派生密钥。随机 Nonce 的唯一性为概率保证，不使用时间戳或固定 Nonce。

v1 继续使用原算法与原 AAD 只读解密；新增或修改密文时，在内存中完整验证并迁移该文件内所有记录，然后一次原子保存 v2。认证失败时保留旧文件。删除单条不需要解密或轮换剩余记录。旧版浏览器授权缺少提案 ID / 原始 CDP 元数据时返回 `AUTHORIZATION_REAPPROVAL_REQUIRED` 并重新入队，用户核准即可，凭据无须重输。v2 写入后 v0.1.3 不能读取；降级前保留受保护备份，不删除钥匙串条目来强行重建。

## Key 提案与免重输变更

`uat::Request` 增加可选 `origin`；旧 JSON 声明兼容省略该字段。`uat_request(cwd, key, request)` 可重新提出同名 Key 的类型或来源，声明本身不改变明文或授权。Rust 构造器需补 `origin: None` 或预期来源。

`uat_status` 返回 `ready`、`missing`、`corrupt`、`type_mismatch`、`origin_mismatch`。先验证密文，再判断元数据不匹配。CLI 中缺项或不匹配退出 `2`，损坏优先退出 `4`。

`uat_key_update(cwd, key, uat::KeyUpdate)` 可设置 `kind`、`origin` 或 `clear_origin`，在核心内解密、校验并重加密，值从不返回调用者。TTY 命令为：

```bash
hmh uat request --cwd '<root>' --key API_KEY --desc 'test form key' --type password --origin https://uat.example.invalid
hmh uat key-update --cwd '<root>' --key API_KEY --type password --origin https://uat.example.invalid
```

类型映射：表单 selector 只用 password / text / totp；Header / LocalStorage 只用 token；Cookie 只用 cookie。Agent 先确认目标与来源，修改预期后重发 request，再交用户确认元数据变更。

## 站点授权

- `uat_authorization_request(cwd, journey, origin, cdp)`：登记带 ID、旅程、来源、本机端点和时间戳的待审批提案，相同待审批提案复用 ID，不授予权限。
- `uat_authorizations(cwd, journey)`：读取当前工作树的完整历史，状态为 pending / approved / expired / revoked；桌面端可筛选队列和生效列表。
- `uat_authorization_approve(cwd, expected, start)`：用户核准后传入完整待审批 `Authorization` 快照。快照已变更则冲突；创建专用隔离浏览器上下文与页面，签发一小时的加密授权，并原子记录历史。`start` 可指定同源、无查询串的起始页，默认来源根。
- `uat_authorization_revoke(cwd, id, journey)`：二选一，按 ID 或旅程吊销；删除对应加密授权及登录状态，保留历史。

归档旅程会同时撤销其待审批请求、授权和登录状态；即使活动目录已归档，历史授权仍可按 ID / 旅程吊销。归档失败时保留原授权状态。

每个工作树的同一旅程仅保留一个生效的隔离页授权，新审批在历史中吊销前次授权。有效期内可自主重复注入，仍逐次核对 CDP、页面上下文、旅程与来源。凭据可跨 worktree 共享，授权不能跨 worktree 复用。`uat_inject` 缺少授权时返回 `ERR_MANUAL_REQUIRED` 并自动入队，`params.request_id` 指向待审批提案；过期时返回 `ERR_ORIGIN`、`AUTHORIZATION_EXPIRED` 并入队。

```bash
hmh uat authorization request --cwd '<root>' --journey login --origin https://uat.example.invalid --cdp http://127.0.0.1:9222
hmh uat authorization list --cwd '<root>' --pending --json
hmh uat authorization approve --cwd '<root>' '<id>'
hmh uat authorization list --cwd '<root>' --active --json
hmh uat authorization list --cwd '<root>' --json
hmh uat authorization revoke --cwd '<root>' --id '<id>'
hmh uat authorization revoke --cwd '<root>' --journey login
```

`ERR_ORIGIN.params.reason` 区分 `KEY_ORIGIN_UNBOUND`、`KEY_REQUEST_ORIGIN_MISMATCH`、`KEY_AUTHORIZATION_ORIGIN_MISMATCH`、`KEY_DESTINATION_MISMATCH`、`PAGE_ORIGIN_CHANGED`、`PAGE_CONTEXT_MISMATCH`、`AUTHORIZATION_EXPIRED`、`AUTHORIZATION_SCOPE_MISMATCH` 和 `CDP_MISMATCH`，不回显页面完整 URL 或凭据。

## 口令备份与恢复

```bash
hmh uat export --cwd '<root>' '/safe/location/uat-backup.hmh'
hmh uat import --cwd '<root>' '/safe/location/uat-backup.hmh'
hmh uat import --cwd '<root>' '/safe/location/uat-backup.hmh' --replace
```

核心对应 `uat_export(cwd, output, Zeroizing<String>)` 和 `uat_import(cwd, input, Zeroizing<String>, replace)`。口令最少 12 字节，通过隐藏输入进入 CLI 内存；导出需复输，恢复先人工确认。Argon2id v19 使用随机 128 位盐、64 MiB 内存、3 次迭代、1 并行度，派生 256 位密钥；备份内容以 AES-256-GCM 加密，格式、来源仓库 ID 与 KDF 参数同样认证。导入在分配 KDF 内存前拒绝未知或无界参数，文件上限 16 MiB。没有明文导出选项。

备份只含用户 Key 的值和声明，不含主密钥、浏览器授权或登录状态。默认同名 Key 或声明冲突时整批停止；显式 `--replace` 且确认后覆盖对应 Key。换机导入重新加密并绑定目标仓库。系统钥匙串缺失时，恢复备份必须覆盖所有现存用户 Key，防止保留无法解密的孤立记录；成功后建立新主密钥，废弃旧浏览器授权。错误口令、篡改或不完整恢复均不改原密文或声明。

输出沿用库与 CLI 的结果和脱敏错误；常驻服务双通道日志为 N/A，不新增后台日志或 URL 刷屏。
