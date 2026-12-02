# App icon

The SVGs are the masters; the PNG and ICO files are made from them. `app-icon.svg` is the full drawing, used
from 48px up. `app-icon-small.svg` is a plainer drawing that stays readable at small sizes: the `.ico` uses it
from 40px down, and X11 gets it at 128px because the window manager scales that one picture down to taskbar
size. `app-icon-macos.svg` places the full drawing on Apple's icon grid, an 824px plate on a 1024 canvas with a
soft shadow, so it sits at the same size as other Dock icons. `app-icon.rc` is the resource script `build.rs`
compiles to put the `.ico` into the Windows exe.

| File | Made from | Used for |
| --- | --- | --- |
| `app-icon.ico` | small drawing at 16, 20, 24, 32 and 40px; full drawing at 48, 64, 96 and 256px | the Windows exe, embedded by `build.rs` |
| `app-icon-macos.png` | `app-icon-macos.svg` at 512px | the macOS Dock |
| `app-icon-x11.png` | small drawing at 128px | the window icon on X11 |
| `app-icon.icns` | `app-icon-macos.svg` at 16 to 1024px | the Mac app bundle |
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
