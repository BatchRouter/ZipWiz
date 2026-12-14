#!/usr/bin/env bash
set -euo pipefail

version=$1
platform=$2
binaries=$(cd -- "$3" && pwd)
notices=$(cd -- "$4" && pwd)
mkdir -p "$5"
output=$(cd -- "$5" && pwd)
backend=$(cd -- "$6" && pwd)
repo=$(cd -- "$(dirname -- "$0")/../.." && pwd)
case "$platform" in
    intel) cpu=x86_64 ;;
    apple-silicon) cpu=arm64 ;;
    *) exit 2 ;;
esac
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
[[ -x "$backend/7zz" ]]
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT

cli="$stage/cli"
payload="$stage/payload"
app="$payload/ZipWiz.app"
contents="$app/Contents"
mkdir -p "$cli" "$contents/MacOS" "$contents/Resources/7zip"
install -m 755 "$binaries/zwz" "$cli/"
install -m 755 "$binaries/zwz" "$binaries/zipwiz-desktop" "$contents/MacOS/"
install -m 644 "$repo/LICENSE" "$notices/THIRD-PARTY-NOTICES.txt" "$notices/COPYRIGHT-library.html" "$cli/"
if [[ -f "$repo/NOTICE" ]]; then install -m 644 "$repo/NOTICE" "$cli/"; fi
for file in "$cli"/*; do
    [[ "$(basename -- "$file")" == zwz ]] || install -m 644 "$file" "$contents/Resources/"
done
cp -R "$backend"/. "$contents/Resources/7zip/"
install -m 644 "$repo/site/assets/zipwiz.icns" "$contents/Resources/ZipWiz.icns"
python3 "$repo/packaging/macos/make-plists.py" "$contents" "$version"
plutil -lint "$contents/Info.plist"
swiftc -swift-version 5 -O -target "$cpu-apple-macos12.0" \
    "$repo/integrations/macos/Launch.swift" -o "$contents/MacOS/zipwiz-launcher"

codesign --force --sign - --timestamp=none "$cli/zwz"
for binary in zwz zipwiz-desktop; do
    codesign --force --sign - --timestamp=none "$contents/MacOS/$binary"
done
codesign --force --sign - --timestamp=none "$app"
codesign --verify --deep --strict "$app"
tar -czf "$output/zipwiz-macos-$platform-cli.tar.gz" -C "$cli" .
tar -czf "$output/zipwiz-macos-$platform.tar.gz" -C "$payload" ZipWiz.app
ln -s /Applications "$payload/Applications"
ln -s 'ZipWiz.app/Contents/Resources/Finder Quick Actions' "$payload/Finder Quick Actions"
# Hosted macOS runners sometimes refuse hdiutil with "Resource busy"; retry before failing.
for attempt in 1 2 3 4 5; do
    hdiutil create -ov -volname ZipWiz -srcfolder "$payload" -fs HFS+ -format UDZO \
        "$output/zipwiz-macos-$platform.dmg" && break
    [ "$attempt" -lt 5 ] || exit 1
    sleep $((attempt * 3))
done
