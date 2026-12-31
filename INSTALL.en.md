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

## Optional host sync

Only proceed when the user requests global rules and six skills. Remote sources require Git. Check `hmh source list` first and skip `add` for an existing, verified source.

```bash
hmh source add upstream https://github.com/Saktawdi/hello-my-harness.git
hmh source use upstream
hmh global status --host codex --copy-global
```

Stop on any `CONFLICT`, even if status exits successfully. If all items are `CURRENT` or `MISSING`, run `hmh global sync --host codex --copy-global`. Exit `3` means stop, keep the originals and report the differences. Never add `--replace-global` automatically. For old links such as `my-codex-harness`, compare the targets first. With explicit approval, back up and switch the rules and all six skills together using `hmh global sync --host codex --copy-global --replace-global`.

Save the `backup` filename from that sync. Use `hmh global rollback --host codex --backup <BACKUP>` only to undo that change. A null backup means there was no new snapshot. If a user edit blocks rollback, inspect `params.item`.

Agents must verify the version, static files or symlink targets and the project's `git status --short`. Never launch temporary nested Codex or Claude sessions. For [browser UAT](./skills/browser-uat/SKILL.md), enter credentials only in the local terminal. The vault launchers only edit credentials. Browser authorization also requires the intended journey, origin and local CDP endpoint.
