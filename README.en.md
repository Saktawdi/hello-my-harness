# hello-my-harness

[简体中文](./README.md) | **English**

hello-my-harness is a shared repository of engineering guidelines for AI coding agents, with a lightweight Rust CLI (`hmh`) for Codex, Claude Code, and Antigravity.

Switch assistants without maintaining three copies of your rules. Keep review, acceptance testing, and release workflows in one place, sync them to each assistant’s user directory, and leave project-specific rules in the project.

The optional companion desktop app, [HMH Desk](https://github.com/Saktawdi/hmh-desk), provides a project board and UAT approval interface using your existing `~/.hello-my-harness/` data. With `HMH Desk v0.1.4`, the agent proposes metadata such as the site `origin` and credential type; you enter credentials locally, approve each authorization request once, and can review or revoke access. The `hmh` CLI also works independently.

## Features

- **One source for three hosts.** Install the same global rules and six skills in each host’s expected locations.
- **Reversible sync.** Conflicting files stay intact by default. The CLI backs them up before an explicit replacement and can roll back changes in one command.
- **Encrypted local UAT vault.** Acceptance test credentials are scoped to each repository. The system keyring protects the master key.
- **One small binary.** The pure Rust CLI weighs about 3.5–5 MB and needs no separate language runtime. Both crates enforce `#![forbid(unsafe_code)]`.
- **Reusable core.** Embed `hmh-core` in another Rust tool without coupling it to a terminal or UI.

## Supported hosts

| Host | `--host` | Global rules | Skills directory |
| --- | --- | --- | --- |
| Codex | `codex` | `~/.codex/AGENTS.md` | `~/.agents/skills/` |
| Claude Code | `claude` | `~/.claude/CLAUDE.md` | `~/.claude/skills/` |
| Antigravity | `antigravity` | `~/.gemini/GEMINI.md` | `~/.gemini/config/skills/` |

## Quick start

### 1. Install the CLI only (default)

Download the platform binary and the matching `SHA256SUMS` file from the [latest release](https://github.com/Saktawdi/hello-my-harness/releases/latest). Use the [checksum and installation commands](./INSTALL.en.md#get-the-cli) before renaming the file. Installing the CLI leaves host rules and skills untouched. You can use browser UAT without syncing a host.

For a first install, copy the block for your platform below. It uses HTTPS, downloads the original asset and `SHA256SUMS` from the same `v0.1.4` release, requires exactly one matching checksum entry, and writes only to the trusted directory. It stops when the destination already exists or is a link.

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

| Platform | Release asset | Suggested install path |
| --- | --- | --- |
| Windows x86_64 | `hmh-x86_64-pc-windows-msvc.exe` | `%USERPROFILE%\.hello-my-harness\bin\hmh.exe` |
| macOS ARM64 | `hmh-aarch64-apple-darwin` | `~/.hello-my-harness/bin/hmh` |
| Linux x86_64 | `hmh-x86_64-unknown-linux-gnu` | `~/.hello-my-harness/bin/hmh` |

To build from source, install **Rust 1.89+** and run the following command at the repository root. Copy `hmh` or `hmh.exe` from `target/release/` to the path above.

```bash
cargo build --release --locked -p hmh-cli
```

On macOS and Linux, run `chmod +x ~/.hello-my-harness/bin/hmh`. You may add `~/.hello-my-harness/bin` to the user `PATH`. In Windows PowerShell, the following one-liner adds it once. You can call the trusted binary by its absolute path when `PATH` is unchanged.

```powershell
$bin = [IO.Path]::GetFullPath("$HOME\.hello-my-harness\bin"); $path = [string][Environment]::GetEnvironmentVariable('Path', 'User'); if (($path -split ';') -notcontains $bin) { [Environment]::SetEnvironmentVariable('Path', (($path.TrimEnd(';') + ';' + $bin).Trim(';')), 'User') }
```

For Bash or zsh, run the following line. Open a new terminal and check the resolved path and `hmh --version`. The [English installation guide](./INSTALL.en.md) includes the platform checks and rollback instructions.

```bash
rc="${BASH_VERSION:+$HOME/.bashrc}"; rc="${rc:-${ZDOTDIR:-$HOME}/.zshrc}"; line='export PATH="$HOME/.hello-my-harness/bin:$PATH"'; grep -qxF "$line" "$rc" 2>/dev/null || printf '\n%s\n' "$line" >> "$rc"
```

### Update an installed CLI

Starting with `v0.1.3`, `hmh` checks for CLI updates only when you run `hmh self-update`. For earlier versions, [upgrade manually](./INSTALL.en.md#get-the-cli) once.

| CLI quick reference | Action |
| --- | --- |
| `hmh self-update --check` | Compare versions without writing to disk. Add `--json` for a single-line receipt. |
| `hmh self-update [--yes]` | Review the versions and executable path before updating. Non-interactive installs require `--yes`. |

Both forms accept `--version <vX.Y.Z>`. Pinning a version allows a reinstall or downgrade. Every install verifies the original asset name and hash against `SHA256SUMS` from the same release. Windows saves the old binary as `hmh.exe.old` and tries to remove it on the next launch, except during `--check`. See [Update the CLI](./INSTALL.en.md#update-the-cli).

Starting with `v0.1.4`, replacement first verifies `SHA256SUMS.minisig` using the embedded Ed25519 public key and its release binding, then checks SHA-256. Missing keys or signatures and failed verification return `ERR_SIGNATURE` (4), with no checksum-only fallback. Users of v0.1.3 should first install a trusted v0.1.4 manually. See the [signing guide](./docs/release.md) and [project/UAT API reference](./docs/uat-api.md). The v0.1.4 download examples become usable after that release is published.

### 2. Optionally sync global rules and six skills

Only proceed when you want to change a host. Remote sources require Git. Skip `add` if you already registered this source. The example checks Codex in copy mode. For another host, use its `--host` value from the table.

```bash
hmh source add upstream https://github.com/Saktawdi/hello-my-harness.git
hmh source use upstream
hmh global status --host codex --copy-global
```

Preview the read-only plan before syncing. It labels each item `create`, `keep`, `conflict`, or `backup_and_replace`:

```bash
hmh global sync --host codex --dry-run
```

Sync only if there are no `CONFLICT` entries. The default preserves existing files.

```bash
hmh global sync --host codex --copy-global
```

If status reports a conflict or sync exits with `3`, stop and report the differences. Check for links to an older checkout such as `my-codex-harness`. Only with explicit approval, use the next command to back up and switch the rules and all six skills together.

```bash
hmh global sync --host codex --copy-global --replace-global
```

**Only run the next command to undo changes.** It restores this host’s latest CLI backup. If the sync changed nothing, skip this step to avoid undoing an earlier change.

```bash
hmh global rollback --host codex
```

### Alternative · Install the text-only rules offline (no CLI)

Use this only when you do not need the `hmh` CLI or the browser UAT encrypted credential vault. If you already have a local checkout, run the script from its root in Bash or Git Bash for Windows. It makes no network requests and only fills in missing files by default.

```bash
bash scripts/bootstrap.sh --copy-global --host codex
```

After reviewing the differences and explicitly approving a takeover, use this command to back up and replace conflicting files. Script backups require [manual restoration](./INSTALL.md#全局冲突处理).

```bash
bash scripts/bootstrap.sh --copy-global --host codex --replace-global
```

## Repository layout

```text
global/           Global rules shared by all hosts
skills/           Six on-demand workflows
templates/        Project rules and documentation templates
scripts/          Offline installation and project setup
crates/hmh-core/  Sources, host sync, project management, UAT, and CLI updates
crates/hmh-cli/   Entry point for the hmh CLI
INSTALL.md        Installation, conflicts, rollback, and automation
```

## Further reading and library use

The [installation guide](./INSTALL.md) covers script options, project setup, conflicts, rollback, and automation. See also the [change workflow](./docs/change-workflow.md) and [sample Codex configuration](./config/codex.config.toml.example). These references are in Chinese.

To use [hmh-core](./crates/hmh-core/) from another Rust project, pin a published Git tag in `Cargo.toml` and start with `hmh_core::Engine`. The update API lives in `hmh_core::update`. This example works once the `v0.1.4` tag is available.

```toml
[dependencies]
hmh-core = { git = "https://github.com/Saktawdi/hello-my-harness.git", tag = "v0.1.4" }
```

## License

[MIT License](./LICENSE)
