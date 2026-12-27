#!/bin/sh
set -eu

# The shell reads all of this before it runs a line, so half a download does nothing.
main() {
    fail() { printf 'ZipWiz install: %s\n' "$*" >&2; exit 1; }
    version=
    mode=full
    uninstall=no
    default_app=no
    while [ "$#" -gt 0 ]; do
        case "$1" in
            --cli) mode=cli; shift ;;
            --default-app) default_app=yes; shift ;;
            --uninstall) uninstall=yes; shift ;;
            --version) [ "$#" -ge 2 ] || fail 'Missing release tag.'; version=$2; shift 2 ;;
            *) fail 'Usage: sh install.sh [--cli] [--default-app] [--version v0.3.3] [--uninstall]' ;;
        esac
    done
    if [ -n "$version" ]; then
        printf '%s\n' "$version" | grep -Eq '^v[0-9]+\.[0-9]+\.[0-9]+$' || fail 'Use a release tag such as v0.3.3.'
    fi

    case "$(uname -s):$(uname -m)" in
        Linux:x86_64) system=linux; arch=x64 ;;
        Linux:aarch64|Linux:arm64) system=linux; arch=arm64 ;;
        Darwin:arm64) system=macos; arch=apple-silicon ;;
        Darwin:x86_64)
            system=macos
            arch=intel
            if [ "$(sysctl -in sysctl.proc_translated 2>/dev/null || true)" = 1 ]; then arch=apple-silicon; fi
            ;;
        *) fail 'Supported platforms are Linux x64 and ARM64, and macOS Intel and Apple Silicon.' ;;
    esac
    case "$HOME" in /*) ;; *) fail 'HOME must be an absolute path.' ;; esac
    [ "$HOME" != / ] || fail 'A user home directory is required.'
    data=${XDG_DATA_HOME:-"$HOME/.local/share"}
    case "$data" in /*) ;; *) data="$HOME/.local/share" ;; esac
    root="$data/com.batchrouter.ZipWiz"
    bin="$HOME/.local/bin"
    app="$HOME/Applications/ZipWiz.app"
    actions="$HOME/Library/Services"
    owner='BatchRouter ZipWiz installer'
    base=https://github.com/BatchRouter/ZipWiz/releases

    matches() { [ -L "$1" ] && [ "$(readlink "$1")" = "$2" ]; }
    absent() { [ ! -e "$1" ] && [ ! -L "$1" ]; }
    managed_app() {
        [ ! -L "$app" ] && [ -f "$root/macos-app" ] &&
            [ "$(/usr/libexec/PlistBuddy -c 'Print CFBundleIdentifier' "$app/Contents/Info.plist" 2>/dev/null || true)" = com.batchrouter.ZipWiz ]
    }
    linux_hooks() {
        for name in applications/com.batchrouter.ZipWiz.desktop \
            mime/packages/com.batchrouter.ZipWiz.xml \
            icons/hicolor/256x256/apps/com.batchrouter.ZipWiz.png \
            kio/servicemenus/zipwiz-compress.desktop kio/servicemenus/zipwiz-extract.desktop \
            kservices5/ServiceMenus/zipwiz-compress.desktop kservices5/ServiceMenus/zipwiz-extract.desktop \
            nautilus-python/extensions/zipwiz.py; do
            "$1" "$data/$name" "$root/full/share/$name"
        done
    }
    mac_hooks() {
        for name in 'Compress with ZipWiz.workflow' 'Extract with ZipWiz.workflow'; do
            "$1" "$actions/$name" "$app/Contents/Resources/Finder Quick Actions/$name"
        done
    }
    check_link() { absent "$1" || matches "$1" "$2" || fail "An unmanaged item exists at $1."; }
    remove_link() { if matches "$1" "$2"; then rm -- "$1"; fi; }
    add_link() {
        check_link "$1" "$2"
        mkdir -p "$(dirname -- "$1")"
        if absent "$1"; then ln -s "$2" "$1"; fi
    }
    mime_update() {
        if [ "$system" = linux ] && command -v update-mime-database >/dev/null 2>&1 && [ -d "$data/mime" ]; then
            update-mime-database "$data/mime" || true
        fi
    }
    owned_root() { [ ! -L "$root" ] && [ -f "$root/owner" ] && [ "$(cat "$root/owner")" = "$owner" ]; }

    if [ "$uninstall" = yes ]; then
        owned_root || fail 'No shell-managed ZipWiz installation was found.'
        mkdir "$root/.lock" || fail 'A ZipWiz installation is in progress.'
        trap 'rmdir "$root/.lock" 2>/dev/null || true' EXIT
        if [ "$system" = linux ]; then
            linux_hooks remove_link
            remove_link "$bin/zipwiz-desktop" "$root/full/zipwiz-desktop"
        else
            mac_hooks remove_link
            if managed_app; then rm -rf -- "$app"; fi
            remove_link "$bin/zwz" "$app/Contents/MacOS/zwz"
        fi
        remove_link "$bin/zwz" "$root/full/zwz"
        remove_link "$bin/zwz" "$root/cli/zwz"
        rm -rf -- "$root/full" "$root/cli"
        rm -f -- "$root/macos-app" "$root/owner"
        rmdir "$root/.lock"
        rmdir "$root" 2>/dev/null || true
        mime_update
        printf '%s\n' 'Removed shell-managed ZipWiz files.'
        exit 0
    fi

    if [ "$mode" = cli ]; then asset="zipwiz-$system-$arch-cli.tar.gz"
    elif [ "$system" = linux ]; then asset="zipwiz-linux-$arch.tar.gz"
    else asset="zipwiz-macos-$arch.dmg"; fi
    if [ -n "$version" ]; then source="$base/download/$version"; else source="$base/latest/download"; fi
    scratch=$(mktemp -d)
    mounted=
    stage=
    target=
    previous=
    locked=no
    cleanup() {
        if [ -n "$mounted" ]; then hdiutil detach "$mounted" -quiet || hdiutil detach -force "$mounted" -quiet || return; fi
        if [ -n "$previous" ] && [ -e "$previous" ] && absent "$target"; then
            mv -- "$previous" "$target" || { printf 'Previous installation remains at %s\n' "$previous" >&2; previous=; }
        fi
        if [ -n "$previous" ] && [ -e "$target" ]; then rm -rf -- "$previous"; fi
        if [ -n "$stage" ]; then rm -rf -- "$stage"; fi
        rm -rf -- "$scratch"
        if [ "$locked" = yes ]; then rmdir "$root/.lock" 2>/dev/null || true; fi
    }
    trap cleanup EXIT
    trap 'exit 1' HUP INT TERM
    for file in SHA256SUMS "$asset"; do
        curl --proto '=https' --proto-redir '=https' --retry 3 -fLsS "$source/$file" -o "$scratch/$file"
    done
    expected=$(awk -v asset="$asset" '$2 == asset || $2 == "*" asset { print tolower($1) }' "$scratch/SHA256SUMS")
    if command -v sha256sum >/dev/null 2>&1; then actual=$(sha256sum "$scratch/$asset")
    else actual=$(shasum -a 256 "$scratch/$asset"); fi
    [ -n "$expected" ] && [ "$expected" = "${actual%% *}" ] || fail 'The package failed SHA-256 verification.'

    if absent "$root"; then mkdir -p "$data"; mkdir "$root"; printf '%s\n' "$owner" > "$root/owner"; fi
    owned_root || fail "An unmanaged item exists at $root."
    mkdir "$root/.lock" || fail 'A ZipWiz installation is in progress.'
    locked=yes

    if ! absent "$bin/zwz"; then
        matches "$bin/zwz" "$root/full/zwz" || matches "$bin/zwz" "$root/cli/zwz" ||
            matches "$bin/zwz" "$app/Contents/MacOS/zwz" || fail "An unmanaged item exists at $bin/zwz."
    fi

    if [ "$system" = macos ] && [ "$mode" = full ]; then
        mkdir -p "$HOME/Applications"
        absent "$app" || managed_app || fail "An unmanaged app already exists at $app."
        mac_hooks check_link
        mkdir "$scratch/mount"
        hdiutil attach -nobrowse -readonly -mountpoint "$scratch/mount" "$scratch/$asset" >/dev/null
        mounted="$scratch/mount"
        stage=$(mktemp -d "$HOME/Applications/.zipwiz.XXXXXXXX")
        ditto "$mounted/ZipWiz.app" "$stage/new"
        codesign --verify --deep --strict "$stage/new"
        target=$app
        [ -x "$stage/new/Contents/MacOS/zwz" ] || fail 'The verified package is missing the ZipWiz CLI.'
        command_target="$app/Contents/MacOS/zwz"
    else
        stage=$(mktemp -d "$root/.payload.XXXXXXXX")
        mkdir "$stage/new"
        tar -xzf "$scratch/$asset" -C "$stage/new"
        [ -x "$stage/new/zwz" ] || fail 'The verified package is missing the ZipWiz CLI.'
        target="$root/$mode"
        command_target="$target/zwz"
        if [ "$mode" = full ]; then
            [ -x "$stage/new/zipwiz-desktop" ] || fail 'The verified package is missing the ZipWiz desktop app.'
            check_link "$bin/zipwiz-desktop" "$target/zipwiz-desktop"
            linux_hooks check_link
            executable=$(printf '%s\n' "$target/zipwiz-desktop" | sed 's/\\/\\\\/g; s/["$`]/\\&/g; s/\\/\\\\/g; s/%/%%/g')
            for desktop in "$stage/new/share/applications/"*.desktop "$stage/new/share/kio/servicemenus/"*.desktop \
                "$stage/new/share/kservices5/ServiceMenus/"*.desktop; do
                while IFS= read -r line; do
                    case "$line" in
                        Exec=zipwiz-desktop*) printf 'Exec="%s"%s\n' "$executable" "${line#Exec=zipwiz-desktop}" ;;
                        *) printf '%s\n' "$line" ;;
                    esac
                done < "$desktop" > "$stage/desktop"
                cat "$stage/desktop" > "$desktop"
            done
        fi
    fi
    [ ! -L "$target" ] || fail "An unmanaged link exists at $target."
    if [ -e "$target" ]; then
        previous="$stage/previous"
        mv -- "$target" "$previous"
    fi
    mv -- "$stage/new" "$target"

    remove_link "$bin/zwz" "$root/full/zwz"
    remove_link "$bin/zwz" "$root/cli/zwz"
    remove_link "$bin/zwz" "$app/Contents/MacOS/zwz"
    add_link "$bin/zwz" "$command_target"
    if [ "$mode" = full ]; then
        if [ "$system" = linux ]; then
            add_link "$bin/zipwiz-desktop" "$target/zipwiz-desktop"
            linux_hooks add_link
        else
            printf '%s\n' "$owner" > "$root/macos-app"
            mac_hooks add_link
        fi
    fi
    mime_update
    if [ "$default_app" = yes ] && [ "$mode" = full ]; then
        # Keep in step with the MimeType line of com.batchrouter.ZipWiz.desktop.
        if [ "$system" = linux ] && command -v xdg-mime >/dev/null 2>&1; then
            xdg-mime default com.batchrouter.ZipWiz.desktop application/x-zipwiz application/zip \
                application/x-7z-compressed application/vnd.rar application/x-rar application/x-rar-compressed \
                application/x-tar application/x-compressed-tar application/gzip application/x-gzip \
                application/x-bzip2 application/x-bzip-compressed-tar application/x-xz \
                application/x-xz-compressed-tar application/zstd application/x-zstd-compressed-tar \
                && printf 'ZipWiz now opens archives by default.\n'
        else
            printf 'Open ZipWiz and choose View, then Make ZipWiz the default for archives.\n'
        fi
    fi
    printf 'ZipWiz is installed. Run "%s/zwz" --help or add "%s" to PATH.\n' "$bin" "$bin"
}

# In braces, so that a cut in this line runs nothing either.
{ main "$@"; }
