# Changelog

## v0.1.4 — 2026-12-31 (UTC)

- 自更新先用编译时内嵌的 Ed25519 Minisign 公钥验证发行清单及版本绑定，再核对 SHA-256；缺少公钥或签名时明确阻断，不静默降级。发布工作流支持 CI 私钥签名，未配置时保留清晰提示。
- UAT Vault v2 使用 HKDF-SHA256 按仓库、用途和 Key 分域派生密钥，AES-256-GCM AAD 绑定版本、仓库、类型与来源；兼容 v1 读取及原子迁移，补齐 Windows 更新回滚和跨进程写入回归。
- 新增口令保护的 `uat export` / `uat import`，采用 Argon2id 与认证加密，支持钥匙串重置或换机恢复。默认拒绝同名冲突，覆盖须显式确认；不迁移浏览器授权和登录态。
- 新增 `Engine::project_update` 与 `hmh project update`，以共享锁、原子写入和冲突检查更新已注册项目元数据。
- UAT 强制以 Git 工作树根作为会话根，拒绝非 Git 目录，并规范化 submodule / worktree 的公共目录身份。
- Key 提案支持预期 `origin`，新增站点授权待审批队列、生效列表、历史与按 ID / 旅程吊销；缺授权注入自动入队，有效授权内可重复注入，错误原因保持脱敏。
- 新增 `type_mismatch` / `origin_mismatch` 状态及 `uat key-update`，在核心内变更同名 Key 类型或来源并重加密，无须重新输入明文。浏览器技能明确根目录、注入类型映射和变更重提案要求。

迁移及公开 API 见 [UAT 与项目接口](docs/uat-api.md)，签名配置见 [发布说明](docs/release.md)。v2 密文写入后不能由 v0.1.3 读取；旧 Rust `uat::Request` 字面量须补 `origin` 字段。版本从 v0.1.3 升至 v0.1.4。
