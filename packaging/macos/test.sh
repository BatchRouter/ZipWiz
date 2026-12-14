#!/usr/bin/env bash
set -euo pipefail

version=$1
platform=$2
output=$(cd -- "$3" && pwd)
repo=$(cd -- "$(dirname -- "$0")/../.." && pwd)
stage=$(mktemp -d)
mounted=
cleanup() {
    if [[ -n "$mounted" ]]; then
        hdiutil detach "$mounted" -quiet || hdiutil detach -force "$mounted" -quiet || return
    fi
    rm -rf -- "$stage"
}
trap cleanup EXIT
mkdir "$stage/cli" "$stage/archive" "$stage/mount" "$stage/installed" "$stage/bridge"

tar -xzf "$output/zipwiz-macos-$platform-cli.tar.gz" -C "$stage/cli"
tar -xzf "$output/zipwiz-macos-$platform.tar.gz" -C "$stage/archive"
[[ ! -e "$stage/cli/zipwiz-desktop" && -s "$stage/cli/THIRD-PARTY-NOTICES.txt" ]]
python3 "$repo/packaging/test-cli.py" "$stage/cli/zwz" "$version"
codesign --verify --strict "$stage/cli/zwz"
codesign --verify --deep --strict "$stage/archive/ZipWiz.app"

for attempt in 1 2 3 4 5; do
    hdiutil attach -nobrowse -readonly -mountpoint "$stage/mount" "$output/zipwiz-macos-$platform.dmg" >/dev/null && break
    [ "$attempt" -lt 5 ] || exit 1
    sleep $((attempt * 3))
done
mounted="$stage/mount"
[[ "$(readlink "$mounted/Applications")" == /Applications ]]
app="$stage/installed/ZipWiz.app"
ditto "$mounted/ZipWiz.app" "$app"
contents="$app/Contents"
codesign --verify --deep --strict "$app"
[[ "$(plutil -extract CFBundleExecutable raw -o - "$contents/Info.plist")" == zipwiz-launcher ]]
python3 -c 'import plistlib,sys; p=plistlib.load(open(sys.argv[1], "rb")); assert p["UTExportedTypeDeclarations"][0]["UTTypeTagSpecification"]["public.filename-extension"] == ["zwz"]' "$contents/Info.plist"
for binary in zwz zipwiz-desktop zipwiz-launcher; do
    lipo "$contents/MacOS/$binary" -verify_arch "$(uname -m)"
done
test -s "$contents/Resources/THIRD-PARTY-NOTICES.txt"
python3 "$repo/packaging/test-cli.py" "$contents/MacOS/zwz" "$version" "$contents/Resources/7zip/7zz"
swift "$repo/packaging/macos/test-desktop.swift" "$app" "$version"

for mode in Compress Extract; do
    workflow="$contents/Resources/Finder Quick Actions/$mode with ZipWiz.workflow/Contents"
    plutil -lint "$workflow/Info.plist" "$workflow/document.wflow"
done

bridge="$stage/bridge/ZipWiz.app"
ditto "$app" "$bridge"
swiftc "$repo/packaging/macos/ShellFixture.swift" -o "$bridge/Contents/MacOS/zipwiz-desktop"
codesign --force --sign - --timestamp=none "$bridge/Contents/MacOS/zipwiz-desktop"
codesign --force --sign - --timestamp=none "$bridge"
one="$stage/first archive.zwz"
two="$stage/second archive.zwz"
touch "$one" "$two"
open -n -a "$bridge" "$one" "$two"
for ((attempt=0; attempt<100; attempt++)); do
    if [[ -s "$stage/bridge/selection.json" ]]; then break; fi
    sleep 0.1
done
python3 - "$stage/bridge/selection.json" "$one" "$two" <<'PY'
import json
from pathlib import Path
import sys
args = json.loads(Path(sys.argv[1]).read_bytes())
assert args[:2] == ["--extract", "--"], args
assert {Path(path).resolve() for path in args[2:]} == {Path(path).resolve() for path in sys.argv[2:]}, args
PY
