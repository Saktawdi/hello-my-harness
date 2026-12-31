# hello-my-harness

[简体中文](./README.md) | **English**

hello-my-harness is a shared repository of engineering guidelines for AI coding agents, with a lightweight Rust CLI (`hmh`) for Codex, Claude Code, and Antigravity.

Switch assistants without maintaining three copies of your rules. Keep review, acceptance testing, and release workflows in one place, sync them to each assistant’s user directory, and leave project-specific rules in the project.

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

### 2. Optionally sync global rules and six skills

Only proceed when you want to change a host. Remote sources require Git. Skip `add` if you already registered this source. The example checks Codex in copy mode. For another host, use its `--host` value from the table.

```bash
hmh source add upstream https://github.com/Saktawdi/hello-my-harness.git
hmh source use upstream
hmh global status --host codex --copy-global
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
crates/hmh-core/  Sources, host sync, project management, and UAT
crates/hmh-cli/   Entry point for the hmh CLI
INSTALL.md        Installation, conflicts, rollback, and automation
```

## Further reading and library use

The [installation guide](./INSTALL.md) covers script options, project setup, conflicts, rollback, and automation. See also the [change workflow](./docs/change-workflow.md) and [sample Codex configuration](./config/codex.config.toml.example). These references are in Chinese.

To use [hmh-core](./crates/hmh-core/) from another Rust project, pin a published Git tag in `Cargo.toml` and start with `hmh_core::Engine`. This example works once the `v0.1.2` tag is available.

```toml
[dependencies]
hmh-core = { git = "https://github.com/Saktawdi/hello-my-harness.git", tag = "v0.1.2" }
```

## License

[MIT License](./LICENSE)
