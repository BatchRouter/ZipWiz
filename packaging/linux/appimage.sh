#!/usr/bin/env bash
# Build the single-file AppImage from the portable archive made by package.sh.
set -euo pipefail

version=$1
output=$(realpath "$2")
arch=$3
tool_url=https://github.com/AppImage/appimagetool/releases/download/1.9.1
runtime_url=https://github.com/AppImage/type2-runtime/releases/download/20251108
license_url=https://raw.githubusercontent.com/AppImage/type2-runtime/20251108/LICENSE
license_sha=aa154fc9070614bbe7921f89db11efd1dba7a1f3a41685958110e2230f9c0ca1
case "$arch" in
    x64)
        machine=x86_64
        tool_sha=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0
        runtime_sha=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d ;;
    arm64)
        machine=aarch64
        tool_sha=f0837e7448a0c1e4e650a93bb3e85802546e60654ef287576f46c71c126a9158
        runtime_sha=00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444 ;;
    *) exit 2 ;;
esac
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT

fetch() {
    curl -q -fsSL --retry 3 --proto '=https' --proto-redir '=https' -o "$3" "$1"
    echo "$2  $3" | sha256sum --check --strict --quiet
}
fetch "$tool_url/appimagetool-$machine.AppImage" "$tool_sha" "$stage/appimagetool"
fetch "$runtime_url/runtime-$machine" "$runtime_sha" "$stage/runtime"
fetch "$license_url" "$license_sha" "$stage/runtime-license"
chmod 755 "$stage/appimagetool"

app="$stage/ZipWiz.AppDir"
bin="$app/usr/bin"
docs="$app/usr/share/doc/zipwiz"
id=com.batchrouter.ZipWiz
mkdir -p "$bin"
# The app finds 7-Zip in backends/ beside its executable.
tar -xzf "$output/zipwiz-linux-$arch.tar.gz" -C "$bin"
mv "$bin/share" "$app/usr/share"
# File-manager actions need an installed zipwiz-desktop command, so they stay in the packages.
rm -r "$app/usr/share/kio" "$app/usr/share/kservices5" "$app/usr/share/nautilus-python"
mkdir -p "$docs"
for notice in LICENSE NOTICE THIRD-PARTY-NOTICES.txt COPYRIGHT-library.html; do
    if [[ -f "$bin/$notice" ]]; then mv "$bin/$notice" "$docs/"; fi
done
install -m 644 "$stage/runtime-license" "$docs/APPIMAGE-RUNTIME-LICENSE.txt"
# The window needs libxkbcommon-x11 on X11, and some desktops do not install it. Carry it with
# the two libraries it must match. AppRun uses them only when the system has no copy.
mkdir -p "$app/usr/lib/fallback"
for library in libxkbcommon.so.0:libxkbcommon0 libxkbcommon-x11.so.0:libxkbcommon-x11-0 libxcb-xkb.so.1:libxcb-xkb1; do
    install -m 644 "/usr/lib/$machine-linux-gnu/${library%%:*}" "$app/usr/lib/fallback/"
    install -m 644 "/usr/share/doc/${library#*:}/copyright" "$docs/${library#*:}-copyright.txt"
done
sed "/^Type=/a X-AppImage-Version=$version" "$app/usr/share/applications/$id.desktop" > "$app/$id.desktop"
cp "$app/usr/share/icons/hicolor/256x256/apps/$id.png" "$app/"
ln -s "$id.png" "$app/.DirIcon"
cat > "$app/AppRun" <<'APPRUN'
#!/bin/sh
# Open the desktop app, or the CLI when the AppImage is started under the name zwz.
here=$(dirname -- "$(readlink -f -- "$0")")
case "${ARGV0:-}" in
    zwz|*/zwz) exec "$here/usr/bin/zwz" "$@" ;;
esac
if ! PATH="$PATH:/usr/sbin:/sbin" ldconfig -p 2>/dev/null | grep -q 'libxkbcommon-x11\.so\.0'; then
    export LD_LIBRARY_PATH="$here/usr/lib/fallback${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
fi
exec "$here/usr/bin/zipwiz-desktop" "$@"
APPRUN
chmod 755 "$app/AppRun"

# Extract and run, because build hosts and containers may not have FUSE.
ARCH=$machine APPIMAGE_EXTRACT_AND_RUN=1 "$stage/appimagetool" --no-appstream \
    --runtime-file "$stage/runtime" "$app" "$stage/ZipWiz.AppImage"
install -m 755 "$stage/ZipWiz.AppImage" "$output/zipwiz-linux-$arch.AppImage"
