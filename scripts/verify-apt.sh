#!/usr/bin/env bash
# Run in a clean Ubuntu container with the staged repository mounted at /repo.
set -euo pipefail

sed 's|^URIs: https://takitsu21.github.io/rustatio/apt$|URIs: file:/repo|' \
  /repo/rustatio.sources > /tmp/rustatio.sources
apt_options=(
  -o Dir::Etc::sourcelist=/tmp/rustatio.sources
  -o Dir::Etc::sourceparts=-
  -o APT::Architectures::=amd64
  -o APT::Architectures::=arm64
)
cd /tmp
apt-get "${apt_options[@]}" update --error-on=any
for arch in amd64 arm64; do
  apt-get "${apt_options[@]}" download "rustatio:$arch=$VERSION"
  cmp "rustatio_${VERSION}_${arch}.deb" "/repo/pool/$arch/Rustatio_${VERSION}_${arch}.deb"
done
