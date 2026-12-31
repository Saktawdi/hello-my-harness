# CLI 发布与签名

版本单一事实来源是根 `Cargo.toml` 的 `[workspace.package].version`；同步 workspace 依赖约束、`Cargo.lock` 中的本地包版本与根 `CHANGELOG.md`。发布工作流在既有 `vX.Y.Z` 标签上构建三个平台的单文件、原始文件名对应的 `SHA256SUMS`，并可生成 `SHA256SUMS.minisig`。本地开发与审阅不创建标签或发布。

## 独立信任根

`hmh self-update` 从编译时环境变量 `HMH_RELEASE_PUBLIC_KEY` 内嵌 **Ed25519 Minisign 公钥的单行 Base64 内容**，只接受 `Ed` 算法标记。客户端不会从下载站点、发行附件或运行时环境学习信任公钥。使用 `minisign-verify` 在进程内验证签名，无须用户安装签名工具。

依次验证签名清单、签名中的可信注释 `hmh-release:vX.Y.Z`、清单内唯一且精确匹配的原始文件名及 SHA-256，全部通过才替换程序。可信注释将清单绑定至指定发行版本。`--yes` 只代替交互确认，不能跳过任何验证。

没有内嵌公钥时普通构建成功，`self-update --check` 仍可查询并返回 `trusted_key_configured=false`；执行替换返回 `ERR_SIGNATURE`、退出 `4`、`reason=PUBLIC_KEY_MISSING`。无效公钥为 `PUBLIC_KEY_INVALID`，缺签名为 `SIGNATURE_MISSING`，无效签名为 `SIGNATURE_INVALID`，可信注释版本不匹配为 `RELEASE_MISMATCH`。原程序保持可用，不退回仅校验同源摘要。

公钥本身必须经维护者确认的独立渠道取得。首装、从 v0.1.3 升级到本版本、无公钥的开发构建或更换信任根时，先人工核对公钥并安装受信二进制；v0.1.3 的旧更新器不具备本版本的独立验签能力。

## 维护者配置

1. 在维护者受信环境生成专用 Ed25519 发布密钥。Minisign 0.12 的默认密钥即 Ed25519；Minisign 2.x 须加 `-E`。例如在 0.12 中执行 `minisign -G -W -p release.pub -s release.key`。`-W` 生成供无交互 CI 使用的未加密专用密钥，须将私钥按发布凭据保护；不要把它写进 Git 或聊天。离线主密钥与此 CI 专用密钥分开保管。
2. 将 `release.pub` 第二行的公钥（不包含注释）固定在 `.github/workflows/release.yml` 的两处 `HMH_RELEASE_PUBLIC_KEY` 字段：`jobs.build.env` 与发布签名步骤的 `env`。本版本已固定维护者确认的公钥，无须配置同名 Repository Variable：

   ```text
   RWRiGrWTD8Rn2yeG65vktEwZKCKdjzcM1rzrmsJlWd9e/D1kIoVHW2JX
   ```

   在 GitHub 仓库 **Secrets** 设置 `HMH_RELEASE_SECRET_KEY` 为完整 CI 专用 `release.key` 文件内容（包含原始注释行和 Base64 行，保留换行）。公钥由 `crates/hmh-core/src/update/mod.rs` 的 `PUBLIC_KEY` 在编译时内嵌；私钥只注入发布签名步骤，不注入构建矩阵或常规 CI。
3. 私钥缺失时工作流明确 warning，并在发布摘要注明无签名；现有常规构建和手动分发保持可用，客户端拒绝该发行版的自动替换。配置私钥却缺公钥、密钥不成对或签名失败时，签名步骤失败，停止发布。
4. 签名步骤用仅当前用户可读的临时文件暂存私钥，退出时清理。签完后用配置的公钥复验，再把 `.minisig` 与二进制、清单一并上传。

等价签名命令（仅示例，不在开发阶段运行）：

```bash
minisign -S -W -s /secure/release.key -m dist/SHA256SUMS \
  -x dist/SHA256SUMS.minisig -t 'hmh-release:v0.1.4'
minisign -V -P '<已独立确认的 Ed25519 公钥>' \
  -m dist/SHA256SUMS -x dist/SHA256SUMS.minisig
```

本地可信构建须在编译前设置同一公开变量，例如 PowerShell：

```powershell
$env:HMH_RELEASE_PUBLIC_KEY = 'RWRiGrWTD8Rn2yeG65vktEwZKCKdjzcM1rzrmsJlWd9e/D1kIoVHW2JX'
cargo build --release --locked -p hmh-cli
```

运行已经编译的程序时再设置无效。新公钥不能仅作为同一下载站点上的附件让旧客户端自动信任；密钥轮换需另行审阅信任根迁移方案。

接口依据为 [Minisign 官方源码与命令说明](https://github.com/jedisct1/minisign) 和 [Rust 验签库](https://github.com/jedisct1/rust-minisign-verify)。
