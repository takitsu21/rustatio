#!/usr/bin/env bash
set -euo pipefail

version=$1
packages=$(realpath "$2")
repo=$3
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]

GNUPGHOME=$(mktemp -d)
export GNUPGHOME
trap 'rm -rf "$GNUPGHOME"' EXIT

# Keep the signing key out of the Pages artifact. APT trusts only the
# public key already distributed for Rustatio RPM releases.
mkdir "$repo"
cat > "$repo/rustatio.sources" <<'EOF'
Types: deb
URIs: https://takitsu21.github.io/rustatio/apt
Suites: stable
Components: main
Architectures: amd64 arm64
Signed-By:
EOF
# Deb822 requires indented continuation lines and a dot for blank lines.
sed -e 's/^$/./' -e 's/^/ /' docs/rustatio-rpm.asc >> "$repo/rustatio.sources"
cd "$repo"
for arch in amd64 arm64; do
  deb="$packages/Rustatio_${version}_${arch}.deb"
  test "$(dpkg-deb -f "$deb" Package)" = rustatio
  test "$(dpkg-deb -f "$deb" Version)" = "$version"
  test "$(dpkg-deb -f "$deb" Architecture)" = "$arch"

  index="dists/stable/main/binary-$arch"
  mkdir -p "$index" "pool/$arch"
  cp "$deb" "pool/$arch/"
  apt-ftparchive packages "pool/$arch" > "$index/Packages"
  gzip -n -c "$index/Packages" > "$index/Packages.gz"
done

apt-ftparchive \
  -o APT::FTPArchive::Release::Origin=Rustatio \
  -o APT::FTPArchive::Release::Label=Rustatio \
  -o APT::FTPArchive::Release::Suite=stable \
  -o APT::FTPArchive::Release::Codename=stable \
  -o APT::FTPArchive::Release::Architectures="amd64 arm64" \
  -o APT::FTPArchive::Release::Components=main \
  release dists/stable > "$GNUPGHOME/Release"
mv "$GNUPGHOME/Release" dists/stable/

gpg --batch --import <<< "${SIGNING_KEY:?Missing signing key}"
gpg --batch --pinentry-mode loopback --passphrase-fd 0 --digest-algo SHA256 \
  --clearsign -o dists/stable/InRelease dists/stable/Release <<< "$PASSPHRASE"
