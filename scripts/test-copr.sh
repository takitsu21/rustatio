#!/usr/bin/env bash
# Rebuild the source RPM in a network-disabled Fedora container.
set -euo pipefail

root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
rpmbuild --rebuild --define "_topdir $root" "$1"
arch=$(rpm --eval '%{_arch}')
package=("$root"/RPMS/"$arch"/rustatio-[0-9]*.rpm)
test "$(rpm -qp --qf '%{ARCH}' "${package[0]}")" = "$arch"
test "$(rpm -qp --qf '%{NAME}-%{VERSION}' "${package[0]}")" = "$(rpm -qp --qf '%{NAME}-%{VERSION}' "$1")"
rpm -qpR "${package[0]}" | grep 'libwebkit2gtk-4.1.so'
