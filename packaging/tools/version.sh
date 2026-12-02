#!/usr/bin/env bash
# Prints the version of a packaging tool pinned in packaging/tools/<tool>/Cargo.toml:
# `version.sh cargo-deb` prints 3.8.0.
#
# Each tool has a manifest of its own, which Dependabot watches, because cargo-deb and
# cargo-generate-rpm link different versions of liblzma-sys and one manifest can't resolve both.
set -euo pipefail

tool=$1
version=$(sed -n "s/^$tool = \"=\(.*\)\"$/\1/p" "$(dirname "$0")/$tool/Cargo.toml")
if [ -z "$version" ]; then
  echo "no pinned version of $tool in packaging/tools/$tool/Cargo.toml" >&2
  exit 1
fi
echo "$version"
