#!/usr/bin/env bash
# Prepare the tagged sources and locked dependencies for offline COPR builders.
set -euo pipefail

tag=$1
if [[ ! $tag =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  echo "Expected a stable release tag (vX.Y.Z)" >&2
  exit 1
fi
version=${tag#v}
output=$(realpath -m "$2")
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
mkdir -p "$output" "$root/SOURCES" "$root/rustatio-$version/.cargo"
git archive "refs/tags/$tag" Cargo.toml Cargo.lock LICENSE crates ui scripts/set-version.sh |
  tar -x -C "$root/rustatio-$version"

(
  cd "$root/rustatio-$version"
  cargo vendor --locked vendor > .cargo/config.toml
  test -s .cargo/config.toml
  bash scripts/set-version.sh "$version"
  # Refresh only the workspace versions using the vendored crates.
  cargo metadata --offline --format-version 1 > /dev/null
  # npm selects native optional dependencies by CPU. Both builders share this cache.
  for cpu in x64 arm64; do
    npm ci --prefix ui --cpu="$cpu" --cache "$PWD/npm-cache" --ignore-scripts --no-audit --no-fund
  done
  rm -rf ui/node_modules npm-cache/_logs
)
tar -C "$root" -czf "$root/SOURCES/rustatio-$version.tar.gz" "rustatio-$version"

cat > "$root/rustatio.spec" <<SPEC
Name:           rustatio
Version:        $version
Release:        1%{?dist}
Summary:        Modern BitTorrent ratio faker
License:        MIT
URL:            https://github.com/takitsu21/rustatio
Source0:        %{name}-%{version}.tar.gz
ExclusiveArch:  x86_64 aarch64
BuildRequires:  cargo gcc-c++ cmake make npm
BuildRequires:  pkgconfig(webkit2gtk-4.1) pkgconfig(dbus-1)
BuildRequires:  desktop-file-utils
Requires:       libayatana-appindicator3.so.1()(64bit)
SPEC

cat >> "$root/rustatio.spec" <<'SPEC'

%description
Rustatio desktop application for simulating BitTorrent tracker activity.

%prep
%autosetup -N
# Fedora checks executable debug sources for shebangs; Rust attributes start with #!.
find vendor -type f -name '*.rs' -perm /111 -exec chmod a-x {} +

%build
npm ci --prefix ui --cache "$PWD/npm-cache" --offline --ignore-scripts --no-audit --no-fund
# Vite resolves the browser-only dynamic import even though Tauri skips it.
mkdir -p ui/src/lib/wasm
echo 'throw new Error("WASM is unavailable in the desktop build");' > ui/src/lib/wasm/rustatio_wasm.js
npm run build --prefix ui
export CARGO_PROFILE_RELEASE_LTO=false
export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
cargo build --frozen --release -p rustatio --features tauri/custom-protocol -j %{_smp_build_ncpus}
# The Tauri CLI patches this marker when bundling an RPM so the updater uses rpm -U.
sed -i 's/__TAURI_BUNDLE_TYPE_VAR_UNK/__TAURI_BUNDLE_TYPE_VAR_RPM/g' target/release/rustatio-desktop

%install
install -Dm755 target/release/rustatio-desktop "%{buildroot}%{_bindir}/rustatio-desktop"
for size in 32 128 256 512; do
    install -Dm644 "crates/rustatio-desktop/icons/icon_$size.png" \
        "%{buildroot}%{_datadir}/icons/hicolor/${size}x${size}/apps/rustatio-desktop.png"
done
install -Dm644 crates/rustatio-desktop/icons/icon.png \
    "%{buildroot}%{_datadir}/icons/hicolor/1024x1024/apps/rustatio-desktop.png"
mkdir -p "%{buildroot}%{_datadir}/applications"
cat > "%{buildroot}%{_datadir}/applications/Rustatio.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Rustatio
Exec=rustatio-desktop
Icon=rustatio-desktop
StartupWMClass=rustatio-desktop
Categories=Network;
DESKTOP

%check
desktop-file-validate "%{buildroot}%{_datadir}/applications/Rustatio.desktop"
test -s ui/dist/index.html
test -x "%{buildroot}%{_bindir}/rustatio-desktop"
grep -aq '__TAURI_BUNDLE_TYPE_VAR_RPM' "%{buildroot}%{_bindir}/rustatio-desktop"
! grep -aq '__TAURI_BUNDLE_TYPE_VAR_UNK' "%{buildroot}%{_bindir}/rustatio-desktop"

%files
%license LICENSE
%{_bindir}/rustatio-desktop
%{_datadir}/applications/Rustatio.desktop
%{_datadir}/icons/hicolor/*/apps/rustatio-desktop.png
SPEC

rpmbuild -bs --define "_topdir $root" --define "_srcrpmdir $output" "$root/rustatio.spec"
