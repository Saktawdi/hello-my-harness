# Install hello-my-harness

[English README](./README.en.md) · [中文完整指南](./INSTALL.md) · [Command reference](./INSTALL.md#cli-命令速查)

## Get the CLI

The default installation only adds `hmh` to your user directory. It leaves the host rules, skills and project files untouched. Browser UAT works without registering a source or syncing a host.

Download the [release](https://github.com/Saktawdi/hello-my-harness/releases/latest) asset listed below and `SHA256SUMS` **from that same release** into an empty directory outside your project. Run the matching block there. Keep the original filenames until verification succeeds. Stop if the checksum fails or a file already exists at the destination. Check existing links and back up the old binary before upgrading.

| Platform | Asset |
| --- | --- |
| Windows x86_64 | `hmh-x86_64-pc-windows-msvc.exe` |
| macOS ARM64 | `hmh-aarch64-apple-darwin` |
| Linux x86_64 | `hmh-x86_64-unknown-linux-gnu` |

### Windows PowerShell

```powershell
$asset = 'hmh-x86_64-pc-windows-msvc.exe'; $sum = @(Get-Content -LiteralPath .\SHA256SUMS -ErrorAction Stop | Where-Object { $_ -cmatch '^[0-9a-fA-F]{64} [ *]hmh-x86_64-pc-windows-msvc\.exe$' }); if ($sum.Count -ne 1 -or (Get-FileHash -LiteralPath $asset -Algorithm SHA256 -ErrorAction Stop).Hash -ne $sum[0].Substring(0,64)) { throw 'SHA-256 mismatch' }
$bin = Join-Path $HOME '.hello-my-harness\bin'
New-Item -ItemType Directory -Path $bin -Force -ErrorAction Stop | Out-Null
[IO.File]::Copy((Resolve-Path -LiteralPath $asset).Path, (Join-Path $bin 'hmh.exe'), $false)
& (Join-Path $bin 'hmh.exe') --version
```

Optionally add the directory to your user PATH.

```powershell
$bin = [IO.Path]::GetFullPath("$HOME\.hello-my-harness\bin"); $path = [string][Environment]::GetEnvironmentVariable('Path', 'User'); if (($path -split ';') -notcontains $bin) { [Environment]::SetEnvironmentVariable('Path', (($path.TrimEnd(';') + ';' + $bin).Trim(';')), 'User') }
```

### macOS and Linux

Use Bash for installation. This checks the selected file against exactly one matching entry and stops on error.

```bash
(set -euo pipefail
case "$(uname -s)-$(uname -m)" in Linux-x86_64) asset=hmh-x86_64-unknown-linux-gnu; sha=(sha256sum);; Darwin-arm64) asset=hmh-aarch64-apple-darwin; sha=(shasum -a 256);; *) exit 1;; esac
expected=$(awk -v f="$asset" '$2==f && NF==2 {print $1}' SHA256SUMS); actual=$("${sha[@]}" "$asset"); test -n "$expected"; test "$expected" = "${actual%% *}"; echo 'SHA-256 OK'
bin="$HOME/.hello-my-harness/bin"
mkdir -p "$bin"
test ! -e "$bin/hmh"; test ! -L "$bin/hmh"
install -m 700 "$asset" "$bin/hmh"
"$bin/hmh" --version)
```

Optional PATH setup for Bash or zsh follows.

```bash
rc="${BASH_VERSION:+$HOME/.bashrc}"; rc="${rc:-${ZDOTDIR:-$HOME}/.zshrc}"; line='export PATH="$HOME/.hello-my-harness/bin:$PATH"'; grep -qxF "$line" "$rc" 2>/dev/null || printf '\n%s\n' "$line" >> "$rc"
```

Open a new terminal and verify the executable path with `Get-Command hmh -All` or `command -v hmh`. Run `hmh --version` and `hmh --help`. You can also keep using the verified absolute path. **Stop here for a CLI-only installation.**

## Update the CLI

Starting with `v0.1.3`, use `hmh self-update [--check] [--version <vX.Y.Z>] [--yes]`. For older versions, upgrade manually once using the instructions above. There are no background checks or installs. Verify the path first. Only the running copy of the CLI is replaced.

| CLI quick reference | Action |
| --- | --- |
| `hmh self-update --check [--version <vX.Y.Z>]` | Read release metadata only. No downloads, disk writes or cleanup. Use `--json` for a single-line receipt. |
| `hmh self-update [--yes] [--version <vX.Y.Z>]` | Install a newer release. An explicit version allows reinstalling or downgrading. `--yes` skips the prompt. |

```bash
hmh self-update --check --json
hmh self-update
hmh --version
```

A successful check exits `0`. Read `update_available` to see whether a newer version exists. By default, an equal or newer local version returns `up_to_date`. Before installation, review `current -> latest` and the executable path, then type `y` or `yes` in any letter case. Non-interactive installs without `--yes` return `ERR_TTY_REQUIRED` and exit `2`.

Even with `--yes`, the updater downloads files beside the executable and requires exactly one match for the original asset name in `SHA256SUMS` from the same release. Missing, duplicate or malformed entries and SHA-256 mismatches stop the update with exit `4` and leave the original program intact.

Starting with v0.1.4, the embedded Ed25519 public key must first verify `SHA256SUMS.minisig` and its trusted release comment. Missing keys or signatures and failed verification return `ERR_SIGNATURE` (4) without replacing the original or falling back to same-origin checksums. Users of v0.1.3 should first install a trusted v0.1.4 manually. See the [signing configuration](docs/release.md) for the build-time public key, CI secret, and unsigned-build behavior.

macOS and Linux set mode `0755` before atomic replacement. Windows stages `hmh.exe.new`, renames the running file to `hmh.exe.old`, then moves the new file to `hmh.exe`. If the last step fails, it tries to restore the original. The next launch attempts to remove `.old` automatically, except during `--check`. If a conflict or recovery error occurs, inspect the paths and remaining files before proceeding.

## Project checks and lesson selection

| Command | Result |
| --- | --- |
| `hmh project status [PATH]` or `hmh project diff [PATH]` | `budget` includes the instruction chain's byte total, per-file sizes and level (`OK`, `WARN`, `OVER` or `DISABLED`). Status still succeeds when over budget. `doctor` retains its existing gate. |
| `hmh preflight --json` | Findings in the Git index or tracked working files exit `4`. Each `params.issues` entry includes a repository-relative `path`, 1-based `line`, `rule` and redacted `summary`. Sensitive filenames are masked. Path-only findings use line 1. |
| `hmh flywheel [--selected <ID>] [--export <EXPORT>] [--apply <APPLY>] [--checkout <CHECKOUT>]` | Preview by default. Repeat `--selected` to pick multiple items or omit it for the full batch. Export and apply are mutually exclusive. |

Run `hmh flywheel --json` to list `candidates` with redacted `text` and an `id` for each. Review the filtered `diff` with `hmh flywheel --selected <ID> --json`. Keep the same selection and any `--checkout` pointing to a writable private copy. Add `--apply <APPLY>` with the filtered `preview` fingerprint, or use `--export <EXPORT>` to write a local `.md`, `.patch` or `.diff`. Only successfully written items are marked as processed. Refresh the preview if an ID or fingerprint is stale.

## CLI quick reference

| Command | Purpose |
| --- | --- |
| `hmh explain <CODE>` | Print the code meaning, exit code, and troubleshooting suggestions. Names are case-insensitive and support `--json`. |
| `hmh global sync --host <HOST> --dry-run` | Show the read-only `create`, `keep`, `conflict`, or `backup_and_replace` plan without writing files, backups, or links. |

## Optional host sync

Only proceed when the user requests global rules and six skills. Remote sources require Git. Check `hmh source list` first and skip `add` for an existing, verified source.

```bash
hmh source add upstream https://github.com/Saktawdi/hello-my-harness.git
hmh source use upstream
hmh global status --host codex --copy-global
```

Stop on any `CONFLICT`, even if status exits successfully. If all items are `CURRENT` or `MISSING`, run `hmh global sync --host codex --copy-global`. Exit `3` means stop, keep the originals and report the differences. Never add `--replace-global` automatically. For old links such as `my-codex-harness`, compare the targets first. With explicit approval, back up and switch the rules and all six skills together using `hmh global sync --host codex --copy-global --replace-global`.

Preview the sync without writing files or changing links. The plan labels each item `create`, `keep`, `conflict`, or `backup_and_replace`.

```bash
hmh global sync --host codex --dry-run
```

The command reference also includes `hmh explain <CODE>`, which prints a short meaning, exit code, and troubleshooting suggestions. Code names are case-insensitive and accept `--json`.

Save the `backup` filename from that sync. Use `hmh global rollback --host codex --backup <BACKUP>` only to undo that change. A null backup means there was no new snapshot. If a user edit blocks rollback, inspect `params.item`.

For browser UAT, always use an independent temporary browser Profile and never open a debugging port on a daily-use Profile. `zeroize` and `redact` reduce the exposure window as defense in depth. They do not replace isolation, pausing collection during login, or filtering before writing evidence.

Agents must verify the version, static files or symlink targets and the project's `git status --short`. Never launch temporary nested Codex or Claude sessions. For [browser UAT](./skills/browser-uat/SKILL.md), enter credentials only in the local terminal. The vault launchers only edit credentials. Browser authorization also requires the intended journey, origin and local CDP endpoint.

## v0.1.4 project and UAT interfaces

`hmh project update` changes registered stage, mode and version-source metadata. `Engine::project_update` accepts an optional expected snapshot to reject stale edits. Managed files continue through the existing upgrade workflow.

Every UAT call resolves to a Git worktree root; non-Git directories are rejected. Agents must always pass that root with `--cwd`. Proposals support `uat request --origin`; use password/text/totp for form fields, token for headers or LocalStorage, and cookie for cookies. Changed types or origins require a new proposal. `type_mismatch` and `origin_mismatch` exit 2, while corrupt data exits 4. Users can approve `uat key-update` in a local terminal without re-entering stored plaintext.

`uat authorization request/list/approve/revoke` provides the pending queue, effective grants, history and revocation by ID or journey. Missing authorization during injection enqueues a proposal. Approval creates a dedicated isolated page for one hour; repeated injection remains bound to its worktree, journey, origin and CDP endpoint.

`uat export <FILE>` and `uat import <FILE> [--replace]` use hidden-input passphrases, Argon2id and authenticated encryption. There is no plaintext export. Conflicts stop the entire import unless replacement was explicitly confirmed. Moving machines rebinds credentials to the target repository and does not restore browser grants or login state. Vault v1 can be read and migrates atomically on an encrypted-record update; v0.1.3 cannot read v2. Detailed commands and public API contracts are in the [API reference](docs/uat-api.md).
