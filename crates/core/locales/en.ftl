# spud's words in English. Each message's id names what it is; uk.ftl and every other
# language file have the same ids. Plural forms: [one] and *[other].
# Every message can select on $os, the OS spud runs on: windows, macos or linux.

## Sizes

# A size under 1k.
size-bytes = { $bytes } B
# Between the whole and the fraction in 1.5k.
decimal-separator = .

## Language names, each in its own language.

language-en = English
language-uk = Українська

## Settings pages

page-general = General
page-files = Files
page-look = Look
page-find = Find
page-keys = Keys

## Settings. Each one's `words` are more words the settings search finds it by.

setting-on = on
setting-off = off
setting-reopen = Reopen where I left off
    .words = restore session last folders window startup launch
setting-keys = Keys
    .words = vim lazyvim hjkl keymap bindings preset
setting-keys-default = Default
setting-keys-vim = Vim
setting-check-updates = Check for updates
    .words = update version release new upgrade github
setting-menu-bar = Show the menu bar
    .words = menu bar menubar file edit view go
setting-language = Language
    .words = translation locale english ukrainian
setting-language-system = System
setting-show-hidden = Show hidden files
    .words = dotfiles dot hidden
setting-folders-on-top = Folders on top
    .words = directories first sort order
setting-default-sort = Default sort
    .words = order column
setting-default-sort-name = Name A→Z
setting-default-sort-name-reversed = Name Z→A
setting-default-sort-size = Size largest first
setting-default-sort-size-reversed = Size smallest first
setting-default-sort-modified = Modified newest first
setting-default-sort-modified-reversed = Modified oldest first
setting-tabs = Tabs
    .words = tab tabs strip several folders
setting-font = Font
    .words = typeface family text names labels menus
setting-mono-font = Monospaced font
    .words = typeface family fixed width code figures sizes dates
setting-text-size = Text size
    .words = font zoom scale bigger smaller larger
setting-scheme = Colour scheme
    .words = color theme palette dark light mode
setting-icons = Icons
    .words = icon glyph kind type folder file
setting-colour-by-kind = Colour names by kind
    .words = color colours colors kind type extension ls
setting-line-numbers = Line numbers in previews
    .words = gutter lines numbers quick preview viewer code text
setting-use-gitignore = Skip what .gitignore skips
    .words = gitignore ignore exclude skip search find fuzzy

## Colour schemes. spud's own are named; the others keep their makers' names.

scheme-ink = Ink
scheme-graphite = Graphite
scheme-jade = Jade
scheme-tokyo-night = Tokyo Night
scheme-catppuccin-mocha = Catppuccin Mocha
scheme-rose-pine = Rosé Pine
scheme-kanagawa = Kanagawa
scheme-gruvbox = Gruvbox
scheme-everforest = Everforest
scheme-nord = Nord
scheme-paper = Paper (light)

## Problems with the settings file. $name is a setting's name in the file, such as files.tabs.

setting-problem-line = line { $line }: { $message }
setting-unknown = unknown setting `{ $name }`
setting-not-table = `{ $name }` isn't a table
setting-is-switch = `{ $name }` is true or false
# $values: the values it takes, such as "system, en, uk".
setting-is-choice = `{ $name }` is one of { $values }
setting-is-number = `{ $name }` is a whole number from { $min } to { $max }
setting-is-font = `{ $name }` is a font's name
setting-font-missing = `{ $name }`: "{ $font }" isn't installed
setting-skip-list = `{ $name }` is a list of patterns, such as ["node_modules", "*.log"]
setting-skip-pattern = `{ $name }`: "{ $pattern }" isn't a pattern
setting-is-keys = `{ $name }` is a key or a list of keys, such as "F2" or ["F2", "Ctrl+R"]
# $why: one of the setting-key- problems below.
setting-keys-wrong = `{ $name }`: { $why }
setting-key-none = no key given
# $written: the keys as the file writes them.
setting-key-not-modifier = "{ $written }": { $modifier } isn't a modifier
setting-key-nothing-after = "{ $written }" has no key after { $modifier }
setting-key-unknown = "{ $written }": { $key } isn't a key
setting-bookmark-folder = `{ $name }` is a folder, such as "~/Downloads"
setting-bookmark-not-full = `{ $name }` isn't a full path

## The settings screen

settings-title = Settings
# A key hint: the key, a space, then what it does.
settings-close-hint = Esc close
settings-search = Search settings
settings-none-match = No settings match
settings-no-file = no place for a settings file
settings-open-file = open in editor
# $why: what's wrong with the file.
settings-broken = { $why }. Changes made here aren't saved, and fixing the file replaces them
settings-skip-note = More to skip: skip under [find] in the settings file
# Beside the heading of keys that can't be changed.
settings-fixed = can't be changed
settings-no-key = no key
# $command: the command that has the key now.
settings-key-now = now { $command }'s
# Key hints, each the key, a space, then what it does.
settings-keys-hint = { $replace } replace · { $add } add · { $reset } default
settings-press-new-key = press the new key · Esc cancels
settings-press-key-to-add = press a key to add · Esc cancels
settings-key-fixed-here = { $key } can't be changed here · press another
# $command: a command that has $key; $more: how many others have it too.
settings-key-taken = { $more ->
    [0] { $key } is { $command }'s. Enter take it · Esc keep
   *[other] { $key } is { $command }'s (and { $more } more). Enter take it · Esc keep
}

## Commands, as the palette, the menus and the Keys page name them. Each id is cmd- and the
## command's name in the settings file.

cmd-open = Open
cmd-open-with = Open with…
cmd-quick-preview = Quick preview
cmd-compare-files = Compare files
cmd-go-to-the-parent-folder = Go to the parent folder
cmd-go-back = Go back
cmd-go-forward = Go forward
cmd-bookmark-this-folder = Bookmark this folder
cmd-go-to-a-bookmark = Go to a bookmark
cmd-go-to-a-drive = Go to a drive
cmd-find-a-file = Find a file
cmd-search-inside-files = Search inside files
cmd-refresh = Refresh
cmd-sort-by-name = Sort by name
cmd-sort-by-size = Sort by size
cmd-sort-by-modified = Sort by modified
cmd-reverse-sort = Reverse sort
cmd-show-or-hide-hidden-files = Show or hide hidden files
cmd-bigger-text = Bigger text
cmd-smaller-text = Smaller text
cmd-default-text-size = Default text size
cmd-go-to-a-folder = Go to a folder
cmd-copy-to-the-other-pane = Copy to the other pane
cmd-move-to-the-other-pane = Move to the other pane
cmd-extract = Extract to…
cmd-extract-here = Extract here
cmd-pack = Pack…
cmd-copy = Copy
cmd-cut = Cut
cmd-paste = Paste
cmd-move-copied-items-here = Move copied items here
cmd-copy-full-paths = Copy full paths
cmd-rename = Rename
cmd-new-folder = New folder
cmd-delete-permanently = Delete permanently
cmd-undo = Undo
cmd-mark-or-unmark = Mark or unmark
cmd-mark-all = Mark all
cmd-invert-marks = Invert marks
cmd-clear-marks = Clear marks
cmd-mark-and-move-up = Mark and move up
cmd-mark-and-move-down = Mark and move down
cmd-mark-to-the-top = Mark to the top
cmd-mark-to-the-bottom = Mark to the bottom
cmd-switch-to-the-other-pane = Switch to the other pane
cmd-show-jobs = Show jobs
cmd-settings = Settings
cmd-show-keys = Show keys
cmd-open-the-settings-file = Open the settings file
cmd-check-for-updates = Check for updates
cmd-quit = Quit
cmd-new-tab = New tab
cmd-open-in-a-new-tab = Open in a new tab
cmd-close-tab = Close tab
cmd-next-tab = Next tab
cmd-previous-tab = Previous tab
cmd-move-tab-left = Move tab left
cmd-move-tab-right = Move tab right
cmd-down = Down
cmd-up = Up
cmd-half-page-down = Half a page down
cmd-half-page-up = Half a page up
cmd-page-down = A page down
cmd-page-up = A page up
cmd-first-item = First item
cmd-last-item = Last item
cmd-visual-mode = Visual mode
cmd-mark-or-unmark-and-move-up = Mark or unmark, then move up
cmd-left-pane = Left pane
cmd-right-pane = Right pane
cmd-find-in-this-folder = Find in this folder
cmd-next-match = Next match
cmd-previous-match = Previous match
cmd-pause-or-resume-the-job = Pause or resume the job
cmd-cancel-or-dismiss-the-job = Cancel or dismiss the job
cmd-overwrite = Overwrite
cmd-overwrite-if-newer = Overwrite if newer
cmd-keep-both = Keep both
cmd-skip = Skip
cmd-overwrite-all = Overwrite all
cmd-overwrite-all-if-newer = Overwrite all if newer
cmd-keep-both-for-all = Keep both for all
cmd-skip-all = Skip all
cmd-close-jobs = Close jobs
cmd-go-to-tab-1 = Go to tab 1
cmd-go-to-tab-2 = Go to tab 2
cmd-go-to-tab-3 = Go to tab 3
cmd-go-to-tab-4 = Go to tab 4
cmd-go-to-tab-5 = Go to tab 5
cmd-go-to-tab-6 = Go to tab 6
cmd-go-to-tab-7 = Go to tab 7
cmd-go-to-tab-8 = Go to tab 8
cmd-go-to-the-last-tab = Go to the last tab
cmd-command-palette = Command palette
cmd-reveal-in-file-manager = { $os ->
    [macos] Reveal in Finder
    [windows] Show in Explorer
   *[other] Show in the file manager
}
cmd-delete = { $os ->
    [windows] Delete to the Recycle Bin
   *[other] Delete to the Trash
}

## The command palette

palette-title = Commands
palette-search = Run a command

## Menus. menu-about to menu-zoom are the Mac's own.

menu-file = File
menu-edit = Edit
menu-view = View
menu-go = Go
menu-jobs = Jobs
menu-window = Window
menu-help = Help
menu-about = About spud
menu-settings = Settings…
menu-hide = Hide spud
menu-hide-others = Hide Others
menu-show-all = Show All
menu-quit = Quit spud
menu-minimize = Minimize
menu-zoom = Zoom

## The Keys page: where commands work, and keys that can't be changed.

keys-place-file-list = File list
keys-place-jobs-drawer = Jobs drawer
keys-place-bars = Bars
keys-place-preview = Preview
keys-place-compare = Compare
keys-place-rename-list = Rename list
keys-place-settings = Settings
keys-move-cursor = Move the cursor
keys-find-item = Find an item
keys-type-name = type its name
keys-mark-mouse = Mark with the mouse
keys-modifier-click = { $os ->
    [macos] ⇧click, ⌘click
   *[other] Shift+click, Ctrl+click
}
keys-open-mouse = Open with the mouse
keys-double-click = double-click
keys-menu-of-commands = A menu of commands
keys-right-click = right-click
keys-confirm = Confirm
keys-cancel = Cancel
keys-clash-rule = Clash rule in the copy bar
keys-format = Format in the pack bar
keys-fill-in = Fill in a folder in the path bar
keys-pick-suggested = Pick a suggested folder
keys-close-preview = Close the preview
keys-previous-next-item = Previous or next item
keys-rendered-source = Rendered or as source
keys-scroll = Scroll
keys-top-bottom = Top or bottom
keys-close-comparison = Close the comparison
keys-next-previous-change = Next or previous change
keys-rename-items = Rename the items
keys-leave-without-renaming = Leave without renaming
keys-add-cursor = Add a cursor above or below
keys-find-replace = Find, or find and replace
keys-previous-next-job = Previous or next job
keys-quit-or-stay = Quit with jobs running, or stay
keys-into-list = Into the list
keys-change-setting = Change a setting
keys-wait-new-key = Wait for a command's new key
keys-wait-one-more = Wait for one more key
keys-back-to-default = Back to the default
keys-previous-next-page = Previous or next page
keys-close-settings = Close the settings

## The vim keys' popup: the names of groups of keys, after a +.

keys-group-find = +find
keys-group-search = +search
keys-group-tabs = +tabs
keys-group-panes = +panes
keys-group-quit = +quit
keys-group-archive = +archive
keys-group-go-to = +go to
keys-group-sort = +sort
keys-group-more = +more

## Numbers: what sets thousands apart, as in 41,207.

thousands-separator = ,

## Panes

pane-column-name = Name
pane-column-size = Size
pane-column-modified = Modified
# How a column is sorted, as a screen reader says it after the column's name.
pane-sort-a-to-z = A to Z
pane-sort-z-to-a = Z to A
pane-sort-smallest-first = smallest first
pane-sort-largest-first = largest first
pane-sort-oldest-first = oldest first
pane-sort-newest-first = newest first
pane-empty-folder = Empty folder
# What a screen reader says for an item. One that is several of these says each in turn, such as
# "photos (folder) (marked)".
pane-folder = { $name } (folder)
pane-hidden = { $name } (hidden)
pane-marked-item = { $name } (marked)
pane-cut = { $name } (cut)
# How messages name several items at once.
pane-items = { $count ->
    [one] { $count } item
   *[other] { $count } items
}
# The status line, with $size the files' total size.
pane-in-range = { $count } in range · { $size }
pane-listed = { $count ->
    [one] { $count } item
   *[other] { $count } items
} · { $size }
pane-marked = { $count } marked · { $size }
# The status line when a file's size isn't known, as inside a lone .gz or .bz2.
pane-in-range-no-size = { $count } in range
pane-marked-no-size = { $count } marked
# The status line inside an archive: $count is what the status line says otherwise, $name the
# archive's file name, such as photos.zip.
pane-in-archive = { $count } · inside { $name }, read-only
# While files are dragged over a folder.
pane-drop-already-in = Already in { $name }
# $what: a file's name or how many items, as pane-items says it.
pane-drop-copy = Copy { $what } to { $name }
# Items inside an archive dragged out of it; $what as in pane-drop-copy.
pane-drop-extract = Extract { $what } to { $name }
pane-free = { $size } free
pane-no-such-folder = no such folder
# The copy, move and extract bar: the label before the folder typed, then what to do when a name's
# taken.
pane-copy-to = Copy { $what } to
pane-move-to = Move { $what } to
pane-extract-to = Extract { $what } to
pane-on-clash = on clash:
pane-clash-ask = ask
pane-clash-skip = skip
pane-clash-overwrite = overwrite
pane-clash-overwrite-older = overwrite older
pane-clash-keep-both = keep both
# The pack bar: the label before the archive's path typed, then the format its name's ending picks.
pane-pack-into = Pack { $what } into
pane-format = format:
pane-find = find: { $text }
# The tab shown, as a screen reader says it.
pane-tab-shown = { $name } (shown)
# Under the path bar: how many more folders the typed path could be heading for.
pane-more = { $count } more

## Notes on the status line

note-drag-failed = Couldn't drag out: { $error }
note-folder-removed = { $name } was removed
# $name: an archive's file name, such as photos.zip.
note-archive-removed = { $name } was removed
note-skipped-gone = Skipped { $name }: it's gone
note-skipped-gone-many = Skipped { $count } folders that are gone
note-not-there = { $path } isn't there
note-not-there-anymore = { $path } isn't there anymore
note-hidden = { $name } is hidden
note-already-bookmarked = Already bookmarked as { $name }
# $file: the settings file's name.
note-bookmarked-not-saved = Bookmarked { $name } (not saved: { $file } has a problem)
note-bookmarked-key = Bookmarked { $name } · { $key } lists bookmarks
note-bookmarked = Bookmarked { $name }
note-no-app-opened = No app opened { $name }
# $name: an archive's file name, such as photos.zip.
note-opened-copy = Opened a temporary copy; changes won't go back into { $name }
# $name: a file's name.
note-extracting = Extracting { $name }...
note-extracting-many = Extracting { $count ->
    [one] { $count } item
   *[other] { $count } items
}...
note-deleting = Deleting { $count ->
    [one] { $count } item
   *[other] { $count } items
}...
note-renaming = Renaming...
note-renaming-many = Renaming { $count ->
    [one] { $count } item
   *[other] { $count } items
}...
# $why: why the first one failed.
note-rename-failed = Couldn't rename { $failed } of { $count ->
    [one] { $count } item
   *[other] { $count } items
}: { $why }
note-creating-folder = Creating folder...

## What was done, as undoing names it: "Undid delete of a.txt".

done-delete = delete of { $name }
done-delete-many = delete of { $count } items
done-rename = rename of { $from } to { $to }
done-rename-many = rename of { $count } items
done-new-folder = new folder { $name }

## Prompts. The keys line is key hints: each the key, a space, then what it does.

ask-delete-permanently = Permanently delete { $what }? It won't go to the { $os ->
    [windows] Recycle Bin
   *[other] Trash
}.
ask-delete-permanently-keys = Enter delete · Esc cancel
ask-no-bin = { $what } can't go to the { $os ->
    [windows] Recycle Bin
   *[other] Trash
}. Delete for good?
ask-no-bin-keys = Enter delete · Esc keep

## Finding by name in a pane, vim's / line: which match the cursor is on.

find-line-at = { $at } of { $count }
find-line-no-match = no match

## The rename list

rename-title = Rename { $count } items in { $folder }
rename-changes = { $changed } of { $count } change
rename-keys = { $os ->
    [macos] ⏎ rename · Esc cancel
   *[other] Enter rename · Esc cancel
}
rename-new-names = New names
rename-esc-again = Esc again drops the new names
rename-problem = line { $line }: { $problem }
# The cursor's line's old name.
rename-was = was { $name }

## Key hints the pickers share: each the key, a space, then what it does.

hint-go = { $os ->
    [macos] ⏎ go
   *[other] Enter go
}
hint-new-tab = { $os ->
    [macos] ⌘⏎ new tab
   *[other] Ctrl+Enter new tab
}
hint-remove = { $os ->
    [macos] ⌦ remove
   *[other] Del remove
}

## Bookmarks. $side: the pane, left or right.

bookmark-title = Bookmarks
bookmark-search = Go to a bookmark in the { $side ->
    [left] left
   *[right] right
} pane
# A bookmark whose folder is gone.
bookmark-missing = missing
bookmark-row-missing = { $name } { $path } missing
bookmark-none = No bookmarks yet
bookmark-none-key = No bookmarks yet · { $key } bookmarks the folder you're in

## Drives. $side: the pane, left or right.

drive-title = Drives
drive-search = Go to a drive in the { $side ->
    [left] left
   *[right] right
} pane
drive-hint-eject = { $os ->
    [macos] ⌘E eject
   *[other] Ctrl+E eject
}
# Several drives' names: "A (E:), B (F:) and C (G:)".
drive-names = { $first } and { $last }
drive-space = { $free } free of { $total }
drive-offline = offline
drive-not-mounted = not mounted
drive-no-disc = no disc
drive-ejecting = ejecting…
drive-tag-external = ext
drive-tag-network = net
drive-tag-disc = disc
# Why a drive couldn't be ejected or mounted; "it" is the drive.
drive-failed = it failed
drive-file-open = a program has a file open on it
drive-veto-program = { $name } is using it
drive-veto-service = the { $name } service is using it
drive-veto-in-use = something is still using it
drive-veto-admin = it needs administrator rights
drive-veto-other = Windows refused (veto { $kind })
drive-refused = Windows refused (error { $code })
drive-no-letter = it has no drive letter
drive-no-device = spud can't tell which device it's on
drive-not-mounted-reason = it isn't mounted
drive-mounted-unseen = it mounted somewhere spud can't see
drive-tool-missing = { $tool } isn't installed
drive-no-path = macOS can't read its path

## Find a file

find-in = Find in { $folder }
find-keys = { $os ->
    [macos] ⏎ go to · ⌘⏎ show in pane · ⌘I all files
   *[other] Enter go to · Ctrl+Enter show in pane · Ctrl+I all files
}
find-nothing = Nothing here to find
find-matched = { $matched } of { $found }
# $shown: $count written with its thousands set apart.
find-files = { $count ->
    [one] { $shown } file
   *[other] { $shown } files
}
find-looking = looking…
find-all-files = all files

## Search inside files

search-in = Search in { $folder }
# Shown in the empty field for which files; the patterns are an example.
search-files = Files, such as *.log, !old*
search-keys = { $os ->
    [macos] ⏎ go to · ⇥ which files · ⌘R regex · ⌘I all files · F5 again
   *[other] Enter go to · Tab which files · Ctrl+R regex · Ctrl+I all files · F5 again
}
# $shown: $count written with its thousands set apart. $files: search-in-files below.
search-lines = { $count ->
    [one] { $shown } line in { $files }
   *[other] { $shown } lines in { $files }
}
search-in-files = { $count ->
    [one] { $count } file
   *[other] { $count } files
}
search-most = first { $count } lines
search-none = no match
search-stopped = stopped
# Files that OneDrive or iCloud keeps online, so reading them would download them.
search-online-only = { $count } online only
search-regex = regex
# $why: what's wrong with the regular expression, always in English.
search-wrong-text = not a regex: { $why }
search-wrong-files = "{ $pattern }" isn't a file pattern

## Open with

open-with-title = Open with
# $what: a file's name or how many items, as pane-items says it.
open-with-search = Open { $what } with
open-with-default = default
open-with-other = Other app…
open-with-looking = Looking for apps
open-with-gone = That app no longer opens these files
open-with-unreadable = That app's desktop entry can't be read

## More notes on the status line

note-checking-updates = Checking for updates...
note-update-out = spud { $version } is out
note-update-latest = spud { $version } is the latest
# $reason: one of the update- reasons below.
note-update-failed = Couldn't check for updates: { $reason }
note-compare-pick = Mark two files to compare, or put each pane's cursor on one
note-compare-in-archive = Extract them first to compare them
note-search-in-archive = Extract the files first to search inside them
# $name: an archive's file name, such as photos.zip.
note-archive-read-only = { $name } can't be changed; extract first
# $name: a file's name.
note-not-an-archive = { $name } isn't an archive spud can open
note-settings-file-failed = Couldn't make the settings file: { $error }
note-clipboard-failed = Couldn't use the clipboard: { $error }
# $what: a file's name or how many items, as pane-items says it; $count: how many items.
note-cut = Cut { $what }
note-cut-key = Cut { $what } · { $paste } in another folder moves { $count ->
    [one] it
   *[other] them
}
note-copied = Copied { $what }
note-copied-to = Copied { $what } to { $to }
note-copied-to-undo = Copied { $what } to { $to } · { $key } undoes
note-extracted-to = Extracted { $what } to { $to }
note-extracted-to-undo = Extracted { $what } to { $to } · { $key } undoes
note-nothing-to-paste = Nothing to paste: the clipboard holds no files
note-copied-path = Copied the path of { $what }
note-copied-paths = Copied { $count } paths
note-open-with-failed = Couldn't open with that app: { $error }
# $names: the drives' names, as drive-names joins them; $reason: one of the drive- reasons.
note-connect-failed = Couldn't connect { $names }: { $reason }
note-mount-failed = Couldn't mount { $names }: { $reason }
note-no-disc = No disc in { $title }
note-cant-eject = { $names } can't be ejected
note-not-connected = { $names } isn't connected
# $drives: how many drives $names names; $jobs: how many jobs use them.
note-drive-in-use = { $names } { $drives ->
    [one] is
   *[other] are
} in use by { $jobs ->
    [one] { $jobs } job
   *[other] { $jobs } jobs
}
note-drive-in-use-key = { $names } { $drives ->
    [one] is
   *[other] are
} in use by { $jobs ->
    [one] { $jobs } job
   *[other] { $jobs } jobs
} ({ $key })
note-ejected = Ejected { $names }
note-eject-failed = Couldn't eject { $names }: { $reason }
note-nothing-to-undo = Nothing to undo
note-undo-still-running = The last operation is still running
note-cant-undo-permanent = Can't undo a permanent delete
# $what: one of the done- phrases.
note-undid = Undid { $what }
note-stopped-undoing = Stopped undoing { $what }
# $said: note-undid or note-stopped-undoing; $names: up to three of the items' names.
note-undo-left = { $said } · { $count } changed since, left alone: { $names }
# $reason: why, such as delete-still-there or the system's own words.
note-delete-failed = Couldn't delete { $count ->
    [one] { $count } item
   *[other] { $count } items
}: { $reason }
delete-still-there = the files are still there

## More of what was done, as undoing names it.

done-copy = copy of { $name } to { $to }
done-copy-many = copy of { $count } items to { $to }
done-move = move of { $name } to { $to }
done-move-many = move of { $count } items to { $to }
done-extract = extract of { $name } to { $to }
done-extract-many = extract of { $count } items to { $to }
done-pack = pack of { $name } into { $to }
done-pack-many = pack of { $count } items into { $to }

## The file chooser's button, for Open with's Other app.

open-with-choose = Open

## Jobs

jobs-title = Jobs
jobs-none = No jobs
# The verb before a job's items in its row.
job-copy = copy
job-move = move
job-extract = extract
job-pack = pack
job-undo = undo
job-items = { $count } items
# A folder's size in a conflict list.
job-folder = folder
# A job as a screen reader says it: "copy 3 items to D:\backup: 42%".
job-described = { $verb } { $what } to { $to }: { $status }
# A pack as a screen reader says it: "pack 3 items into D:\backup\photos.zip: done".
job-described-into = { $verb } { $what } into { $to }: { $status }
job-done = done
job-paused = paused
job-waiting = waiting for the disk
job-cancelling = cancelling...
job-paused-at = paused · { $percent }%
# $speed: a size per second; $left: the time left, as 1:05.
job-progress = { $percent }% · { $speed }/s · { $left }
jobs-speed = { $speed }/s
# The summary at the bottom of the window.
jobs-running = ⇅ { $count ->
    [one] { $count } job
   *[other] { $count } jobs
}
jobs-left = { $time } left
jobs-conflicts = ! { $count ->
    [one] { $count } conflict
   *[other] { $count } conflicts
}
jobs-with-problems = ! { $count } with problems
jobs-finished-with-problems = ! { $count } finished with problems
jobs-quit = { $count ->
    [one] { $count } job is still running. Quit and cancel it?
   *[other] { $count } jobs are still running. Quit and cancel them?
}   Enter quit · Esc stay
jobs-closing = Cancelling jobs before closing...
# The footer's key hints: what each key does.
jobs-hint-preview = preview
jobs-hint-copy = copy
jobs-hint-move = move
jobs-hint-commands = commands
jobs-hint-keys = keys
# Key hints, each the key, a space, then what it does; with the vim keys on, b keeps both.
jobs-conflict-keys = o overwrite · u overwrite older · k keep both · s skip · Shift+key all
jobs-conflict-keys-vim = o overwrite · u overwrite older · b keep both · s skip · Shift+key all
# A conflict as a screen reader says it: each side's size and date.
jobs-conflict = { $name }: new { $new_size } { $new_date }, existing { $old_size } { $old_date }
jobs-conflict-new = new
jobs-conflict-existing = existing
jobs-no-bin = no { $os ->
    [windows] Recycle Bin
   *[other] Trash
}: o deletes the old one for good

## A job's report

report-conflicts = { $count ->
    [one] { $count } conflict
   *[other] { $count } conflicts
}
# $name: the first item that failed; $reason: why.
report-failed = { $count } failed, { $name }: { $reason }
# $what: one of the transfer-lost- messages.
report-detail-lost = { $name } copied, but { $what }
report-details-lost = { $count } copied without everything kept, { $name }: { $what }

## Copying and moving

transfer-type-name = Type a name
transfer-already-there = It's already there; type a new name
transfer-already-there-many = They're already in that folder
transfer-into-itself = Can't put a folder inside itself
transfer-will-create = Will create { $folder }
transfer-cant-delete-old = can't delete the old one: { $error }
transfer-cant-bin-old = can't put the old one in the { $os ->
    [windows] Recycle Bin
   *[other] Trash
}: { $error }
transfer-new-one-at = { $error }; the new one is at { $path }
transfer-size-differs = the copy came out a different size
transfer-lost-xattrs = its extended attributes weren't kept
transfer-lost-acl = its access list wasn't kept
transfer-lost-permissions = its permissions weren't kept
transfer-lost-dates = its dates weren't kept

## Extracting

extract-link-outside = it links outside the folder, so it wasn't made
extract-link-windows = links aren't made on Windows
extract-hard-link-missing = what it links to wasn't extracted with it
extract-unsafe-names = { $count ->
    [one] { $count } item with an unsafe name was left out
   *[other] { $count } items with unsafe names were left out
}

## Packing

# Why a link to a folder was left out of a 7z, which stores what links lead to.
pack-link-loop = it leads to a folder it's inside
# Why the pack bar won't pack into the name typed, which ends in no format it packs.
pack-pick-format = Pick zip, tar.gz, tar.zst or 7z (Tab)

## Names that can't be used

name-empty = Name is empty
name-exists = "{ $name }" already exists
name-reserved = "{ $name }" is reserved
# $char: the character, quoted, as '*'.
name-cant-contain = Can't contain { $char }
name-cant-end = Can't end with a space or a dot
name-reserved-windows = "{ $name }" is reserved by Windows

## The rename list's problems

bulk-names-for-items = { $count ->
    [one] { $count } name
   *[other] { $count } names
} for { $items } items
bulk-whole-only = This name can only be changed by itself
bulk-twice = "{ $name }" is here twice
# $why: why a rename failed; $path: an item a rename couldn't put back.
bulk-one-is-now = { $why }; one is now { $path }: { $error }

## The Recycle Bin's reasons

bin-windows-skipped = Windows skipped it
bin-windows-error = Windows error { $code }
bin-still-there = it's still there
bin-not-full-path = not a full path

## Quick view

# A folder's contents once counted.
viewer-contents = { $count ->
    [one] { $count } item
   *[other] { $count } items
}, { $size }
viewer-lines = { $count ->
    [one] { $count } line
   *[other] { $count } lines
}
viewer-first-lines = first { $count ->
    [one] { $count } line
   *[other] { $count } lines
}
# What a Markdown file shows, then what Tab shows instead; keep " · Tab " as it is.
viewer-rendered = rendered · Tab source
viewer-source = source · Tab rendered
viewer-picture = picture
viewer-text-of = Text of { $name }
# Key hints, each the key, a space, then what it does.
viewer-keys = ←→ items · Esc close
viewer-keys-tab = Tab { $to } · ←→ items · Esc close
viewer-counting = Counting...
viewer-no-preview = No preview for this kind of file
viewer-extract-first = Extract it first to preview it
viewer-name = Name
viewer-kind = Kind
viewer-size = Size
viewer-modified = Modified
viewer-created = Created
viewer-permissions = Permissions
viewer-link = Link
viewer-folder = Folder
viewer-file = File
viewer-read-only = read-only
viewer-read-write = read and write

## Compare files

compare-comparing = Comparing…
compare-identical = The files are identical
compare-line-endings = Same text; only the line endings differ
compare-differ-at = The files differ, starting at offset { $offset }
compare-failed = Couldn't compare: { $error }
# Key hints, each the key, a space, then what it does.
compare-keys = { $next } next change · { $previous } previous · Esc close

## Updates

update-notice = spud { $version } is out, open the release page
# After "spud" and the version, in the footer.
update-is-out = is out
update-hide = Hide the update notice
update-timed-out = timed out
update-answered = GitHub answered { $code }
update-unreachable = couldn't reach GitHub
update-no-way = no way to reach GitHub
update-unreadable = couldn't read the latest version

## The font picker

font-search-mono = Font for sizes, dates, keys and code
font-search-ui = Font for names, labels and menus
font-default = default
font-looking = Looking for fonts…
font-none-match = No fonts match
font-keys = { $os ->
    [macos] ⏎ use · Esc cancel
   *[other] Enter use · Esc cancel
}

## More problems: with the settings file and the clipboard

# $name: a command's name in the settings file, such as keys.copy_to.
setting-not-command = `{ $name }` isn't a command
settings-os-no-place = the OS has no place for settings
clipboard-not-unicode = { $path } isn't valid Unicode
clipboard-cant-cut = can't mark the files as cut

## What went wrong, in spud's words, for the system's most common errors. Others show as the
## system words them.

error-not-found = it isn't there
error-access-denied = access is denied
error-disk-full = the disk is full
error-already-exists = something with that name is already there
error-read-only = the disk is read-only
error-in-use = another program is using it
# $name: an archive's file name, such as photos.zip.
archive-needs-password = { $name } needs a password
archive-wrong-password = That's not the password
# $reason: why the archive's reader refused it: one of the archive- reasons below, or else
# the reader's own words.
archive-unreadable = Couldn't read { $name }: { $reason }
archive-not-7z = it isn't a 7z archive
# $method: the name of the way it's packed, such as BROTLI.
archive-method = it's packed with { $method }, which spud can't unpack
archive-cut-short = it's cut short

## What a row's icon says it is, for screen readers.
kind-folder = folder
kind-code = code
kind-document = document
kind-picture = picture
kind-video = video
kind-audio = audio
kind-archive = archive
kind-file = file

## Used only by the i18n tests: a plural and an argument shown as written.

test-files = { $count ->
    [one] { $count } file
   *[other] { $count } files
}
test-named = Named { $name }
test-os = { $os ->
    [windows] windows
    [macos] macos
   *[other] linux
}
