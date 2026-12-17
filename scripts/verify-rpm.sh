#!/usr/bin/env bash
set -euo pipefail

# Trust only the published Rustatio key, even on runners with other RPM keys.
db=$(mktemp -d)
trap 'rm -rf "$db"' EXIT
rpmkeys --dbpath "$db" --import docs/rustatio-rpm.asc
# Older RPM versions can report success for digests alone.
LC_ALL=C rpmkeys --dbpath "$db" --define '_pkgverify_level all' --checksig --verbose "$1" |
  tee "$db/result"
grep -Eiq 'signature.*: OK$' "$db/result"
