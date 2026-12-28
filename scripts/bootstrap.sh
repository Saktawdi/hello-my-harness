#!/usr/bin/env bash
# Copy editable seeds into a project. Global symlinks require an explicit --link.
set -euo pipefail
unset CDPATH

usage() {
  cat <<'HELP'
Usage: bash scripts/bootstrap.sh --target DIR [--stage prototype|mvp|production]
                                 [--with-openspec] [--force] [--link]
       bash scripts/bootstrap.sh --link

  --target DIR     Create missing AGENTS.md, LESSONS.md and CHANGELOG.md.
  --stage STAGE    Render the project stage (default: prototype).
                   Also seed ARCHITECTURE.md for mvp and production.
  --with-openspec  Seed openspec/config.yaml, specs/ and changes/.
  --force          Write a differing seed to an unused .harness-new sidecar.
  --link           Link global AGENTS.md and each personal skill under HOME.
  -h, --help       Show this message.
Existing files and links are never replaced. No packages are installed.
HELP
}

die() { printf 'error: %s\n' "$*" >&2; exit 1; }
present() { [[ -e "$1" || -L "$1" ]]; }
root=$(cd -P -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)
target='' stage=prototype link=0 openspec=0 force=0 stage_set=0
while (($#)); do
  case $1 in
    --target|--stage)
      [[ -n ${2:-} && $2 != -* ]] || die "$1 needs a value (use ./ for leading dashes)"
      if [[ $1 == --target ]]; then target=$2; else stage=$2; stage_set=1; fi
      shift 2 ;;
    --with-openspec) openspec=1; shift ;;
    --force) force=1; shift ;;
    --link) link=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) die "unknown option: $1 (see --help)" ;;
  esac
done
if [[ -z $target ]]; then
  ((link && !openspec && !force && !stage_set)) || die 'supply --target DIR or --link alone'
fi
case $stage in
  prototype) label=Prototype ;;
  mvp) label=MVP ;;
  production) label=Production ;;
  *) die 'stage must be prototype, mvp or production' ;;
esac
if ((link)); then
  [[ -n ${HOME:-} && -d $HOME ]] || die 'check HOME before linking'
fi

logging='小型原型保持输出简洁。中大型项目或 Track 2 在设计时分离业务与系统日志，统一切面、链路上下文和脱敏。'
if [[ $stage != prototype ]]; then
  logging='在设计时分离 `business` 与 `system` 通道，统一入口切面、`request_id` / `trace_id` 透传与脱敏，探活与静态资源静默。'
fi
render() {
  if [[ $1 == "$root/templates/AGENTS.seed.md" ]]; then
    sed -e "s|{{STAGE}}|$label|g" -e "s|{{LOGGING}}|$logging|g" "$1"
  else
    cat -- "$1"
  fi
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
    if present "$dest"; then
      printf 'keep  %s (compare or move the previous candidate first)\n' "$dest"
      return
    fi
  fi
  (set -C; render "$src" > "$dest") || die "cannot create $dest"
  printf 'write %s\n' "$dest"
}

seed_openspec() {
  local dir=$1/openspec
  mkdir -p -- "$dir"
  if present "$dir/config.yml"; then
    printf 'keep  %s/config.yml (merge preset manually)\n' "$dir"
  elif present "$dir/config.yaml"; then
    # A store pointer must not silently become a project-local planning root.
    seed "$root/presets/openspec/config.yaml" "$dir/config.yaml"
  else
    mkdir -p -- "$dir/specs" "$dir/changes"
    seed "$root/presets/openspec/config.yaml" "$dir/config.yaml"
  fi
}

link_one() {
  local src=$1 dest=$2
  if present "$dest"; then
    if [[ -L $dest && $dest -ef $src ]]; then
      printf 'linked %s\n' "$dest"
    else
      printf 'keep  %s (already exists, compare manually)\n' "$dest"
    fi
    return
  fi
  # Git Bash can copy instead of linking by default. Require a native symlink.
  if [[ $OSTYPE == msys* || $OSTYPE == cygwin* ]]; then
    MSYS=winsymlinks:nativestrict CYGWIN=winsymlinks:nativestrict ln -s -- "$src" "$dest" ||
      die 'native symlinks unavailable, check Windows Developer Mode or symlink privileges'
  else
    ln -s -- "$src" "$dest"
  fi
  [[ -L $dest && $dest -ef $src ]] || die "expected a real symlink: $dest"
  printf 'link  %s -> %s\n' "$dest" "$src"
}

if [[ -n $target ]]; then
  mkdir -p -- "$target"
  target=$(cd -P -- "$target" && pwd -P)
  [[ ! $target -ef $root ]] || die 'choose a project outside the harness root'
  if ((openspec)) && [[ -L $target/openspec || ( -e $target/openspec && ! -d $target/openspec ) ]]; then
    die "expected a local directory: $target/openspec"
  fi
  seed "$root/templates/AGENTS.seed.md" "$target/AGENTS.md"
  seed "$root/templates/LESSONS.seed.md" "$target/LESSONS.md"
  seed "$root/templates/CHANGELOG.seed.md" "$target/CHANGELOG.md"
  if [[ $stage != prototype ]]; then
    seed "$root/templates/ARCHITECTURE.seed.md" "$target/ARCHITECTURE.md"
  fi
  if ((openspec)); then seed_openspec "$target"; fi
fi
if ((link)); then
  mkdir -p -- "$HOME/.codex" "$HOME/.agents/skills"
  link_one "$root/global/AGENTS.global.md" "$HOME/.codex/AGENTS.md"
  for skill in "$root"/skills/*; do
    [[ -d $skill && -f $skill/SKILL.md ]] || continue
    link_one "$skill" "$HOME/.agents/skills/${skill##*/}"
  done
fi
