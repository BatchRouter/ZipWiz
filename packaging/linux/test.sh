#!/usr/bin/env bash
set -euo pipefail

version=$1
output=$(realpath "$2")
arch=$3
repo=$(cd -- "$(dirname -- "$0")/../.." && pwd)
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT

mkdir "$stage/cli" "$stage/full" "$stage/rpm" "$stage/home"
mkdir -m 700 "$stage/runtime"
tar -xzf "$output/zipwiz-linux-$arch-cli.tar.gz" -C "$stage/cli"
tar -xzf "$output/zipwiz-linux-$arch.tar.gz" -C "$stage/full"
rpm2cpio "$output/zipwiz-linux-$arch.rpm" | (cd "$stage/rpm" && cpio -id --quiet)
[[ ! -e "$stage/cli/zipwiz-desktop" && ! -e "$stage/cli/backends" ]]
for directory in "$stage/cli" "$stage/full" "$stage/rpm/usr/share/doc/zipwiz"; do
    [[ -s "$directory/THIRD-PARTY-NOTICES.txt" ]]
done
python3 "$repo/packaging/test-cli.py" "$stage/cli/zwz" "$version"
python3 "$repo/packaging/test-cli.py" "$stage/full/zwz" "$version" "$stage/full/backends/7zip/7zz"
python3 "$repo/packaging/test-cli.py" "$stage/rpm/usr/bin/zwz" "$version"
"$stage/rpm/usr/lib/zipwiz/7zip/7zz" i > "$stage/rpm-formats"
grep -Fq Rar5 "$stage/rpm-formats"

deb="$output/zipwiz-linux-$arch.deb"
[[ "$(dpkg-deb -f "$deb" Package)" == zipwiz ]]
[[ "$(dpkg-deb -f "$deb" Version)" == "$version" ]]
sudo apt-get install -y --no-install-recommends "$deb"
python3 "$repo/packaging/test-cli.py" /usr/bin/zwz "$version" /usr/lib/zipwiz/7zip/7zz
desktop-file-validate /usr/share/applications/com.batchrouter.ZipWiz.desktop
test -f /usr/share/mime/packages/com.batchrouter.ZipWiz.xml
grep -Fq 'Exec=zipwiz-desktop --compress -- %F' /usr/share/kio/servicemenus/zipwiz-compress.desktop
grep -Fq 'Exec=zipwiz-desktop --extract -- %F' /usr/share/kservices5/ServiceMenus/zipwiz-extract.desktop
python3 -c 'import ast; ast.parse(open("/usr/share/nautilus-python/extensions/zipwiz.py").read())'

check_window() {
    env -u WAYLAND_DISPLAY HOME="$stage/home" XDG_RUNTIME_DIR="$stage/runtime" \
        LIBGL_ALWAYS_SOFTWARE=1 xvfb-run -a -s "-screen 0 1280x920x24 -noreset -nolisten tcp" bash -se "$1" <<'LAUNCH'
# xvfb-run can return before its display accepts connections. Without -noreset, the display
# also restarts after each xdotool call.
for ((attempt=0; attempt<40; attempt++)); do
    if xdotool getdisplaygeometry >/dev/null 2>&1; then break; fi
    sleep 0.25
done
"$1" &
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true' EXIT
for ((attempt=0; attempt<100; attempt++)); do
    kill -0 "$app"
    if xdotool search --onlyvisible --pid "$app" --name 'ZipWiz' >/dev/null 2>&1; then
        exit 0
    fi
    sleep 0.25
done
echo "$1 did not display a ZipWiz window." >&2
exit 1
LAUNCH
}
check_window /usr/bin/zipwiz-desktop

sudo apt-get remove -y zipwiz
[[ ! -e /usr/bin/zwz && ! -e /usr/bin/zipwiz-desktop ]]
[[ ! -e /usr/share/applications/com.batchrouter.ZipWiz.desktop ]]
[[ ! -e /usr/share/nautilus-python/extensions/zipwiz.py ]]
[[ ! -e /usr/share/kio/servicemenus/zipwiz-compress.desktop ]]
[[ ! -e /usr/share/kservices5/ServiceMenus/zipwiz-extract.desktop ]]

# With the DEB removed, the AppImage can only use the files it carries. Extract and run,
# because build hosts and containers may not have FUSE.
appimage="$output/zipwiz-linux-$arch.AppImage"
[[ -x "$appimage" ]]
mkdir "$stage/appimage"
(cd "$stage/appimage" && "$appimage" --appimage-extract > /dev/null)
appdir="$stage/appimage/squashfs-root"
desktop-file-validate "$appdir/com.batchrouter.ZipWiz.desktop"
for notice in bin/LICENSE bin/THIRD-PARTY-NOTICES.txt share/doc/appimage-runtime/LICENSE \
    share/doc/libxkbcommon0/copyright share/doc/libxkbcommon-x11-0/copyright share/doc/libxcb-xkb1/copyright; do
    [[ -s "$appdir/usr/$notice" ]]
done
bash "$BUILDWIZ/linux/test-appimage.sh" "$appimage" "$version" ZipWiz
cp "$appimage" "$stage/appimage/zwz"
APPIMAGE_EXTRACT_AND_RUN=1 python3 "$repo/packaging/test-cli.py" "$stage/appimage/zwz" "$version" \
    "$appdir/usr/bin/backends/7zip/7zz"
check_window "$appdir/AppRun"
# Desktops without libxkbcommon-x11 must get the copy in the AppImage.
sudo dpkg --remove --force-depends libxkbcommon-x11-0
if ldconfig -p | grep -F libxkbcommon-x11.so.0; then exit 1; fi
check_window "$appdir/AppRun"
