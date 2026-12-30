#!/usr/bin/env bash
# hello-my-harness: project seeds, optional host projection, or isolated UAT init.
set -euo pipefail
unset CDPATH GIT_DIR GIT_WORK_TREE GIT_COMMON_DIR GIT_INDEX_FILE

usage() {
  cat <<'HELP'
Usage: bash scripts/bootstrap.sh --target DIR [--stage prototype|mvp|production]
         [--with-openspec] [--force] [--public | --local-only]
       bash scripts/bootstrap.sh --link | --copy-global
         [--host codex|claude|antigravity] [--replace-global]
       bash scripts/bootstrap.sh --target DIR --init-uat JOURNEY

  --target DIR     Seed missing slots only. The default stage is prototype.
  --with-openspec  Seed a preset only if there is no existing specification.
  --force          Offer differing project seeds as unused .harness-new files.
  --public         Protect personal notes, drafts and UAT with Git exclusions.
  --local-only     Keep all new seeds local to this Git repository.
  --link           Link the selected host's rules and skills (default: codex).
  --copy-global    Copy instead, including on Windows without symlink rights.
  --replace-global Back up conflicts before replacing them for the chosen host.
  --init-uat       Only call the trusted global helper and install launchers.
No packages, commits or network operations. See INSTALL.md for host details.
HELP
}

failure=1
die() { printf 'error: %s\n' "$*" >&2; exit "$failure"; }
present() { [[ -e $1 || -L $1 ]]; }
root=$(cd -P -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)
target='' stage='' host='' mode='' journey=''
openspec=0 force=0 private=0 public=0 replace=0
while (($#)); do
  case $1 in
    --target|--stage|--host|--init-uat)
      [[ -n ${2:-} && $2 != -* ]] || die "$1 needs a value (use ./ for leading dashes)"
      case $1 in
        --target) target=$2 ;;
        --stage) stage=$2 ;;
        --host) host=$2 ;;
        --init-uat) journey=$2 ;;
      esac
      shift 2 ;;
    --with-openspec) openspec=1; shift ;;
    --force) force=1; shift ;;
    --public) public=1; shift ;;
    --local-only) private=1; shift ;;
    --link) mode=${mode:-link}; shift ;;
    --copy-global) mode=copy; shift ;;
    --replace-global) replace=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) die "unknown option: $1 (see --help)" ;;
  esac
done
if [[ -z $target ]]; then
  [[ -n $mode && -z $journey$stage ]] && ((!openspec && !force && !private && !public)) ||
    die 'supply --target DIR for project options'
fi
[[ -n $mode || ( -z $host && $replace == 0 ) ]] || die 'choose --link or --copy-global'
if ((private)); then
  [[ -z $mode && $force == 0 && $public == 0 ]] || die '--local-only cannot install globally or use --force/--public'
fi
if [[ -n $journey ]]; then
  [[ -z $mode$stage && $openspec$force$private$public == 0000 ]] || die 'use --init-uat with --target only'
  [[ $journey =~ ^[a-z0-9]+(-[a-z0-9]+)*$ ]] || die 'use a lowercase journey slug'
fi
case ${stage:-prototype} in
  prototype) label=Prototype ;;
  mvp) label=MVP ;;
  production) label=Production ;;
  *) die 'stage must be prototype, mvp or production' ;;
esac
case ${host:-codex} in
  codex)       rule=.codex/AGENTS.md; skills=.agents/skills ;;
  claude)      rule=.claude/CLAUDE.md; skills=.claude/skills ;;
  antigravity) rule=.gemini/GEMINI.md; skills=.gemini/config/skills ;;
  *) die 'host must be codex, claude or antigravity' ;;
esac
home=''
if [[ -n ${HOME:-} && -d $HOME ]]; then
  home=$(cd -P -- "$HOME" && pwd -P)
elif [[ -n $mode$journey ]]; then
  die 'check HOME before installation'
fi

# Resolve the existing ancestor before creating even an empty directory.
prepare_target() {
  local base=$target tail='' part ancestor
  while [[ ! -d $base ]]; do
    [[ -z $journey && $private$public == 00 ]] || die 'need an existing Git worktree'
    part=$(basename -- "$base")
    [[ $part != .. && $part != . && $part != / ]] || die 'check target directory'
    tail=/$part$tail
    base=$(dirname -- "$base")
  done
  ancestor=$(cd -P -- "$base" && pwd -P)
  target=$ancestor$tail
  # A Git Bash mount can give the same directory more than one path.
  while [[ -n $ancestor ]]; do
    [[ ! $ancestor -ef $root ]] || die 'choose a project outside the harness'
    ancestor=${ancestor%/*}
  done
  if [[ $OSTYPE == msys* || $OSTYPE == cygwin* ]]; then shopt -s nocasematch; fi
  case $target/ in
    */.git/*|*/.codex/*|*/.claude/*|*/.gemini/*|*/.agents/*|*/.hello-my-harness/*)
      die 'choose a project outside the harness, Git metadata and host settings' ;;
  esac
  [[ $target != / && $target != "$home" ]] || die 'choose a project directory'
  [[ -z $mode || $home != "$target/"* ]] || die 'host home must be outside the project'
  shopt -u nocasematch
  if [[ -n $tail ]]; then mkdir -p -- "$target"; fi
}

require_repo() {
  local top
  top=$(git rev-parse --show-toplevel 2>/dev/null) && [[ . -ef $top ]] ||
    die 'target must be the root of a Git worktree'
}

untracked() {
  local tracked
  tracked=$(git ls-files -- "${@%/}") && [[ -z $tracked ]] ||
    die "cannot hide tracked paths: $*"
}

# Ignore user-wide rules. A glob like /uat-report/* can still expose children.
ignored() {
  local match
  git -c core.excludesFile=/dev/null check-ignore -q -- "$1" || return 1
  [[ $1 == */ ]] || return 0
  match=$(git -c core.excludesFile=/dev/null check-ignore -v -- "$1") || return 1
  match=${match%%$'\t'*}
  match=${match##*:}
  match=${match#/}
  [[ $1 == "${match%/}/"* ]]
}

exclude_local() {
  local file
  file=$(git rev-parse --git-path info/exclude) || die 'cannot locate Git excludes'
  [[ ! -L ${file%/*} && ! -L $file && ( ! -e $file || -f $file ) ]] || die 'unsafe Git exclude path'
  mkdir -p -- "${file%/*}"
  if [[ ! -f $file ]] || ! grep -Fxq -- "/$1" "$file"; then
    printf '\n/%s\n' "$1" >> "$file"
  fi
  ignored "$1" || die "local exclusion ineffective: $1"
}

# Only use known project paths. Do not parse or execute the project's own config.
probe() {
  local path found=''
  for path in "$@"; do
    present "$path" || continue
    [[ $path != *[[:cntrl:]]* && $path != *'`'* ]] || die 'check unusual slot name manually'
    if [[ -n $found ]]; then
      [[ $path -ef $found ]] || die "resolve conflicting assets first: $found and $path"
    else
      found=$path
    fi
  done
  if [[ -d $found && ! -L $found ]]; then found+=/; fi
  printf '%s' "$found"
}

render() {
  if [[ $1 != "$root/templates/AGENTS.md" ]]; then cat -- "$1"; return; fi
  local line logging='小型原型保持简洁。中大型项目或 Track 2 设计时分离业务与系统日志，统一切面、链路上下文和脱敏。'
  if [[ $label != Prototype ]]; then
    logging='分离 `business` 与 `system` 通道，统一入口切面、`request_id` / `trace_id` 透传与脱敏，探活与静态资源静默。'
  fi
  while IFS= read -r line || [[ -n $line ]]; do
    line=${line//'{{STAGE}}'/$label}
    line=${line//'{{LOGGING}}'/$logging}
    line=${line//'{{SPEC}}'/$spec}
    line=${line//'{{ARCH}}'/$arch}
    line=${line//'{{LESSONS}}'/$lessons}
    printf '%s\n' "${line//'{{CHANGELOG}}'/$changelog}"
  done < "$1"
}

seed() {
  local src=$1 dest=$2
  [[ -f $src && -r $src ]] || die "missing seed: $src"
  if present "$dest"; then
    if ((!force)) || [[ -L $dest || ! -f $dest ]] || cmp -s "$dest" <(render "$src"); then
      printf 'keep  %s\n' "$dest"
      return
    fi
    dest+=.harness-new
    if present "$dest"; then printf 'keep  %s\n' "$dest"; return; fi
  fi
  (set -C; render "$src" > "$dest") || die "cannot create $dest"
  printf 'write %s\n' "$dest"
}

seed_project() {
  local spec arch lessons changelog create_spec=0 path
  local -a exclusions=()
  shopt -s nullglob nocaseglob
  shopt -u patsub_replacement 2>/dev/null || true
  spec=$(probe openspec spec specs doc{,s}/{spec,specs,spec.md,specs.md} SPEC.md SPECS.md)
  arch=$(probe ARCHITECTURE.md architecture.md doc{,s}/architecture* architecture)
  lessons=$(probe LESSONS.md lessons.md doc{,s}/{lessons,lessons.md,LESSONS.md} lessons)
  changelog=$(probe CHANGELOG.md CHANGES.md changelog.md doc{,s}/{changelog,changelog.md,CHANGELOG.md,changes.md} CHANGELOG.rst)
  for path in "$spec" "$arch" "$lessons" "$changelog"; do
    if [[ -n $path ]]; then printf 'reuse %s\n' "$path"; fi
  done
  if [[ -z $spec && $openspec == 1 ]]; then spec=openspec/; create_spec=1; fi
  if [[ -z $arch && $label != Prototype ]]; then arch=ARCHITECTURE.md; fi
  spec=${spec:-未启用}
  arch=${arch:-未启用}
  lessons=${lessons:-LESSONS.md}
  changelog=${changelog:-CHANGELOG.md}

  # Establish and verify the exclusions before any local document is written.
  if ((public || private)); then
    require_repo
    if ((public)); then
      exclusions=(uat-report/ openspec/changes/)
      if [[ $lessons == LESSONS.md ]]; then
        exclusions+=(LESSONS.md)
        if ((force)) && present LESSONS.md; then exclusions+=(LESSONS.md.harness-new); fi
      fi
    else
      for path in AGENTS.md LESSONS.md CHANGELOG.md ARCHITECTURE.md; do
        if [[ $path == AGENTS.md || $path == "$lessons" || $path == "$changelog" || $path == "$arch" ]]; then
          if ! present "$path"; then exclusions+=("$path"); fi
        fi
      done
      if ((create_spec)); then exclusions+=(openspec/); fi
    fi
    if ((${#exclusions[@]})); then
      untracked "${exclusions[@]}"
      for path in "${exclusions[@]}"; do exclude_local "$path"; done
    fi
  fi
  seed "$root/templates/AGENTS.md" AGENTS.md
  if [[ $lessons == LESSONS.md ]]; then seed "$root/templates/LESSONS.seed.md" LESSONS.md; fi
  if [[ $changelog == CHANGELOG.md ]]; then seed "$root/templates/CHANGELOG.seed.md" CHANGELOG.md; fi
  if [[ $arch == ARCHITECTURE.md ]]; then seed "$root/templates/ARCHITECTURE.seed.md" ARCHITECTURE.md; fi
  if ((create_spec)); then
    mkdir -- openspec
    mkdir -- openspec/specs openspec/changes
    seed "$root/presets/openspec/config.yaml" openspec/config.yaml
  fi
}

# Copies keep shared references pointing at the long-lived source checkout.
project_skill() {
  local line prefix='(../../' peer='(../' url=$root
  if command -v cygpath >/dev/null; then url="/$(cygpath -am "$root")"; fi
  url=${url//%/%25}
  url=${url// /%20}
  url=${url//#/%23}
  url=${url//\(/%28}
  url=${url//\)/%29}
  shopt -u patsub_replacement 2>/dev/null || true
  while IFS= read -r line || [[ -n $line ]]; do
    line=${line//$prefix/(file:\/\/$url\/}
    printf '%s\n' "${line//$peer/(file:\/\/$url\/skills\/}"
    if [[ $host == claude && $line == 'name: '* ]]; then
      printf 'disable-model-invocation: true\n'
    fi
  done < "$1/SKILL.md"
}

install_one() {
  local src=$1 dest=$2 kind=$3 parent=${2%/*} backup tmp backed_up=0
  local method=$mode
  # Claude's manual-only flag belongs in its projected frontmatter.
  if [[ $kind == skill && $host == claude ]]; then method=copy; fi
  backup=$dest.bak.$stamp
  if [[ $kind == skill ]]; then
    # Keep backups and staging directories outside the host's skill scanner.
    parent=${parent%/*}
    backup=$parent/${dest##*/}.bak.$stamp
  fi
  if present "$dest"; then
    if ((!replace)) || [[ $method == link && -L $dest && $dest -ef $src ]]; then
      printf 'keep  %s\n' "$dest"
      return
    fi
    if [[ ! -L $dest ]]; then
      if [[ $kind == rule ]]; then
        [[ -f $dest ]] || die "unexpected rule path: $dest"
        if [[ $method == copy ]] && cmp -s "$src" "$dest"; then printf 'keep  %s\n' "$dest"; return; fi
      else
        [[ -d $dest && -f $dest/SKILL.md ]] || die "unexpected skill path: $dest"
        if [[ $method == copy ]] && cmp -s "$dest/SKILL.md" <(project_skill "$src") &&
          cmp -s "$dest/agents/openai.yaml" "$src/agents/openai.yaml"; then
          printf 'keep  %s\n' "$dest"
          return
        fi
      fi
    fi
    ! present "$backup" || die "backup exists: $backup"
  fi
  tmp=$(mktemp -d "$parent/.install.XXXXXXXX")
  if [[ $method == link ]]; then
    if ! MSYS=winsymlinks:nativestrict CYGWIN=winsymlinks:nativestrict ln -s -- "$src" "$tmp/new" ||
        [[ ! -L $tmp/new || ! $tmp/new -ef $src ]]; then
      rmdir -- "$tmp" 2>/dev/null || true
      die 'native link unavailable, retry with --copy-global'
    fi
  elif [[ $kind == rule ]]; then
    cp -- "$src" "$tmp/new"
  else
    mkdir -p -- "$tmp/new/agents"
    project_skill "$src" > "$tmp/new/SKILL.md"
    cp -- "$src/agents/openai.yaml" "$tmp/new/agents/openai.yaml"
  fi
  if present "$dest"; then
    ((replace)) && ! present "$backup" || die "conflict: $dest"
    mv -n -- "$dest" "$backup"
    ! present "$dest" && present "$backup" || die "backup failed: $dest"
    backed_up=1
    printf 'backup %s\n' "$backup"
  fi
  if ! mv -n -- "$tmp/new" "$dest" || present "$tmp/new" || ! present "$dest"; then
    if ((backed_up)) && ! present "$dest"; then
      mv -n -- "$backup" "$dest" || die "restore manually from $backup"
    fi
    die "install failed: check $dest and $tmp"
  fi
  rmdir -- "$tmp"
  printf '%s  %s\n' "$method" "$dest"
}

install_global() {
  local path skill stamp
  stamp=$(date +%Y%m%d-%H%M%S)
  for path in "${rule%/*}" "${skills%%/*}" "${skills%/*}" "$skills"; do
    [[ ! -L $home/$path ]] || die "check host directory link: $path"
  done
  mkdir -p -- "$home/${rule%/*}" "$home/$skills"
  install_one "$root/global/AGENTS.global.md" "$home/$rule" rule
  for skill in tailor arch-design arch-audit browser-uat release-version compound-and-prune; do
    install_one "$root/skills/$skill" "$home/$skills/$skill" skill
  done
}

# hmh uat init/request/status/edit/inject/wait-login/redact/archive are external.
# Only init is delegated. The helper derives repo_id from git rev-parse --git-common-dir.
check_report() {
  local path ext
  require_repo
  untracked uat-report/
  ignored uat-report/ || die 'ignore /uat-report/ in .gitignore or info/exclude first'
  for path in uat-report uat-report/active "uat-report/active/$journey" uat-report/archive; do
    [[ ! -L $path && ( ! -e $path || -d $path ) ]] || die 'unsafe UAT directory'
  done
  for ext in cmd sh; do
    path=uat-report/uat-vault.$ext
    if present "$path"; then
      [[ -f $path && ! -L $path ]] && cmp -s "$path" <(launcher "$ext") ||
        die 'unexpected UAT launcher, inspect before continuing'
    fi
  done
}

launcher() {
  case $1 in
    sh) cat <<'SH'
#!/bin/sh
cd -P -- "$(dirname -- "$0")/.." || exit 40
exec "$HOME/.hello-my-harness/bin/hmh" uat "$@"
SH
      ;;
    cmd) cat <<'CMD'
@echo off
cd /d "%~dp0.." || exit /b 40
"%USERPROFILE%\.hello-my-harness\bin\hmh.exe" uat %*
CMD
      ;;
  esac
}

init_uat() {
  local failure=30 cli="$home/.hello-my-harness/bin/hmh" code=0 ext file
  check_report
  if [[ $OSTYPE == msys* || $OSTYPE == cygwin* ]] && [[ -f $cli.exe ]]; then cli+=.exe; fi
  [[ -f $cli && -x $cli ]] || die_missing_helper
  # Never forward helper output, even on failure. No credentials in argv or logs.
  "$cli" uat init --journey "$journey" </dev/null >/dev/null 2>&1 || code=$?
  case $code in
    0) ;;
    10) printf 'uat: manual action required\n' >&2; exit 10 ;;
    20) printf 'uat: cancelled or timed out\n' >&2; exit 20 ;;
    30) die 'UAT safety check refused' ;;
    40) die_missing_helper ;;
    *) printf 'uat: unknown result, blocked\n' >&2; exit 40 ;;
  esac
  check_report
  [[ -d uat-report/active/$journey ]] || die_missing_helper
  failure=40
  for ext in cmd sh; do
    file=uat-report/uat-vault.$ext
    if ! present "$file"; then
      (set -C; launcher "$ext" > "$file") || die 'cannot create launcher'
      if [[ $ext == sh ]]; then chmod u+x "$file" || die 'cannot enable launcher'; fi
    fi
  done
  printf 'uat: initialized\n'
}
die_missing_helper() { printf 'uat: helper unavailable or initialization failed\n' >&2; exit 40; }

if [[ -n $target ]]; then
  prepare_target
  if [[ -n $journey ]]; then
    (cd -- "$target"; init_uat)
  else
    (cd -- "$target"; seed_project)
  fi
fi
if [[ -n $mode ]]; then install_global; fi
