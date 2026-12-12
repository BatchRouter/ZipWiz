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
python3 "$repo/packaging/test-cli.py" "$stage/cli/zipwiz" "$version"
python3 "$repo/packaging/test-cli.py" "$stage/full/zipwiz" "$version" "$stage/full/backends/7zip/7zz"
python3 "$repo/packaging/test-cli.py" "$stage/rpm/usr/bin/zipwiz" "$version"
"$stage/rpm/usr/lib/zipwiz/7zip/7zz" i > "$stage/rpm-formats"
grep -Fq Rar5 "$stage/rpm-formats"

deb="$output/zipwiz-linux-$arch.deb"
[[ "$(dpkg-deb -f "$deb" Package)" == zipwiz ]]
[[ "$(dpkg-deb -f "$deb" Version)" == "$version" ]]
sudo apt-get install -y --no-install-recommends "$deb"
python3 "$repo/packaging/test-cli.py" /usr/bin/zipwiz "$version" /usr/lib/zipwiz/7zip/7zz
desktop-file-validate /usr/share/applications/com.batchrouter.ZipWiz.desktop
test -f /usr/share/mime/packages/com.batchrouter.ZipWiz.xml
grep -Fq 'Exec=zipwiz-desktop --compress -- %F' /usr/share/kio/servicemenus/zipwiz-compress.desktop
grep -Fq 'Exec=zipwiz-desktop --extract -- %F' /usr/share/kservices5/ServiceMenus/zipwiz-extract.desktop
python3 -c 'import ast; ast.parse(open("/usr/share/nautilus-python/extensions/zipwiz.py").read())'

env -u WAYLAND_DISPLAY HOME="$stage/home" XDG_RUNTIME_DIR="$stage/runtime" \
    LIBGL_ALWAYS_SOFTWARE=1 xvfb-run -a bash -se <<'LAUNCH'
/usr/bin/zipwiz-desktop &
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true' EXIT
for ((attempt=0; attempt<100; attempt++)); do
    kill -0 "$app"
    if xdotool search --onlyvisible --pid "$app" --name 'ZipWiz' >/dev/null 2>&1; then
        exit 0
    fi
    sleep 0.25
done
echo 'The installed ZipWiz did not display a window.' >&2
exit 1
LAUNCH

sudo apt-get remove -y zipwiz
[[ ! -e /usr/bin/zipwiz && ! -e /usr/bin/zipwiz-desktop ]]
[[ ! -e /usr/share/applications/com.batchrouter.ZipWiz.desktop ]]
[[ ! -e /usr/share/nautilus-python/extensions/zipwiz.py ]]
[[ ! -e /usr/share/kio/servicemenus/zipwiz-compress.desktop ]]
[[ ! -e /usr/share/kservices5/ServiceMenus/zipwiz-extract.desktop ]]
