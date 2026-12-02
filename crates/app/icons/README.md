# App icon

The SVGs are the masters; the PNG and ICO files are made from them. `app-icon.svg` is the full drawing, used
from 48px up. `app-icon-small.svg` is a plainer drawing that stays readable at small sizes: the `.ico` uses it
from 40px down, and X11 gets it at 128px because the window manager scales that one picture down to taskbar
size. `app-icon-macos.svg` places the full drawing on Apple's icon grid, an 824px plate on a 1024 canvas with a
soft shadow, so it sits at the same size as other Dock icons. `app-icon.rc` is the resource script `build.rs`
compiles to put the `.ico` into the Windows exe.

`spud.icon` is the icon macOS 26 and later show, an Icon Composer document: the full drawing's tiles as flat
layers, to which the system adds the glass, highlights and shadows of each icon style. Edit it in Icon
Composer (a free download from Apple). `packaging/macos/package.sh` compiles it into the app's `Assets.car`
with Xcode's `actool`, which also puts flat pictures of it there for macOS 11 to 15. To see a style without
packaging,
render it with Icon Composer's `ictool`, `T` being any temporary folder:

```sh
"/Applications/Icon Composer.app/Contents/Executables/ictool" spud.icon --export-image \
  --output-file "$T/spud.png" --platform macOS --rendition Default --width 512 --height 512 --scale 1
```

`--rendition` takes `Default`, `Dark`, `TintedLight`, `TintedDark`, `ClearLight` or `ClearDark`.

| File | Made from | Used for |
| --- | --- | --- |
| `app-icon.ico` | small drawing at 16, 20, 24, 32 and 40px; full drawing at 48, 64, 96 and 256px | the Windows exe, embedded by `build.rs` |
| `app-icon-macos.png` | `app-icon-macos.svg` at 512px | the macOS Dock when spud runs outside an app bundle, as from `cargo run` |
| `app-icon-x11.png` | small drawing at 128px | the window icon on X11 |
| `app-icon.icns` | `app-icon-macos.svg` at 16 to 1024px | the Mac app bundle, for whatever reads only its `CFBundleIconFile` |
| `hicolor/*/apps/io.github.andriykohut.spud.png` | small drawing at 16, 24 and 32px; full drawing at 48, 64, 128 and 256px | the Linux icon theme, which the packages install; its scalable icon is `app-icon.svg` itself |

To remake them, run from this folder, with `T` set to any temporary folder. This needs librsvg's
`rsvg-convert`, ImageMagick 7, and macOS for `iconutil`.

```sh
rsvg-convert -w 128 app-icon-small.svg -o app-icon-x11.png
rsvg-convert -w 512 app-icon-macos.svg -o app-icon-macos.png
for s in 16 20 24 32 40; do rsvg-convert -w $s app-icon-small.svg -o "$T/s$s.png"; done
for s in 48 64 96 256; do rsvg-convert -w $s app-icon.svg -o "$T/f$s.png"; done
magick "$T"/s{16,20,24,32,40}.png "$T"/f{48,64,96,256}.png app-icon.ico
mkdir "$T/spud.iconset"
for s in 16 32 128 256 512; do
  rsvg-convert -w $s app-icon-macos.svg -o "$T/spud.iconset/icon_${s}x$s.png"
  rsvg-convert -w $((s * 2)) app-icon-macos.svg -o "$T/spud.iconset/icon_${s}x$s@2x.png"
done
iconutil -c icns "$T/spud.iconset" -o app-icon.icns
for s in 16 24 32; do rsvg-convert -w $s app-icon-small.svg -o hicolor/${s}x$s/apps/io.github.andriykohut.spud.png; done
for s in 48 64 128 256; do rsvg-convert -w $s app-icon.svg -o hicolor/${s}x$s/apps/io.github.andriykohut.spud.png; done
```

# Kind icons

`kinds/` holds the icons the file list draws before names: Lucide's, unchanged, under the licence beside them.
