#!/usr/bin/env bash
# Test and build ZipWiz for one system, then make its packages and check them. BuildWiz runs this.
#   bash packaging/build.sh <system> <processor> <Rust target> <version>
set -euo pipefail
system=$1 arch=$2 target=$3 version=$4
cd "$(dirname "$0")/.."

if [[ "$system" == macos-* ]]; then
    export MACOSX_DEPLOYMENT_TARGET=12.0
    # The tests need a folder without a link in its path.
    TMPDIR=$(cd -- "${RUNNER_TEMP:-${TMPDIR:-/tmp}}" && pwd -P)
    export TMPDIR
fi
if [[ "$system" == linux-x64 ]]; then
    rustup component add rustfmt clippy
    cargo fmt --all -- --check
    cargo clippy --locked --workspace --all-targets --target "$target" -- -D warnings
fi
cargo test --locked --release --workspace --all-targets --target "$target"
cargo build --locked --release --target "$target" -p zipwiz-cli -p zipwiz-desktop
programs=target/$target/release
python3 scripts/check-reader.py --cli "$programs/zwz"
python3 scripts/check-workflows.py --cli "$programs/zwz"

notices=target/release-notices backend=target/backend
mkdir -p "$notices"
python3 scripts/third-party.py --out "$notices/THIRD-PARTY-NOTICES.txt"
cp "$(rustc --print sysroot)/share/doc/rust/COPYRIGHT-library.html" "$notices/"
python3 scripts/stage-7zip.py --platform "$system" --out "$backend"

if [[ "$system" == macos-* ]]; then
    bash packaging/macos/package.sh "$version" "$arch" "$programs" "$notices" dist "$backend"
    bash packaging/macos/test.sh "$version" "$arch" dist
else
    bash packaging/linux/package.sh "$version" "$programs" "$notices" dist "$backend" "$arch"
    bash packaging/linux/rpm.sh "$version" dist "$arch"
    bash packaging/linux/appimage.sh "$version" dist "$arch"
    bash packaging/linux/test.sh "$version" dist "$arch"
fi
