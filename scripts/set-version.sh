#!/usr/bin/env bash
# Set the workspace version in Cargo.toml for release builds.
#
# The version is computed from git tags by `svu` in the release workflow, then
# applied to a clean checkout before building. Cargo.toml keeps a development
# placeholder so no release version is ever committed.
set -euo pipefail

usage() {
  echo "usage: $0 <major.minor.patch>" >&2
}

if [[ $# -ne 1 ]]; then
  usage
  exit 2
fi

version=$1

if [[ ! $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  echo "error: invalid version '$version' (expected MAJOR.MINOR.PATCH)" >&2
  exit 1
fi

root_dir=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)

if [[ ! -f "$root_dir/Cargo.toml" ]]; then
  echo "error: $root_dir/Cargo.toml not found" >&2
  exit 1
fi

# Replace only the version key inside [workspace.package]. Other version keys
# (package, dependency) must never be rewritten.
update_manifest() {
  local manifest=$1
  local temp

  if [[ ! -f "$manifest" ]]; then
    echo "error: $manifest not found" >&2
    return 1
  fi

  temp=$(mktemp)

  sed -e "/^\[workspace\.package\][[:space:]]*\$/,/^\[/ s/^version[[:space:]]*=.*/version = \"$version\"/" \
    "$manifest" > "$temp"

  local section
  section=$(sed -n '/^\[workspace\.package\][[:space:]]*$/,/^\[/p' "$temp")

  if ! grep -Eq "^version[[:space:]]*=[[:space:]]*\"$version\"[[:space:]]*$" <<< "$section"; then
    rm -f "$temp"
    echo "error: no [workspace.package] version found in $manifest" >&2
    return 1
  fi

  cat "$temp" > "$manifest"
  rm -f "$temp"
}

update_manifest "$root_dir/Cargo.toml"

echo "Set workspace version to $version"
