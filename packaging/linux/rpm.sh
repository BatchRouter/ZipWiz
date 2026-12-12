#!/usr/bin/env bash
set -euo pipefail

version=$1
output=$(realpath "$2")
arch=$3
case "$arch" in x64) deb_arch=amd64; rpm_arch=x86_64 ;; arm64) deb_arch=arm64; rpm_arch=aarch64 ;; *) exit 2 ;; esac
deb="$output/zipwiz-linux-$arch.deb"
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
[[ "$(dpkg-deb -f "$deb" Package)" == zipwiz ]]
[[ "$(dpkg-deb -f "$deb" Version)" == "$version" ]]
[[ "$(dpkg-deb -f "$deb" Architecture)" == "$deb_arch" ]]
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT

dpkg-deb --extract "$deb" "$stage/payload"
cat > "$stage/zipwiz.spec" <<SPEC
%global debug_package %{nil}
%global _build_id_links none
%global __os_install_post %{nil}
Name: zipwiz
Version: $version
Release: 1
Summary: Create and extract archives
License: Apache-2.0 AND LGPL-2.1-or-later AND BSD-3-Clause AND LicenseRef-UnRAR
URL: https://batchrouter.github.io/ZipWiz/
BuildArch: $rpm_arch
Requires: libEGL.so.1()(64bit), libGL.so.1()(64bit)
Requires: libwayland-client.so.0()(64bit), libwayland-cursor.so.0()(64bit)
Requires: libX11.so.6()(64bit), libX11-xcb.so.1()(64bit), libxcb.so.1()(64bit)
Requires: libXcursor.so.1()(64bit), libXi.so.6()(64bit), libXrandr.so.2()(64bit)
Requires: libxkbcommon.so.0()(64bit), libxkbcommon-x11.so.0()(64bit), xdg-utils
Recommends: mesa-dri-drivers, nautilus-python

%description
Archive manager and command-line utility with Nautilus and Dolphin integration.

%install
mkdir -p "%{buildroot}"
cp -a "\$RPM_PAYLOAD/usr" "%{buildroot}/"

%files
%{_bindir}/zipwiz
%{_bindir}/zipwiz-desktop
/usr/lib/zipwiz/
%{_datadir}/applications/com.batchrouter.ZipWiz.desktop
%{_datadir}/icons/hicolor/256x256/apps/com.batchrouter.ZipWiz.png
%{_datadir}/mime/packages/com.batchrouter.ZipWiz.xml
%{_datadir}/kio/servicemenus/zipwiz-*.desktop
%{_datadir}/kservices5/ServiceMenus/zipwiz-*.desktop
%{_datadir}/nautilus-python/extensions/zipwiz.py
%{_datadir}/doc/zipwiz/
SPEC

RPM_PAYLOAD="$stage/payload" rpmbuild -bb --define "_topdir $stage" "$stage/zipwiz.spec"
package="$stage/RPMS/$rpm_arch/zipwiz-$version-1.$rpm_arch.rpm"
[[ "$(rpm -qp --qf '%{NAME} %{VERSION} %{RELEASE} %{ARCH}' "$package")" == "zipwiz $version 1 $rpm_arch" ]]
rpmkeys --checksig --nosignature "$package"
mkdir "$stage/check"
rpm2cpio "$package" | (cd -- "$stage/check" && cpio -id --quiet)
diff -qr "$stage/payload/usr" "$stage/check/usr"
install -m 644 "$package" "$output/zipwiz-linux-$arch.rpm"
