#!/usr/bin/env bash
set -euo pipefail
output=$(cd -- "$1" && pwd)
repo=$(cd -- "$(dirname -- "$0")/../.." && pwd)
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
for binary in zipwiz zipwiz-desktop zipwiz-launcher; do
    [[ "$(lipo -archs "$intel/MacOS/$binary")" == x86_64 ]]
    [[ "$(lipo -archs "$arm/MacOS/$binary")" == arm64 ]]
    lipo -create "$intel/MacOS/$binary" "$arm/MacOS/$binary" -output "$stage/$binary"
    chmod 755 "$stage/$binary"
    mv -f "$stage/$binary" "$dest/MacOS/$binary"
done

resources="$dest/Resources"
mv "$resources/7zip" "$stage/arm-backend"
mkdir "$resources/7zip"
mv "$stage/arm-backend" "$resources/7zip/apple-silicon"
ditto "$intel/Resources/7zip" "$resources/7zip/intel"
lipo -verify_arch x86_64 "$resources/7zip/intel/7zz"
lipo -verify_arch arm64 "$resources/7zip/apple-silicon/7zz"
{
    printf 'Intel (x86_64) third-party notices\n\n'
    cat "$intel/Resources/THIRD-PARTY-NOTICES.txt"
    printf '\nApple Silicon (arm64) third-party notices\n\n'
    cat "$arm/Resources/THIRD-PARTY-NOTICES.txt"
} > "$resources/THIRD-PARTY-NOTICES.txt"
cp "$intel/Resources/COPYRIGHT-library.html" "$resources/COPYRIGHT-library-intel.html"
for binary in zipwiz zipwiz-desktop; do
    codesign --force --sign - --timestamp=none "$dest/MacOS/$binary"
done
codesign --force --sign - --timestamp=none "$app"
codesign --verify --all-architectures --deep --strict "$app"
for binary in zipwiz zipwiz-desktop zipwiz-launcher; do
    lipo -verify_arch x86_64 arm64 "$dest/MacOS/$binary"
done
version=$(plutil -extract CFBundleShortVersionString raw -o - "$dest/Info.plist")
python3 "$repo/packaging/test-cli.py" "$dest/MacOS/zipwiz" "$version" "$resources/7zip/apple-silicon/7zz"
if arch -x86_64 /usr/bin/true 2>/dev/null; then
    arch -x86_64 "$dest/MacOS/zipwiz" --version | grep -Fx "zipwiz $version"
    arch -x86_64 "$resources/7zip/intel/7zz" i | grep -F Rar5 >/dev/null
fi
ln -s /Applications "$stage/payload/Applications"
ln -s 'ZipWiz.app/Contents/Resources/Finder Quick Actions' "$stage/payload/Finder Quick Actions"
hdiutil create -ov -volname ZipWiz -srcfolder "$stage/payload" -fs HFS+ -format UDZO \
    "$output/zipwiz-macos-universal.dmg"
hdiutil verify "$output/zipwiz-macos-universal.dmg"
