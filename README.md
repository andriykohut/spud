<p align="center">
  <img src="crates/app/icons/app-icon-macos.png" width="112" alt="spud's icon">
</p>

<h1 align="center">spud</h1>

<p align="center">
  A dual-pane file manager for people who live on the keyboard.<br>
  Windows, macOS and Linux.
</p>

![spud's two panes: a home folder on the left with four files marked, a project folder on the right](docs/screenshot.png)

spud aims for a deep feature set in a dense, quiet look, with every command on a key
and every command one search away. If your fingers think in vim, switch on the [vim mode](#vim-keys): it
works like LazyVim, all the way through.

It is early. [Download it](#download) for your system, or [build it from source](#build).

## What it does

- **Two panes, with tabs.** Each tab keeps its own back and forward history, and spud reopens with the
  window, tabs and folders as you left them.
- **A full vim mode,** modelled on LazyVim: motions and counts, visual ranges, <kbd>/</kbd> to find, Space
  menus with a key popup, and the explorer's file letters, in the panes and in the preview, pickers, jobs
  drawer and settings too. See [Vim keys](#vim-keys).
- **Copy and move in the background.** <kbd>Alt+C</kbd> and <kbd>Alt+M</kbd> copy or move the marked items to
  the other pane as jobs you can pause, cancel and follow in the jobs drawer (<kbd>Ctrl+J</kbd>). When names
  clash, a list lets you overwrite, overwrite if newer, keep both or skip, one by one or all at once.
- **Archives as folders.** <kbd>Enter</kbd> opens a zip, 7z or tar and lets you look around and preview files
  inside, asking for a password when it needs one. <kbd>Alt+X</kbd> extracts to the other pane, all of it or just
  what you marked inside, and <kbd>Alt+P</kbd> packs the marked items into a new zip, tar.gz, tar.zst or 7z there.
- **Delete to the Trash** (the Recycle Bin on Windows), or for good with <kbd>Shift+Del</kbd>. When a drive has
  no Trash, spud asks before deleting anything for good.
- **Undo** (<kbd>Ctrl+Z</kbd>) the last copy, move, extract, pack, rename, new folder or delete, including taking
  items back out of the Trash. Anything changed since is left alone.
- **Rename** in place with <kbd>F2</kbd>. With several items marked, <kbd>F2</kbd> opens their names as text,
  a line each, to rename them all in one go.
- **Quick preview** (<kbd>Space</kbd>): text and code with syntax colours, pictures, and Markdown rendered or as
  source. <kbd>←</kbd> and <kbd>→</kbd> step through the folder.
- **Find a file** (<kbd>Ctrl+P</kbd>): a fuzzy search, as in fzf, over everything under the current folder, with
  the best matches showing while it's still looking.
- **Search inside files** (<kbd>Ctrl+Shift+F</kbd>): every line with the text you type, in all files under the
  current folder, with the lines around it. A second field narrows it to some files, such as `*.log`, and
  <kbd>Ctrl+R</kbd> takes a regular expression.
- **Commands** (<kbd>Ctrl+Shift+P</kbd>): every command, searchable, with its keys.
- **Menu bar:** every command again, in File, Edit, View, Go, Jobs and Help menus: the system's menu bar on a Mac,
  the window's title bar on Windows and Linux, where Settings → General hides it.
- **Getting around:** type a path with completion (<kbd>Ctrl+L</kbd>), keep bookmarks (<kbd>Ctrl+D</kbd> to add,
  <kbd>Ctrl+B</kbd> to go), or pick a drive (<kbd>Ctrl+Shift+D</kbd>).
- **Other apps:** copy, cut and paste files to and from Explorer, Finder and Linux file managers, drag
  files out to other apps, and show an item in Finder or Explorer (<kbd>Alt+Shift+R</kbd>, <kbd>⌥⌘R</kbd> on a Mac).
- **Open with** another app: a list of the apps your system has for the marked items, the default first, or any
  other app.
- **Right-click** an item for a menu of what you can do with it, or the empty space below the items for the
  folder's.
- **Live folders:** a pane updates by itself when files change.
- **Update check:** the footer says when a newer spud is out, with a click to its release page.
- **Looks:** 11 colour schemes (Ink, Graphite, Jade, Tokyo Night, Catppuccin Mocha, Rosé Pine, Kanagawa,
  Gruvbox, Everforest, Nord, and Paper for a light one), any installed font, and your own text size.

## Keys

<kbd>F1</kbd> or <kbd>?</kbd> lists every key, and the command palette shows each command's keys beside it.
The main ones:

| | Windows, Linux | macOS |
| --- | --- | --- |
| Other pane | <kbd>Tab</kbd> | <kbd>Tab</kbd> |
| Open, parent folder | <kbd>Enter</kbd>, <kbd>Backspace</kbd> | <kbd>Enter</kbd> or <kbd>⌘↓</kbd>, <kbd>Backspace</kbd> or <kbd>⌘↑</kbd> |
| Mark | <kbd>Insert</kbd>, <kbd>Shift+↑</kbd> / <kbd>Shift+↓</kbd>, <kbd>Ctrl+A</kbd> | <kbd>⇧Space</kbd>, <kbd>⇧↑</kbd> / <kbd>⇧↓</kbd>, <kbd>⌘A</kbd> |
| Quick preview | <kbd>Space</kbd> | <kbd>Space</kbd> |
| Copy, move to the other pane | <kbd>Alt+C</kbd>, <kbd>Alt+M</kbd> | <kbd>⌥C</kbd>, <kbd>⌥M</kbd> |
| Extract, pack to the other pane | <kbd>Alt+X</kbd>, <kbd>Alt+P</kbd> | <kbd>⌥X</kbd>, <kbd>⌥P</kbd> |
| Rename | <kbd>F2</kbd> | <kbd>F2</kbd> |
| New folder | <kbd>Ctrl+Shift+N</kbd> | <kbd>⌘⇧N</kbd> |
| Delete to the Trash, for good | <kbd>Del</kbd>, <kbd>Shift+Del</kbd> | <kbd>⌘⌫</kbd>, <kbd>⌥⌘⌫</kbd> |
| Undo | <kbd>Ctrl+Z</kbd> | <kbd>⌘Z</kbd> |
| Copy, cut, paste files | <kbd>Ctrl+C</kbd>, <kbd>Ctrl+X</kbd>, <kbd>Ctrl+V</kbd> | <kbd>⌘C</kbd>, <kbd>⌘X</kbd>, <kbd>⌘V</kbd> |
| Commands | <kbd>Ctrl+Shift+P</kbd> | <kbd>⌘⇧P</kbd> |
| Find a file | <kbd>Ctrl+P</kbd> | <kbd>⌘P</kbd> |
| Search inside files | <kbd>Ctrl+Shift+F</kbd> | <kbd>⌘⇧F</kbd> |
| Go to a folder | <kbd>Ctrl+L</kbd> | <kbd>⌘L</kbd> or <kbd>⌘⇧G</kbd> |
| Bookmark this folder, go to a bookmark | <kbd>Ctrl+D</kbd>, <kbd>Ctrl+B</kbd> | <kbd>⌘D</kbd>, <kbd>⌘B</kbd> |
| Drives | <kbd>Ctrl+Shift+D</kbd> | <kbd>⌘⇧D</kbd> or <kbd>⌘⇧C</kbd> |
| Back, forward | <kbd>Alt+←</kbd>, <kbd>Alt+→</kbd> | <kbd>⌘[</kbd>, <kbd>⌘]</kbd> |
| New tab, close tab | <kbd>Ctrl+T</kbd>, <kbd>Ctrl+W</kbd> | <kbd>⌘T</kbd>, <kbd>⌘W</kbd> |
| Hidden files | <kbd>Ctrl+H</kbd> | <kbd>⌘⇧.</kbd> |
| Jobs | <kbd>Ctrl+J</kbd> | <kbd>⌘J</kbd> |
| Settings | <kbd>Ctrl+,</kbd> | <kbd>⌘,</kbd> |

### Vim keys

Choose Vim under Keys in the settings (`keys = "vim"` under `[general]`) for a set that works like LazyVim:

- <kbd>j</kbd> / <kbd>k</kbd>, <kbd>g</kbd><kbd>g</kbd> / <kbd>G</kbd>, <kbd>Ctrl+D</kbd> / <kbd>Ctrl+U</kbd> and counts
  such as <kbd>5</kbd><kbd>j</kbd> to move; <kbd>h</kbd> and <kbd>l</kbd> to go up and in; <kbd>v</kbd> to mark a
  range; <kbd>/</kbd> to find a name, then <kbd>n</kbd> / <kbd>N</kbd>.
- The explorer's letters for files: <kbd>a</kbd> new folder, <kbd>r</kbd> rename, <kbd>d</kbd> delete,
  <kbd>c</kbd> / <kbd>m</kbd> copy or move to the other pane, <kbd>y</kbd>, <kbd>x</kbd>, <kbd>p</kbd> copy, cut
  and paste, <kbd>u</kbd> undo, <kbd>P</kbd> quick preview.
- <kbd>Space</kbd> is the leader: a popup in the corner lists the keys that can follow it.
- <kbd>Ctrl+W</kbd> keys, or <kbd>Ctrl+H</kbd> and <kbd>Ctrl+L</kbd>, pick a pane.

## Settings

<kbd>Ctrl+,</kbd> (<kbd>⌘,</kbd>) opens the settings screen. Behind it is a plain TOML file that holds only what
differs from the defaults, and spud picks up edits to it while running:

- Linux and macOS: `~/.config/spud/settings.toml` (under `$XDG_CONFIG_HOME` when it's set)
- Windows: `%APPDATA%\spud\settings.toml`

Every command's keys can be changed there (under `[vim_keys]` for the vim set), including sequences such as
`"g r"`. `Mod` is <kbd>Ctrl</kbd>, or <kbd>⌘</kbd> on a Mac:

```toml
[look]
scheme = "tokyo-night"
text_size = 14

[keys]
rename = ["F2", "Mod+R"]

[bookmarks]
home = "~"
```

## Update check

spud asks GitHub (`api.github.com`) for its latest release when it starts and once a day while it stays open. GitHub
sees your IP address and spud's version; nothing else is sent. When a newer version is out, the footer says so: click
it for the release page, or × to hide it until the next one. Turn the check off in Settings → General → Check for
updates, or with `check_updates = false` under `[general]`. Check for updates in the command palette asks at once.

## Download

Take the file for your system from the [latest release](https://github.com/andriykohut/spud/releases/latest):

- **macOS 11 or later:** `spud-<version>-macos-universal.dmg`, for Apple Silicon and Intel Macs. Open it and
  drag spud to Applications.
- **Windows 10 or later:** `spud-<version>-windows-x64-setup.exe` installs spud for you alone, without admin
  rights, and adds it to the Start menu. `spud-<version>-windows-x64.zip` holds `spud.exe` to run without
  installing.
- **Linux on x86_64** (Ubuntu 22.04, Debian 12, Fedora 36 or later): `sudo apt install ./spud_<version>-1_amd64.deb`
  or `sudo dnf install ./spud-<version>-1.x86_64.rpm`. On other distributions, unpack
  `spud-<version>-linux-x86_64.tar.gz`, copy `spud` to `~/.local/bin` and the contents of its `share` folder
  to `~/.local/share`.

`SHA256SUMS` lists each file's checksum.

spud isn't signed yet, so macOS and Windows warn before it first starts:

- **macOS** says it can't check spud for malicious software. Open spud once, then go to System Settings →
  Privacy & Security, click Open Anyway and confirm with your password. Or, in a terminal:
  `xattr -dr com.apple.quarantine /Applications/spud.app`. Each new version needs this again.
- **Windows** shows "Windows protected your PC". Click More info, then Run anyway.

## Build

spud is written in Rust on [GPUI](https://github.com/zed-industries/zed/tree/main/crates/gpui), the UI framework
behind Zed. You need a recent stable Rust and:

- **Windows:** the Visual Studio Build Tools with the C++ workload.
- **macOS:** the Xcode Command Line Tools.
- **Linux:** the libraries GPUI needs, the same as [Zed's](https://zed.dev/docs/development/linux).

```sh
git clone git@github.com:andriykohut/spud.git
cd spud
cargo run --release -p spud-fm
```

`cargo test` runs the tests. The app's tests drive the real UI, offscreen.

The code is in three crates:

- `crates/core`: file operations, search, settings and undo, with no UI.
- `crates/platform`: what the OS offers that the UI toolkit doesn't, such as the file clipboard and dragging
  files out on X11.
- `crates/app`: the app itself.

## Credits

- [GPUI](https://github.com/zed-industries/zed/tree/main/crates/gpui) and
  [GPUI Kit](https://github.com/longbridge/gpui-kit) for the UI.
- [JetBrains Mono](https://www.jetbrains.com/lp/mono/), under the SIL Open Font License
  ([`crates/app/fonts/OFL.txt`](crates/app/fonts/OFL.txt)).
- [Lucide](https://lucide.dev) for the file icons, under the ISC License
  ([`crates/app/icons/kinds/LICENSE`](crates/app/icons/kinds/LICENSE)).

## Licence

spud is free software: you can share and change it under the terms of the GNU General Public License,
version 3 or (at your option) any later version. See [`LICENSE`](LICENSE). The font and icons above keep their
own licences.
