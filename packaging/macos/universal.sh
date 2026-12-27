#!/usr/bin/env bash
set -euo pipefail
output=$(cd -- "$1" && pwd)
repo=$(cd -- "$(dirname -- "$0")/../.." && pwd)
export MACOSX_DEPLOYMENT_TARGET=12.0
stage=$(mktemp -d "$output/.zipwiz-universal.XXXXXXXX")
trap 'rm -rf -- "$stage"' EXIT
mkdir "$stage/intel" "$stage/arm" "$stage/payload"
tar -xzf "$output/zipwiz-macos-intel.tar.gz" -C "$stage/intel"
tar -xzf "$output/zipwiz-macos-apple-silicon.tar.gz" -C "$stage/arm"

intel="$stage/intel/ZipWiz.app/Contents"
arm="$stage/arm/ZipWiz.app/Contents"
app="$stage/payload/ZipWiz.app"
dest="$app/Contents"
cmp "$intel/Info.plist" "$arm/Info.plist"
cmp "$intel/Resources/ZipWiz.icns" "$arm/Resources/ZipWiz.icns"
diff -qr "$intel/Resources/Finder Quick Actions" "$arm/Resources/Finder Quick Actions"
ditto "$stage/arm/ZipWiz.app" "$app"
for binary in zwz zipwiz-desktop zipwiz-launcher; do
    [[ "$(lipo "$intel/MacOS/$binary" -archs)" == x86_64 ]]
    [[ "$(lipo "$arm/MacOS/$binary" -archs)" == arm64 ]]
    lipo "$intel/MacOS/$binary" "$arm/MacOS/$binary" -create -output "$stage/$binary"
    chmod 755 "$stage/$binary"
    mv -f "$stage/$binary" "$dest/MacOS/$binary"
done

resources="$dest/Resources"
mv "$resources/7zip" "$stage/arm-backend"
mkdir "$resources/7zip"
mv "$stage/arm-backend" "$resources/7zip/apple-silicon"
ditto "$intel/Resources/7zip" "$resources/7zip/intel"
lipo "$resources/7zip/intel/7zz" -verify_arch x86_64
lipo "$resources/7zip/apple-silicon/7zz" -verify_arch arm64
{
    printf 'Intel (x86_64) third-party notices\n\n'
    cat "$intel/Resources/THIRD-PARTY-NOTICES.txt"
    printf '\nApple Silicon (arm64) third-party notices\n\n'
    cat "$arm/Resources/THIRD-PARTY-NOTICES.txt"
} > "$resources/THIRD-PARTY-NOTICES.txt"
cp "$intel/Resources/COPYRIGHT-library.html" "$resources/COPYRIGHT-library-intel.html"
for binary in zwz zipwiz-desktop; do
    codesign --force --sign - --timestamp=none "$dest/MacOS/$binary"
done
codesign --force --sign - --timestamp=none "$app"
codesign --verify --all-architectures --deep --strict "$app"
for binary in zwz zipwiz-desktop zipwiz-launcher; do
    lipo "$dest/MacOS/$binary" -verify_arch x86_64 arm64
done
version=$(plutil -extract CFBundleShortVersionString raw -o - "$dest/Info.plist")
python3 "$repo/packaging/test-cli.py" "$dest/MacOS/zwz" "$version" "$resources/7zip/apple-silicon/7zz"
if arch -x86_64 /usr/bin/true 2>/dev/null; then
    arch -x86_64 "$dest/MacOS/zwz" --version | grep -Fx "zwz $version"
    arch -x86_64 "$resources/7zip/intel/7zz" i | grep -F Rar5 >/dev/null
fi
ln -s /Applications "$stage/payload/Applications"
ln -s 'ZipWiz.app/Contents/Resources/Finder Quick Actions' "$stage/payload/Finder Quick Actions"
# Hosted macOS runners sometimes refuse hdiutil with "Resource busy"; retry before failing.
for attempt in 1 2 3 4 5; do
    hdiutil create -ov -volname ZipWiz -srcfolder "$stage/payload" -fs HFS+ -format UDZO \
        "$output/zipwiz-macos-universal.dmg" && break
    [ "$attempt" -lt 5 ] || exit 1
    sleep $((attempt * 3))
done
hdiutil verify "$output/zipwiz-macos-universal.dmg"
bash "$BUILDWIZ/macos/installer.sh" "$app" "$output/zipwiz-macos-universal.pkg"
bash "$BUILDWIZ/macos/test-installer.sh" "$output/zipwiz-macos-universal.pkg" "$app"
