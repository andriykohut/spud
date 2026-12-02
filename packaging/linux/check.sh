#!/usr/bin/env bash
# Checks a spud .deb or .rpm inside a clean container, as root: the package installs with what it
# depends on and recommends, every library spud links is found, its desktop entry is valid, and spud
# starts and keeps running under Xvfb, given a folder whose name holds a space.
#
#   packaging/linux/check.sh <package-file>
set -euo pipefail

package=$(realpath "$1")
# Besides the package, only what every desktop has and spud doesn't depend on: an X server, here
# Xvfb, and a font. A library spud needs must come from the package's own dependencies.
case "$package" in
  *.deb)
    export DEBIAN_FRONTEND=noninteractive
    apt-get update -qq
    apt-get install -y -qq --install-recommends "$package"
    ;;
  *.rpm)
    dnf install -y -q --setopt=install_weak_deps=True "$package"
    ;;
  *)
    echo "not a .deb or .rpm: $package" >&2
    exit 1
    ;;
esac

# Before anything else is installed, which could bring a library the package forgot.
missing=$(ldd /usr/bin/spud | grep "not found" || true)
if [ -n "$missing" ]; then
  echo "$missing" >&2
  exit 1
fi

case "$package" in
  *.deb) apt-get install -y -qq xvfb xauth fonts-dejavu-core desktop-file-utils ;;
  *.rpm) dnf install -y -q xorg-x11-server-Xvfb xorg-x11-xauth dejavu-sans-fonts desktop-file-utils ;;
esac
desktop-file-validate /usr/share/applications/io.github.andriykohut.spud.desktop

mkdir -p "/tmp/a b"
status=0
timeout 10 xvfb-run -a spud "/tmp/a b" || status=$?
# 124 is timeout's own status: spud was still running when it was stopped.
if [ "$status" -ne 124 ]; then
  echo "spud exited with status $status within 10 seconds" >&2
  exit 1
fi
echo "ok: $(basename "$package")"
