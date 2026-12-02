#!/usr/bin/env bash
# Builds spud for x86_64 Linux and packs it as a .deb, an .rpm and a .tar.gz:
#
#   packaging/linux/package.sh <version> <notices-file> <out-dir>
#
# writes spud_<version>-1_amd64.deb, spud-<version>-1.x86_64.rpm and spud-<version>-linux-x86_64.tar.gz
# into <out-dir>. Needs GPUI's build libraries, cargo-deb and cargo-generate-rpm.
set -euo pipefail

version=$1
notices=$(cd "$(dirname "$2")" && pwd)/$(basename "$2")
mkdir -p "$3"
out=$(cd "$3" && pwd)
cd "$(dirname "$0")/../.."

cargo build --release --locked -p spud-fm
# Where the packages' metadata in crates/app/Cargo.toml looks for the notices.
cp "$notices" target/THIRD-PARTY-LICENSES.txt
cargo deb -p spud-fm --no-build --output "$out/"
cargo generate-rpm -p crates/app -o "$out/"

name="spud-$version-linux-x86_64"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
dir="$work/$name"
mkdir -p "$dir/share/applications" "$dir/share/icons/hicolor/scalable/apps"
cp target/release/spud README.md LICENSE "$dir/"
cp "$notices" "$dir/THIRD-PARTY-LICENSES.txt"
cp crates/app/fonts/OFL.txt "$dir/LICENSE-JetBrains-Mono.txt"
cp crates/app/icons/kinds/LICENSE "$dir/LICENSE-Lucide.txt"
cp packaging/linux/io.github.andriykohut.spud.desktop "$dir/share/applications/"
cp crates/app/icons/app-icon.svg "$dir/share/icons/hicolor/scalable/apps/io.github.andriykohut.spud.svg"
cp -R crates/app/icons/hicolor/. "$dir/share/icons/hicolor/"
tar -C "$work" -czf "$out/$name.tar.gz" "$name"
