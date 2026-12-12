#!/usr/bin/env bash
set -euo pipefail

version=$1
binaries=$(realpath "$2")
notices=$(realpath "$3")
mkdir -p "$4"
output=$(realpath "$4")
backend=$(realpath "$5")
arch=$6
case "$arch" in x64) deb_arch=amd64 ;; arm64) deb_arch=arm64 ;; *) exit 2 ;; esac
repo=$(cd -- "$(dirname -- "$0")/../.." && pwd)
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
[[ -x "$backend/7zz" ]]
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT

cli="$stage/cli"
portable="$stage/portable"
deb="$stage/deb"
mkdir -p "$cli" "$portable/backends/7zip" "$deb/DEBIAN" "$deb/usr/bin" \
    "$deb/usr/share/doc/zipwiz" "$deb/usr/lib/zipwiz/7zip" "$stage/debian"
install -m 755 "$binaries/zipwiz" "$cli/"
install -m 644 "$repo/LICENSE" "$notices/THIRD-PARTY-NOTICES.txt" "$notices/COPYRIGHT-library.html" "$cli/"
if [[ -f "$repo/NOTICE" ]]; then install -m 644 "$repo/NOTICE" "$cli/"; fi
cp -a "$cli"/. "$portable/"
install -m 755 "$binaries/zipwiz-desktop" "$portable/"
cp -a "$backend"/. "$portable/backends/7zip/"
cp -a "$repo/integrations/linux/share" "$portable/"
install -Dm 644 "$repo/site/assets/zipwiz.png" \
    "$portable/share/icons/hicolor/256x256/apps/com.batchrouter.ZipWiz.png"
mkdir -p "$portable/share/kservices5/ServiceMenus"
for menu in "$portable/share/kio/servicemenus/"*.desktop; do
    chmod 755 "$menu"
    install -m 644 "$menu" "$portable/share/kservices5/ServiceMenus/"
done
desktop-file-validate "$portable/share/applications/com.batchrouter.ZipWiz.desktop"
tar -czf "$output/zipwiz-linux-$arch-cli.tar.gz" -C "$cli" .
tar -czf "$output/zipwiz-linux-$arch.tar.gz" -C "$portable" .

install -m 755 "$portable/zipwiz" "$portable/zipwiz-desktop" "$deb/usr/bin/"
cp -a "$portable/share"/. "$deb/usr/share/"
cp -a "$backend"/. "$deb/usr/lib/zipwiz/7zip/"
install -m 644 "$cli/LICENSE" "$deb/usr/share/doc/zipwiz/copyright"
install -m 644 "$cli/THIRD-PARTY-NOTICES.txt" "$cli/COPYRIGHT-library.html" "$deb/usr/share/doc/zipwiz/"
if [[ -f "$cli/NOTICE" ]]; then install -m 644 "$cli/NOTICE" "$deb/usr/share/doc/zipwiz/"; fi
cat > "$stage/debian/control" <<CONTROL
Source: zipwiz
Maintainer: ZipWiz contributors <maintainers@batchrouter.com>

Package: zipwiz
Architecture: $deb_arch
Description: Create and extract archives
CONTROL
dependencies=$(cd -- "$stage" && dpkg-shlibdeps -O \
    "$deb/usr/bin/zipwiz" "$deb/usr/bin/zipwiz-desktop" "$deb/usr/lib/zipwiz/7zip/7zz")
cat > "$deb/DEBIAN/control" <<CONTROL
Package: zipwiz
Version: $version
Architecture: $deb_arch
Section: utils
Priority: optional
Maintainer: ZipWiz contributors <maintainers@batchrouter.com>
Homepage: https://batchrouter.github.io/ZipWiz/
Depends: ${dependencies#shlibs:Depends=}, libegl1, libgl1, libwayland-client0, libwayland-cursor0, libx11-6, libx11-xcb1, libxcb1, libxcursor1, libxi6, libxkbcommon0, libxkbcommon-x11-0, libxrandr2, xdg-utils
Recommends: libgl1-mesa-dri, python3-nautilus
Description: Create and extract archives
 ZipWiz provides a graphical archive manager, a command-line utility, and
 file-manager integration for Nautilus and Dolphin.
CONTROL
chmod 755 "$deb"
dpkg-deb --root-owner-group --build "$deb" "$output/zipwiz-linux-$arch.deb"
