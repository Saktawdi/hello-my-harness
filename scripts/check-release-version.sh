#!/usr/bin/env bash
# Run from the repository root in both release jobs, before trusting any asset.
set -euo pipefail
python=python3
if [[ ${RUNNER_OS:-} == Windows ]]; then python=python; fi
version=$("$python" -c 'import tomllib; print(tomllib.load(open("Cargo.toml", "rb"))["workspace"]["package"]["version"])')
if [[ ! $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ || $GITHUB_REF_NAME != "v$version" ]]; then
  echo 'Release tag does not match workspace.package.version' >&2
  exit 1
fi
