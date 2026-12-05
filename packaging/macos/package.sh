#!/usr/bin/env bash
# Builds spud for Apple Silicon and Intel Macs and packs both into one spud.app in a disk image:
#
#   packaging/macos/package.sh <version> <notices-file> <out-dir>
#
# writes <out-dir>/spud-<version>-macos-universal.dmg. Needs Xcode 26 or later, whose actool compiles
# the Icon Composer icon, and the Rust targets aarch64-apple-darwin and x86_64-apple-darwin.
set -euo pipefail

version=$1
notices=$(cd "$(dirname "$2")" && pwd)/$(basename "$2")
mkdir -p "$3"
out=$(cd "$3" && pwd)
cd "$(dirname "$0")/../.."

actool_major=$(xcrun actool --version --output-format human-readable-text 2>/dev/null |
  sed -n 's/^short-bundle-version: *\([0-9]*\).*/\1/p' || true)
if [ "${actool_major:-0}" -lt 26 ]; then
  echo "packaging needs Xcode 26 or later for actool" >&2
  exit 1
fi

export MACOSX_DEPLOYMENT_TARGET=11.0
for target in aarch64-apple-darwin x86_64-apple-darwin; do
  cargo build --release --locked -p spud-fm --target "$target"
done

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
app="$work/stage/spud.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
lipo -create -output "$app/Contents/MacOS/spud" \
  target/aarch64-apple-darwin/release/spud target/x86_64-apple-darwin/release/spud
sed "s/@VERSION@/$version/g" packaging/macos/Info.plist > "$app/Contents/Info.plist"
cp crates/app/icons/app-icon.icns "$app/Contents/Resources/spud.icns"
cp -R packaging/macos/uk.lproj "$app/Contents/Resources/"
# macOS shows the icon in Assets.car named by CFBundleIconName: from 26 on the Icon Composer icon,
# where an app with only an .icns gets a grey plate; before 26 the flat pictures actool adds of it.
mkdir "$work/car"
xcrun actool crates/app/icons/spud.icon --compile "$work/car" \
  --output-format human-readable-text --notices --warnings \
  --output-partial-info-plist "$work/car/partial.plist" \
  --app-icon spud --enable-on-demand-resources NO --development-region en \
  --target-device mac --minimum-deployment-target "$MACOSX_DEPLOYMENT_TARGET" --platform macosx
cp "$work/car/Assets.car" "$app/Contents/Resources/Assets.car"
cp LICENSE "$app/Contents/Resources/LICENSE"
cp "$notices" "$app/Contents/Resources/THIRD-PARTY-LICENSES.txt"
cp crates/app/fonts/OFL.txt "$app/Contents/Resources/LICENSE-JetBrains-Mono.txt"
cp crates/app/icons/kinds/LICENSE "$app/Contents/Resources/LICENSE-Lucide.txt"
# An ad-hoc signature, which costs nothing: macOS calls a downloaded app with no signature at all
# damaged and offers only to move it to the Bin, where a signed one gets the Open Anyway route.
codesign --force --sign - "$app"
ln -s /Applications "$work/stage/Applications"

dmg="$out/spud-$version-macos-universal.dmg"
# hdiutil on CI runners fails now and then with "Resource busy".
for _ in 1 2 3; do
  if hdiutil create -volname spud -srcfolder "$work/stage" -format UDZO -ov "$dmg"; then
    exit 0
  fi
  sleep 5
done
exit 1
