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

### 1. Get `hmh`

Download the binary for your platform and `SHA256SUMS` from the [latest release](https://github.com/Saktawdi/hello-my-harness/releases/latest). Verify the SHA-256 checksum against the original filename, then rename the binary and place it at the suggested path.

| Platform | Release asset | Suggested install path |
| --- | --- | --- |
| Windows x86_64 | `hmh-x86_64-pc-windows-msvc.exe` | `%USERPROFILE%\.hello-my-harness\bin\hmh.exe` |
| macOS ARM64 | `hmh-aarch64-apple-darwin` | `~/.hello-my-harness/bin/hmh` |
| Linux x86_64 | `hmh-x86_64-unknown-linux-gnu` | `~/.hello-my-harness/bin/hmh` |

To build from source, install **Rust 1.89+** and run the following command at the repository root. Copy `hmh` or `hmh.exe` from `target/release/` to the path above.

```bash
cargo build --release --locked -p hmh-cli
```

On macOS and Linux, run `chmod +x ~/.hello-my-harness/bin/hmh`. Add the install directory to `PATH` and run `hmh --help` to check the installation.

### 2. Add a source and sync

Remote sources require Git. This example copies the rules and skills into Codex’s directories without creating symlinks. For another host, use its `--host` value from the table.

```bash
hmh source add upstream https://github.com/Saktawdi/hello-my-harness.git
hmh source use upstream
hmh global sync --host codex --copy-global
```

Start a new session and check that the host picked up the rules and six skills. **Only run the next command to undo changes.** It restores this host’s latest CLI backup. If the sync changed nothing, skip this step to avoid undoing an earlier change.

```bash
hmh global rollback --host codex
```

### Alternative · Install offline

If you already have a local checkout, run the script from its root in Bash or Git Bash for Windows. It makes no network requests and only fills in missing files by default.

```bash
bash scripts/bootstrap.sh --copy-global --host codex
```

After reviewing the differences, use this command instead to back up and replace conflicting files. Script backups require [manual restoration](./INSTALL.md#全局冲突处理).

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

To use [hmh-core](./crates/hmh-core/) from another Rust project, pin a published Git tag in `Cargo.toml` and start with `hmh_core::Engine`. This example works once the `v0.1.1` tag is available.

```toml
[dependencies]
hmh-core = { git = "https://github.com/Saktawdi/hello-my-harness.git", tag = "v0.1.1" }
```

## License

[MIT License](./LICENSE)
