#!/usr/bin/env bash
# Build the single-file AppImage from the portable archive made by package.sh.
set -euo pipefail

version=$1
output=$(realpath "$2")
arch=$3
repo=$(cd -- "$(dirname -- "$0")/../.." && pwd)
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT
tar -xzf "$output/zipwiz-linux-$arch.tar.gz" -C "$stage"
# File-manager actions need an installed zipwiz-desktop command, so they stay in the packages.
rm -r "$stage/share"
bash "$BUILDWIZ/linux/appimage.sh" "$stage" "$repo/integrations/linux/share/applications/com.batchrouter.ZipWiz.desktop" \
    "$repo/site/assets/zipwiz.png" zipwiz-desktop "$arch" "$version" "$output/zipwiz-linux-$arch.AppImage"
