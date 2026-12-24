#!/usr/bin/env bash
set -euo pipefail

output=$(cd -- "$1" && pwd)
repo=$(cd -- "$(dirname -- "$0")/.." && pwd)
cp "$repo/install.sh" "$output/"

cd "$output"
assets=(install.sh zipwiz-macos-universal.dmg)
for arch in x64 arm64; do
    assets+=("zipwiz-windows-$arch-setup.exe" "zipwiz-windows-$arch-portable.zip" "zipwiz-windows-$arch-cli.zip")
    assets+=("zipwiz-linux-$arch.deb" "zipwiz-linux-$arch.rpm" "zipwiz-linux-$arch.tar.gz" "zipwiz-linux-$arch-cli.tar.gz" "zipwiz-linux-$arch.AppImage")
done
for arch in intel apple-silicon; do
    assets+=("zipwiz-macos-$arch.dmg" "zipwiz-macos-$arch.tar.gz" "zipwiz-macos-$arch-cli.tar.gz")
done
diff -u <(printf '%s\n' "${assets[@]}" | LC_ALL=C sort) <(printf '%s\n' * | LC_ALL=C sort)
for asset in "${assets[@]}"; do test -s "$asset"; done
sha256sum "${assets[@]}" > SHA256SUMS
sha256sum --check SHA256SUMS
