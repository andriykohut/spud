//! One file pane: a table over a directory listing with keyboard navigation,
//! type-to-find, and dragging files out to other apps. A pane holds one or
//! more tabs, each a folder with its own order, cursor, marks and history of
//! the folders it showed before, to go back and forward through; it shows
//! one at a time and keeps the others as they were left, unlisted and
//! unwatched, until shown again.

use std::{
    collections::HashSet,
    io, mem,
    ops::{Range, RangeInclusive},
    path::{Component, MAIN_SEPARATOR, MAIN_SEPARATOR_STR, Path, PathBuf},
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

use futures::StreamExt as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    component::{
        ActiveTheme as _, FocusableExt as _, Icon, Sizable as _, h_flex,
        input::{InputEvent, InputState, MoveDown, MoveUp, Position},
        live_region::LiveRegion,
        menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem, ShowContextMenu},
        table::{Column, DataTable, TableDelegate, TableEvent, TableState},
        v_flex,
    },
    *,
};
#[cfg(any(windows, target_os = "linux"))]
use raw_window_handle::HasWindowHandle as _;
use spud_core::{
    Entry, Marks, Sort, SortBy, archive, bulk,
    drives::space,
    find_prefix, format_modified, format_size, goto,
    history::{History, Step, Way},
    i18n::error_text,
    kind::{Kind, extension_start},
    list_dir, ops,
    settings::{COLOUR_BY_KIND, FOLDERS_ON_TOP, ICONS, SHOW_HIDDEN, TABS, Value, short_path},
    sort::{self, Collation},
    state::{Cursor, PaneState, PaneTabs},
    t,
    transfer::{self, Clash, Transfer},
    undo::Done,
};

use crate::layout::{content_width, margin, text_width};
use crate::theme as ink;
use crate::{
    jobs::{Jobs, Last},
    keys,
    settings::{FILE, Store},
    watch::watch,
    workspace,
};

mod archives;
mod bars;
mod drag;
mod go_to;
mod render;
mod table;
mod tabs;
pub(crate) mod vim;

pub(crate) use archives::Then;
use archives::{Extraction, archive_of, not_an_archive};
use bars::{Bar, Message, Prompt, name_field, prompt_text, transfer_label};
#[cfg(windows)]
use drag::start_drag_out;
use drag::{DragLabel, DraggedRows, Dropping, claim_drop, drop_catcher};
use go_to::{GoTo, path_parts};
use table::{Files, ROW_HEIGHT, column_widths, fit_names, folder_menu, gutter_width, row_menu};
use tabs::Tab;
pub(crate) use tabs::tab_name;

actions!(
    pane,
    [
        Open,
        Parent,
        ToggleMark,
        MarkUp,
        MarkDown,
        MarkToStart,
        MarkToEnd,
        MarkAll,
        InvertMarks,
        ClearMarks,
        Delete,
        DeletePermanently,
        ConfirmPrompt,
        CancelPrompt,
        Rename,
        NewFolder,
        Refresh,
        GoToPath,
        FillIn,
        ConfirmField,
        CancelField,
        NextClash,
        PreviousClash,
        NextFormat,
        PreviousFormat,
        SortByName,
        SortBySize,
        SortByModified,
        ReverseSort,
        ToggleHidden,
        NewTab,
        OpenInNewTab,
        CloseTab,
        NextTab,
        PreviousTab,
        MoveTabLeft,
        MoveTabRight,
        GoToTab1,
        GoToTab2,
        GoToTab3,
        GoToTab4,
        GoToTab5,
        GoToTab6,
        GoToTab7,
        GoToTab8,
        GoToLastTab,
        GoBack,
        GoForward,
        BookmarkThisFolder,
        RevealInFileManager,
        ExtractHere
    ]
);

/// The commands that would change the folder they run in. Inside an archive
/// the menus grey them out and the palette draws them quiet; run anyway, by
/// their keys or from the palette, they only say why in the note (see
/// [`Pane::refuse_in_archive`]).
pub const CHANGES: &[&dyn Action] = &[
    &Delete,
    &DeletePermanently,
    &Rename,
    &NewFolder,
    &ExtractHere,
    &workspace::Pack,
    &workspace::MoveTo,
    &workspace::CutFiles,
    &workspace::PasteFiles,
    #[cfg(target_os = "macos")]
    &workspace::MoveHere,
];

/// Whether `action` is one of [`CHANGES`].
pub fn changes(action: &dyn Action) -> bool {
    CHANGES.iter().any(|change| change.partial_eq(action))
}

/// The key for [`RevealInFileManager`]: VS Code's and Zed's.
const REVEAL_KEY: &str = if cfg!(target_os = "macos") {
    "cmd-alt-r"
} else {
    "alt-shift-r"
};

const CONTEXT: &str = "Pane";
/// File-list keys apply only while the list itself has focus, not the pane's prompt.
/// Bound at the table's depth, they also take precedence over the table's own Escape,
/// which would clear the cursor row.
pub(crate) const LIST: &str = "Pane > DataTable";
const PROMPT: &str = "Prompt";
/// A text field for a file or folder name: the rename field in a row, or the new-folder bar.
pub(crate) const FIELD: &str = "NameField";
/// The copy or move bar, around its text field.
const TRANSFER_BAR: &str = "TransferBar";
/// The pack bar, around its text field.
const PACK_BAR: &str = "PackBar";
/// The path bar while a path is being typed in it.
pub(crate) const PATH_BAR: &str = "PathBar";
/// How many of the folders a typed path could be heading for are listed under it.
const SUGGESTIONS: usize = 8;
/// The size of the path bar's text, at the default text size.
const PATH_TEXT: f32 = 12.;
/// The most letters of a file's name that a bar's label shows, so the path
/// typed after it keeps some room.
const LABEL_NAME: usize = 24;
/// How tall the field a path is typed into is on the frame's top line, at the default text
/// size.
const GO_TO_FIELD: f32 = 22.;
/// The sizes of the column headers' labels and of their sort arrows, at the default text size.
const HEADER_TEXT: f32 = 10.5;
const ARROW_TEXT: f32 = 7.;
/// The narrowest the Name column gets for another column's sake, at the default text size:
/// a pane with less room left for names drops its Modified column, then its Size column.
const NAME_MIN: f32 = 120.;
/// Characters typed within this gap extend the type-to-find prefix; a longer pause starts a new one.
const FIND_RESET: Duration = Duration::from_millis(800);
/// How long the pane waits after a change in its folder for the rest of the
/// burst, such as a copy's other files, before listing the folder once.
const BATCH: Duration = Duration::from_millis(250);
/// Distance in pixels the mouse must travel with the button held before a press becomes a drag.
#[cfg(windows)]
const DRAG_THRESHOLD: f32 = 6.;

pub fn bind_keys(cx: &mut App) {
    // Other file managers' keys, beside spud's own. Bound first, so that the palette shows
    // spud's.
    bind_tab_key("f5", Refresh, cx);
    bind_tab_key(secondary!("f"), workspace::FindAFile, cx);
    if !cfg!(target_os = "macos") {
        bind_tab_key("alt-up", Parent, cx);
        bind_tab_key("ctrl-space", ToggleMark, cx);
        bind_tab_key("ctrl-pageup", PreviousTab, cx);
        bind_tab_key("ctrl-pagedown", NextTab, cx);
    }
    cx.bind_keys([
        KeyBinding::new("enter", Open, Some(LIST)),
        KeyBinding::new("backspace", Parent, Some(LIST)),
        KeyBinding::new("insert", ToggleMark, Some(LIST)),
        KeyBinding::new("shift-up", MarkUp, Some(LIST)),
        KeyBinding::new("shift-down", MarkDown, Some(LIST)),
        KeyBinding::new("shift-home", MarkToStart, Some(LIST)),
        KeyBinding::new("shift-end", MarkToEnd, Some(LIST)),
        KeyBinding::new(secondary!("a"), MarkAll, Some(LIST)),
        KeyBinding::new("*", InvertMarks, Some(LIST)),
        KeyBinding::new("escape", ClearMarks, Some(LIST)),
        KeyBinding::new("delete", Delete, Some(LIST)),
        KeyBinding::new("shift-delete", DeletePermanently, Some(LIST)),
        KeyBinding::new("enter", ConfirmPrompt, Some(PROMPT)),
        KeyBinding::new("escape", CancelPrompt, Some(PROMPT)),
        // While a prompt is open, Tab must not move focus to the other pane and leave it dangling.
        KeyBinding::new("tab", NoAction, Some(PROMPT)),
        KeyBinding::new("f2", Rename, Some(LIST)),
        KeyBinding::new(secondary!("shift-n"), NewFolder, Some(LIST)),
        KeyBinding::new(secondary!("r"), Refresh, Some(LIST)),
        KeyBinding::new(secondary!("l"), GoToPath, Some(LIST)),
        KeyBinding::new("ctrl-h", ToggleHidden, Some(LIST)),
        KeyBinding::new(REVEAL_KEY, RevealInFileManager, Some(LIST)),
        KeyBinding::new("enter", ConfirmField, Some(FIELD)),
        KeyBinding::new("escape", CancelField, Some(FIELD)),
        // The text field passes on keys it has no use for, such as Backspace at the start of the
        // text; they would reach the file list and the workspace, so they stop here.
        keys::guard("tab", FIELD),
        keys::guard("backspace", FIELD),
        keys::guard("left", FIELD),
        keys::guard("right", FIELD),
        keys::guard("insert", FIELD),
        keys::guard("space", FIELD),
        keys::guard("*", FIELD),
        keys::guard("?", FIELD),
        keys::guard("f2", FIELD),
        keys::guard(secondary!("shift-n"), FIELD),
        keys::guard(secondary!("r"), FIELD),
        keys::guard(secondary!("l"), FIELD),
        keys::guard("ctrl-h", FIELD),
        keys::guard(REVEAL_KEY, FIELD),
        keys::guard("alt-c", FIELD),
        keys::guard("alt-m", FIELD),
        keys::guard("alt-x", FIELD),
        keys::guard("alt-p", FIELD),
        keys::guard(secondary!("j"), FIELD),
        keys::guard(workspace::COPY_PATHS, FIELD),
        // Bound after Tab's guard above so that, matching at the same depth, these win.
        KeyBinding::new("tab", NextClash, Some("TransferBar > NameField")),
        KeyBinding::new("shift-tab", PreviousClash, Some("TransferBar > NameField")),
        KeyBinding::new("tab", NextFormat, Some("PackBar > NameField")),
        KeyBinding::new("shift-tab", PreviousFormat, Some("PackBar > NameField")),
        KeyBinding::new("tab", FillIn, Some("PathBar > NameField")),
    ]);
    // Tab keys act on the file list only; in a name field they stop there.
    bind_tab_key(secondary!("t"), NewTab, cx);
    bind_tab_key(secondary!("enter"), OpenInNewTab, cx);
    bind_tab_key(secondary!("w"), CloseTab, cx);
    bind_tab_key("ctrl-tab", NextTab, cx);
    bind_tab_key("ctrl-shift-tab", PreviousTab, cx);
    bind_tab_key("ctrl-shift-pageup", MoveTabLeft, cx);
    bind_tab_key("ctrl-shift-pagedown", MoveTabRight, cx);
    bind_tab_key(secondary!("1"), GoToTab1, cx);
    bind_tab_key(secondary!("2"), GoToTab2, cx);
    bind_tab_key(secondary!("3"), GoToTab3, cx);
    bind_tab_key(secondary!("4"), GoToTab4, cx);
    bind_tab_key(secondary!("5"), GoToTab5, cx);
    bind_tab_key(secondary!("6"), GoToTab6, cx);
    bind_tab_key(secondary!("7"), GoToTab7, cx);
    bind_tab_key(secondary!("8"), GoToTab8, cx);
    bind_tab_key(secondary!("9"), GoToLastTab, cx);
    // A browser's keys on Windows and Linux, Finder's on the Mac.
    if cfg!(target_os = "macos") {
        bind_tab_key("cmd-[", GoBack, cx);
        bind_tab_key("cmd-]", GoForward, cx);
    } else {
        bind_tab_key("alt-left", GoBack, cx);
        bind_tab_key("alt-right", GoForward, cx);
    }
    // A browser's key for bookmarking; B for bookmarks.
    bind_tab_key(secondary!("d"), BookmarkThisFolder, cx);
    bind_tab_key(secondary!("b"), workspace::GoToABookmark, cx);
    // D for drives; the Mac also gets Finder's Cmd+Shift+C below.
    bind_tab_key(secondary!("shift-d"), workspace::GoToADrive, cx);
    // P as in VS Code's "Go to File", beside the palette's Shift+P.
    bind_tab_key(secondary!("p"), workspace::FindAFile, cx);
    // An editor's key for searching in files.
    bind_tab_key(secondary!("shift-f"), workspace::SearchInsideFiles, cx);
    // Mac keyboards have no Insert, and Finder's keys for these; bound after the ones above so
    // that the palette shows them.
    if cfg!(target_os = "macos") {
        cx.bind_keys([
            KeyBinding::new("shift-space", ToggleMark, Some(LIST)),
            KeyBinding::new("cmd-backspace", Delete, Some(LIST)),
            KeyBinding::new("cmd-alt-backspace", DeletePermanently, Some(LIST)),
            KeyBinding::new("cmd-down", Open, Some(LIST)),
            KeyBinding::new("cmd-up", Parent, Some(LIST)),
            KeyBinding::new("cmd-shift-g", GoToPath, Some(LIST)),
            // Finder's key for its window listing the volumes.
            KeyBinding::new("cmd-shift-c", workspace::GoToADrive, Some(LIST)),
            // Finder's Cmd+Shift+., which macOS reports as Cmd+>.
            KeyBinding::new("cmd->", ToggleHidden, Some(LIST)),
            keys::guard("shift-space", FIELD),
            keys::guard("cmd-alt-backspace", FIELD),
            keys::guard("cmd-alt-v", FIELD),
            keys::guard("cmd-shift-g", FIELD),
            keys::guard("cmd-shift-c", FIELD),
            keys::guard("cmd->", FIELD),
        ]);
        // Finder's Cmd+Shift+] and Cmd+Shift+[, which macOS reports as Cmd+} and Cmd+{.
        bind_tab_key("cmd-}", NextTab, cx);
        bind_tab_key("cmd-{", PreviousTab, cx);
        // F2 needs fn on a Mac keyboard, and Return, Finder's rename, opens.
        bind_tab_key("shift-enter", Rename, cx);
    }
}

/// Binds `key` to `action` in the file list, and to nothing in a name field
/// within it.
fn bind_tab_key(key: &'static str, action: impl Action, cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new(key, action, Some(LIST)),
        keys::guard(key, FIELD),
    ]);
}

/// Folders whose contents a file operation in a pane changed.
pub struct Changed(pub Vec<PathBuf>);

/// Where a finished file operation leaves the pane.
#[derive(Default)]
struct Outcome {
    /// The entry for the cursor; it goes to the first row when that's gone.
    select: Option<PathBuf>,
    /// Entries to mark again.
    mark: HashSet<PathBuf>,
    error: Option<String>,
    /// What Ctrl+Z will undo, if the operation changed what it undoes.
    last: Option<Last>,
    /// A question to ask about what's left.
    prompt: Option<Prompt>,
}

impl Outcome {
    /// The cursor on the path `result` gives, or on `fallback` with the error.
    fn landing(result: std::io::Result<PathBuf>, fallback: Option<PathBuf>) -> Self {
        match result {
            Ok(path) => Self {
                select: Some(path),
                ..Self::default()
            },
            Err(e) => Self {
                select: fallback,
                error: Some(error_text(&e)),
                ..Self::default()
            },
        }
    }
}

/// Where a job was started: the pane and its tab shown then.
#[derive(Clone)]
pub struct Origin {
    pub pane: WeakEntity<Pane>,
    pub tab: u64,
}

/// Where a tab was before [`Pane::move_off`], for [`Pane::move_back`].
pub struct Moved {
    tab: u64,
    /// The home folder it went to.
    home: PathBuf,
    dir: PathBuf,
    select: Option<PathBuf>,
    row: Option<usize>,
    mark: HashSet<PathBuf>,
}

pub struct Pane {
    dir: PathBuf,
    tabs: Vec<Tab>,
    /// Which of `tabs` is shown.
    shown: usize,
    /// The id the next new tab gets.
    next_tab: u64,
    /// Whether the tab row is drawn: the workspace draws it in both panes
    /// once either has two tabs, so their lists line up.
    tab_row: bool,
    tab_scroll: ScrollHandle,
    /// The shown tab, the tab count, the pane's width, the text size and the
    /// width of all the tabs that the row last brought the shown tab into
    /// view for.
    tab_fit: (usize, usize, Pixels, Pixels, Pixels),
    /// How many tabs are left of where the one being dragged would go; `None`
    /// while letting go of it would move nothing.
    tab_gap: Option<usize>,
    table: Entity<TableState<Files>>,
    /// Why the folder couldn't be listed.
    error: Option<SharedString>,
    /// Why the last file operation failed; cleared when the next one starts.
    op_error: Option<SharedString>,
    /// What a running file operation is doing, shown in the status bar.
    busy: Option<SharedString>,
    /// A word on the last thing done, such as an undo, shown in the status
    /// bar until the next file operation starts.
    note: Option<SharedString>,
    /// How many notes were set: each is a new live region, so the same note
    /// twice is read out twice.
    notes: usize,
    find: String,
    last_key: Instant,
    /// The count typed before a vim key, such as the 5 of `5j`.
    count: Option<usize>,
    /// The vim keys' `/` line while it's open.
    find_line: Option<vim::FindLine>,
    /// The text of the last `/` search, which `n` and `N` look for again.
    last_find: Option<String>,
    /// What `n` or `N` looked for, shown on the `/` line until the next key.
    found: Option<String>,
    prompt: Option<Prompt>,
    prompt_focus: FocusHandle,
    /// The text field in the bottom bar and what it's for.
    bar: Option<(Bar, Entity<InputState>)>,
    go_to: Option<GoTo>,
    /// Files being dragged over the pane.
    dropping: Option<Dropping>,
    /// Whether hidden items are listed, as the settings said when the folder was last listed.
    show_hidden: bool,
    /// Free bytes on the shown folder's drive, read with each listing;
    /// `None` until read, or where the OS doesn't say.
    free: Option<u64>,
    /// What [`Pane::archive`] gives, read with each listing.
    archive: Option<PathBuf>,
    /// The files inside an archive being copied to the temporary folder to
    /// open (see [`Pane::copy_out`]).
    copying: HashSet<PathBuf>,
    /// The sources of the extractions whose archives are being checked for
    /// passwords (see [`Pane::extract`]).
    extracting: Vec<PathBuf>,
    /// The window the pane is in, for opening the password bar from a listing.
    window: AnyWindowHandle,
    /// Where copies and moves go to run.
    jobs: Entity<Jobs>,
    /// Tells [`watch`]'s thread which folder to watch.
    watching: mpsc::Sender<PathBuf>,
    /// The folder changed while it was being listed, so it's listed again once that's done.
    stale: bool,
    _load: Task<()>,
    _refresh: Task<()>,
    /// Looks for the nearest folder still there on the way back or forward,
    /// or whether a bookmarked folder is there.
    _travel: Task<()>,
    _changes: Task<()>,
    _prompt_blur: Subscription,
    _count: Subscription,
}

impl Pane {
    /// A pane with `start`'s tabs, showing its shown tab's folder in its
    /// order with the cursor on its cursor item.
    pub fn new(
        start: PaneTabs,
        jobs: Entity<Jobs>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let tabs: Vec<Tab> = start
            .tabs
            .into_iter()
            .zip(0..)
            .map(|(PaneState { dir, sort, cursor }, id)| Tab {
                id,
                select: cursor.as_ref().map(|c| dir.join(&c.name)),
                row: cursor.map(|c| c.row),
                dir,
                sort,
                mark: HashSet::new(),
                history: History::default(),
            })
            .collect();
        let shown = start.shown;
        let (dir, sort, select, row) = {
            let tab = &tabs[shown];
            (tab.dir.clone(), tab.sort, tab.select.clone(), tab.row)
        };
        let files = Files {
            entries: Vec::new(),
            marks: Marks::default(),
            loading: true,
            press: None,
            rename: None,
            cut: HashSet::new(),
            cursor: None,
            active: false,
            in_archive: false,
            icons: true,
            colours: false,
            name_width: px(360.),
            size_width: px(84.),
            modified_width: px(124.),
            columns: 3,
            scale: 1.,
            gutter: None,
            sort,
            drop_row: None,
            visual: None,
            found: None,
            pane: cx.weak_entity(),
            focus: None,
            key_menu: None,
        };
        // A click on a header sorts by its column; selecting the column would take the cursor
        // row away.
        let table = cx.new(|cx| TableState::new(files, window, cx).col_selectable(false));
        table.update(cx, |table, cx| {
            table.delegate_mut().focus = Some(table.focus_handle(cx));
        });
        cx.subscribe_in(
            &table,
            window,
            |this, table, ev: &TableEvent, window, cx| {
                if let TableEvent::DoubleClickedRow(_) = ev
                    && table.read(cx).delegate().rename.is_none()
                {
                    this.open(&Open, window, cx);
                }
            },
        )
        .detach();
        cx.observe(&table, |_, _, cx| cx.notify()).detach();
        cx.observe_global::<crate::language::NamesReordered>(|this, cx| {
            let sort = this.sort(cx);
            this.set_sort(sort, cx);
        })
        .detach();
        cx.observe_global::<Store>(|this, cx| {
            let on_top = Store::get(cx).switch(&FOLDERS_ON_TOP);
            let sort = this.sort(cx);
            if sort.folders_first != on_top {
                this.set_sort(sort.with_folders_first(on_top), cx);
            }
            let show_hidden = Store::get(cx).switch(&SHOW_HIDDEN);
            if this.show_hidden != show_hidden {
                this.show_hidden = show_hidden;
                this.reload(cx);
            }
            // Tabs switched off: the pane keeps the folder it shows.
            if !Store::get(cx).switch(&TABS) && this.tabs.len() > 1 {
                this.save_shown(cx);
                this.tabs = vec![this.tabs.swap_remove(this.shown)];
                this.shown = 0;
                cx.notify();
            }
        })
        .detach();
        let prompt_focus = cx.focus_handle();
        // Clicking elsewhere answers a prompt with "no".
        let prompt_blur = cx.on_blur(&prompt_focus, window, |this, _, cx| {
            this.prompt = None;
            cx.notify();
        });

        let (changed, mut changes) = futures::channel::mpsc::unbounded();
        let (watching, dirs) = mpsc::channel();
        std::thread::spawn(move || watch(dirs, changed));
        let changes = cx.spawn(async move |this, cx| {
            while changes.next().await.is_some() {
                cx.background_executor().timer(BATCH).await;
                while changes.try_recv().is_ok() {}
                if this.update(cx, Self::refresh).is_err() {
                    break;
                }
            }
        });

        // A count is for the command it's typed before; any other key that
        // ends a command drops it. Observers run after that command took it.
        // Visual mode lasts through moves in this pane; a range command has
        // acted on the range by now, and other commands don't read it.
        let count = cx.observe_keystrokes(|this, event, window, cx| {
            if vim::digit(&event.keystroke).is_none() {
                this.count = None;
            }
            let moved = event.action.as_deref().is_some_and(vim::keeps_visual)
                && this.focus_handle(cx).is_focused(window);
            if event.action.is_some() && !moved {
                this.end_visual(cx);
            }
            let found_again = event.action.as_deref().is_some_and(vim::finds_again);
            if !found_again && this.found.take().is_some() {
                cx.notify();
            }
        });

        let next_tab = tabs.len() as u64;
        let mut this = Self {
            dir: dir.clone(),
            tabs,
            shown,
            next_tab,
            tab_row: false,
            tab_scroll: ScrollHandle::new(),
            tab_fit: Default::default(),
            tab_gap: None,
            table,
            error: None,
            op_error: None,
            busy: None,
            note: None,
            notes: 0,
            find: String::new(),
            last_key: Instant::now(),
            count: None,
            find_line: None,
            last_find: None,
            found: None,
            prompt: None,
            prompt_focus,
            bar: None,
            go_to: None,
            dropping: None,
            show_hidden: Store::get(cx).switch(&SHOW_HIDDEN),
            free: None,
            archive: None,
            copying: HashSet::new(),
            extracting: Vec::new(),
            // Not `window.window_handle()`, which on Windows and Linux is raw-window-handle's.
            window: Window::window_handle(window),
            jobs,
            watching,
            stale: false,
            _load: Task::ready(()),
            _refresh: Task::ready(()),
            _travel: Task::ready(()),
            _changes: changes,
            _prompt_blur: prompt_blur,
            _count: count,
        };
        this.list(dir, select, row, HashSet::new(), false, cx);
        this
    }

    /// The pane's tabs as spud remembers them between launches.
    pub fn remembered(&self, cx: &App) -> PaneTabs {
        let tabs = self.tabs.iter().enumerate().map(|(ix, tab)| {
            if ix != self.shown {
                let cursor = tab
                    .select
                    .as_deref()
                    .zip(tab.row)
                    .map(|(path, row)| Cursor {
                        name: file_name(path),
                        row,
                    });
                return PaneState {
                    dir: tab.dir.clone(),
                    sort: tab.sort,
                    cursor,
                };
            }
            let table = self.table.read(cx);
            let cursor = table.selected_row().and_then(|row| {
                let entry = table.delegate().entries.get(row)?;
                Some(Cursor {
                    name: entry.name.clone(),
                    row,
                })
            });
            PaneState {
                dir: self.dir.clone(),
                sort: self.sort(cx),
                cursor,
            }
        });
        PaneTabs {
            tabs: tabs.collect(),
            shown: self.shown,
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Where a job started from this pane now would come from: the pane and
    /// its shown tab.
    pub fn origin(&self, cx: &Context<Self>) -> Origin {
        Origin {
            pane: cx.weak_entity(),
            tab: self.shown_tab(),
        }
    }

    /// The order the pane lists its folder in.
    pub fn sort(&self, cx: &App) -> Sort {
        self.table.read(cx).delegate().sort
    }

    /// Whether a listing made in the order `sort`, its names in the order `collation`, is in the
    /// order the pane lists its folder in now: neither changed while it was on its way.
    fn in_order(&self, sort: Sort, collation: &Arc<Collation>, cx: &App) -> bool {
        sort == self.sort(cx) && Arc::ptr_eq(collation, &sort::collation())
    }

    /// Lists the folder in the order `sort` from now on, keeping the cursor
    /// on its item, scrolled into view, and the marks on theirs.
    fn set_sort(&mut self, sort: Sort, cx: &mut Context<Self>) {
        let (select, _, mark) = self.held(cx);
        let (entries, loading) = self.table.update(cx, |t, _| {
            let files = t.delegate_mut();
            files.sort = sort;
            (files.entries.clone(), files.loading)
        });
        // A listing on its way is put in order when it arrives; a folder that couldn't be listed
        // keeps saying why.
        if loading || self.error.is_some() {
            cx.notify();
            return;
        }
        self.show(Ok(entries), false, select, None, mark, cx);
    }

    /// Lists the folder again, keeping the cursor and the marks on the same names.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let (select, _, mark) = self.held(cx);
        let dir = self.dir.clone();
        self.navigate(dir, select, mark, cx);
    }

    /// Lists the folder again without disturbing anything: the cursor and the
    /// marks stay on their items, and a name being typed to find or being
    /// edited stays. When the folder is gone, goes up to the nearest folder
    /// that's still there, or the home folder, and says so.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.table.read(cx).delegate().loading {
            self.stale = true;
            return;
        }
        let dir = self.dir.clone();
        let (sort, show_hidden) = (self.sort(cx), self.show_hidden);
        let collation = sort::collation();
        let listing = cx.background_executor().spawn({
            let dir = dir.clone();
            async move {
                let result = list_dir(&dir, sort, show_hidden);
                let up = match &result {
                    Err(e) if gone(e) => nearest_existing_parent(&dir),
                    _ => None,
                }
                .map(|up| (removed_note(&dir, &up), up));
                (result, up, space(&dir).map(|s| s.free), archive_of(&dir))
            }
        });
        self._refresh = cx.spawn(async move |this, cx| {
            let (result, up, free, archive) = listing.await;
            this.update(cx, |this, cx| {
                // A folder opened meanwhile has a listing of its own coming.
                if this.dir != dir || this.table.read(cx).delegate().loading {
                    return;
                }
                // A folder that couldn't be listed before wasn't seen to go.
                if let Some((note, up)) = up.filter(|_| this.error.is_none()) {
                    this.navigate(up, None, HashSet::new(), cx);
                    this.set_note(note, cx);
                    return;
                }
                // A copy that fills the drive changes nothing else here.
                if (&this.free, &this.archive) != (&free, &archive) {
                    (this.free, this.archive) = (free, archive);
                    cx.notify();
                }
                let shown = &this.table.read(cx).delegate().entries;
                if this.error.is_none() && result.as_ref().is_ok_and(|e| e == shown) {
                    return;
                }
                let (select, row, mark) = this.held(cx);
                let in_order = this.in_order(sort, &collation, cx);
                this.show(result, in_order, select, row, mark, cx);
            })
            .ok();
        });
    }

    /// The cursor's item and row, and the marked items.
    fn held(&self, cx: &App) -> (Option<PathBuf>, Option<usize>, HashSet<PathBuf>) {
        let table = self.table.read(cx);
        let files = table.delegate();
        let row = table.selected_row();
        let select = row
            .and_then(|ix| files.entries.get(ix))
            .map(|e| e.path.clone());
        let mark = files
            .marks
            .marked()
            .map(|ix| files.entries[ix].path.clone())
            .collect();
        (select, row, mark)
    }

    /// The listed items and the cursor's row for the viewer to step through;
    /// `None` without a cursor row or while a name is being typed, when Space
    /// belongs to the name.
    pub fn viewable(&self, cx: &App) -> Option<(Vec<PathBuf>, usize)> {
        let table = self.table.read(cx);
        let row = table.selected_row().filter(|_| !self.finding())?;
        let items = table.delegate().entries.iter().map(|e| e.path.clone());
        Some((items.collect(), row))
    }

    /// Puts the cursor on the row of `path`, if it's listed.
    pub fn put_cursor_on(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.table.update(cx, |t, cx| {
            if let Some(row) = t.delegate().entries.iter().position(|e| e.path == path) {
                t.set_selected_row(row, cx);
            }
        });
    }

    /// Dims the rows of `paths`, the items cut to the clipboard, and undims the rest.
    pub fn set_cut(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        self.table.update(cx, |t, cx| {
            t.delegate_mut().cut = paths.iter().cloned().collect();
            cx.notify();
        });
    }

    /// Copies or moves `sources` into the folder shown, as a job per folder
    /// they come from. A copy into its own folder gets a number, as
    /// `a (2).txt`; a move into its own folder leaves it be. Items inside an
    /// archive are extracted, as [`Pane::extract`] does; moving them only
    /// says the archive can't be changed.
    pub fn paste(
        &mut self,
        how: Transfer,
        sources: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for (from, sources) in by_folder(sources) {
            let archive = archive::boundary(&from).map(|(file, _)| file);
            if let Some(file) = &archive
                && how == Transfer::Move
            {
                self.set_note(archive::read_only(file), cx);
                continue;
            }
            let here = same_folder(&from, &self.dir);
            if here && how == Transfer::Move {
                continue;
            }
            let dests: Vec<PathBuf> = sources
                .iter()
                .map(|s| {
                    let dest = self.dir.join(s.file_name().unwrap_or_default());
                    if here {
                        transfer::free_name(&dest, s.is_dir())
                    } else {
                        dest
                    }
                })
                .collect();
            if let Err(problem) = transfer::check(&sources, &dests) {
                self.set_note(problem, cx);
                continue;
            }
            if archive.is_some() {
                let e = Extraction {
                    sources,
                    dests,
                    on_clash: Clash::Ask,
                    dropped: false,
                };
                self.extract(e, window, cx);
                continue;
            }
            let origin = self.origin(cx);
            self.jobs.update(cx, |jobs, cx| {
                jobs.add(how, sources, dests, Clash::Ask, origin, cx);
            });
        }
    }

    /// Unmarks the entries at `paths` in the tab with id `tab`, whether it's
    /// shown or not; nothing when that tab has closed.
    pub fn unmark(&mut self, paths: &[PathBuf], tab: u64, cx: &mut Context<Self>) {
        if tab != self.shown_tab() {
            if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab) {
                tab.mark.retain(|marked| !paths.contains(marked));
            }
            return;
        }
        let paths: HashSet<&PathBuf> = paths.iter().collect();
        self.table.update(cx, |t, cx| {
            let files = t.delegate_mut();
            let rows: Vec<usize> = files
                .marks
                .marked()
                .filter(|&ix| paths.contains(&files.entries[ix].path))
                .collect();
            for ix in rows {
                files.marks.toggle(ix);
            }
            cx.notify();
        });
    }

    /// Lists `dir` on a background thread, then selects the entry at `select`
    /// and marks the entries at `mark` once the listing arrives. Without
    /// `select`, or when it's gone, the cursor keeps its row when `dir` is
    /// the folder already shown, and goes to the first row otherwise. Going
    /// to another folder is a step in the shown tab's history.
    fn navigate(
        &mut self,
        dir: PathBuf,
        select: Option<PathBuf>,
        mark: HashSet<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let same_row = (dir == self.dir)
            .then(|| self.table.read(cx).selected_row())
            .flatten();
        if dir != self.dir {
            let from = self.spot(cx);
            self.tabs[self.shown].history.left(from);
        }
        self.list(dir, select, same_row, mark, false, cx);
    }

    /// Where the shown tab is: its folder, and the cursor's item and row
    /// there, or the ones a listing on its way was started with.
    fn spot(&self, cx: &App) -> Step {
        let tab = &self.tabs[self.shown];
        let (select, row) = if self.table.read(cx).delegate().loading {
            (tab.select.clone(), tab.row)
        } else {
            let (select, row, _) = self.held(cx);
            (select, row)
        };
        Step {
            dir: self.dir.clone(),
            select,
            row,
        }
    }

    /// Goes `way` through the shown tab's history to the nearest folder
    /// that's still there; the ones on the way that are gone are dropped
    /// and named in the status bar. Whether a folder is there is looked up
    /// off the UI thread, since a drive that's gone can take a while to say
    /// so; nothing happens if the tab or its history changed meanwhile.
    fn travel(&mut self, way: Way, cx: &mut Context<Self>) {
        let dirs = self.steps(way);
        if dirs.is_empty() {
            return;
        }
        let tab = self.shown_tab();
        let found = cx.background_executor().spawn({
            let dirs = dirs.clone();
            // A place inside an archive counts as there while its archive file is.
            async move {
                dirs.iter()
                    .position(|dir| dir.is_dir() || archive::boundary(dir).is_some())
            }
        });
        self._travel = cx.spawn(async move |this, cx| {
            let found = found.await;
            this.update(cx, |this, cx| {
                if this.shown_tab() != tab || this.steps(way) != dirs {
                    return;
                }
                let skip = found.unwrap_or(dirs.len());
                let from = this.spot(cx);
                if let Some(step) = this.tabs[this.shown].history.go(way, skip, from) {
                    this.list(step.dir, step.select, step.row, HashSet::new(), false, cx);
                }
                match skip {
                    0 => {}
                    1 => this.set_note(t!("note-skipped-gone", name = folder_name(&dirs[0])), cx),
                    _ => this.set_note(t!("note-skipped-gone-many", count = skip), cx),
                }
            })
            .ok();
        });
    }

    /// Goes to the folder `dir`, a bookmark or a drive's root, as a step in
    /// the shown tab's history, or with `new_tab` opens it in a new tab when
    /// tabs are on; says so when it isn't there. Whether it's there is looked
    /// up off the UI thread, and nothing happens if another tab is shown
    /// meanwhile.
    pub fn go_to_place(&mut self, dir: PathBuf, new_tab: bool, cx: &mut Context<Self>) {
        let tab = self.shown_tab();
        let there = cx.background_executor().spawn({
            let dir = dir.clone();
            // A place inside an archive counts as there while its archive file is.
            async move { dir.is_dir() || archive::boundary(&dir).is_some() }
        });
        self._travel = cx.spawn(async move |this, cx| {
            let there = there.await;
            this.update(cx, |this, cx| {
                if this.shown_tab() != tab {
                    return;
                }
                if !there {
                    this.set_note(t!("note-not-there", path = short_path(&dir)), cx);
                } else if new_tab && Store::get(cx).switch(&TABS) {
                    this.open_tab(dir, None, cx);
                } else {
                    this.navigate(dir, None, HashSet::new(), cx);
                }
            })
            .ok();
        });
    }

    /// Goes to an item the finder found at `path`, shown there as `shown`:
    /// the pane goes to the item's folder with the cursor on it, and says so
    /// when hidden files are off and the item is hidden. A folder is gone
    /// into instead, unless `show`. Says so when the item isn't there
    /// anymore. Whether it's there is looked up off the UI thread, and
    /// nothing happens if another tab is shown meanwhile.
    pub fn go_to_found(
        &mut self,
        path: PathBuf,
        shown: String,
        show: bool,
        cx: &mut Context<Self>,
    ) {
        let tab = self.shown_tab();
        let looked = cx.background_executor().spawn({
            let path = path.clone();
            async move {
                let there = path.symlink_metadata().is_ok();
                // A symlink to a folder is gone into, as the walk listed it.
                (there, path.is_dir(), spud_core::is_hidden(&path))
            }
        });
        self._travel = cx.spawn(async move |this, cx| {
            let (there, is_dir, hidden) = looked.await;
            this.update(cx, |this, cx| {
                if this.shown_tab() != tab {
                    return;
                }
                if !there {
                    this.set_note(t!("note-not-there-anymore", path = shown.as_str()), cx);
                } else if is_dir && !show {
                    this.navigate(path, None, HashSet::new(), cx);
                } else {
                    let Some(dir) = path.parent() else {
                        return;
                    };
                    let name = file_name(&path);
                    this.navigate(dir.to_path_buf(), Some(path), HashSet::new(), cx);
                    if hidden && !this.show_hidden {
                        this.set_note(t!("note-hidden", name = name), cx);
                    }
                }
            })
            .ok();
        });
    }

    /// Bookmarks the folder shown, named as its tab is, or says what it's
    /// bookmarked as already.
    fn bookmark_this_folder(
        &mut self,
        _: &BookmarkThisFolder,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let settings = Store::get(cx);
        let note = if let Some(bookmark) = settings.bookmarked(&self.dir) {
            t!("note-already-bookmarked", name = bookmark.name.as_str())
        } else {
            let name = settings.free_bookmark_name(&tab_name(&self.dir));
            let saved = Store::set_bookmark(&name, Some(&self.dir), cx);
            match (saved, crate::keys::shown(&workspace::GoToABookmark, cx)) {
                (false, _) => t!("note-bookmarked-not-saved", name = name, file = FILE),
                (true, Some(key)) => t!("note-bookmarked-key", name = name, key = key),
                (true, None) => t!("note-bookmarked", name = name),
            }
        };
        self.set_note(note, cx);
    }

    /// The folders of the shown tab's steps `way`, nearest first.
    fn steps(&self, way: Way) -> Vec<PathBuf> {
        let history = &self.tabs[self.shown].history;
        history.steps(way).map(|step| step.dir.clone()).collect()
    }

    /// Lists `dir` on a background thread, then selects the entry at
    /// `select`, or else row `row`, and marks the entries at `mark` once the
    /// listing arrives. With `up_if_gone`, a `dir` that's gone sends the pane
    /// to its nearest existing parent, or the home folder, saying so. A `dir`
    /// inside an archive that needs a password not given yet shows the folder
    /// holding that archive instead, and asks for the password, which then
    /// lists `dir` with the cursor on `select` (see [`Pane::land`]). A `dir`
    /// inside an archive that is a file shows its folder with the cursor on it.
    fn list(
        &mut self,
        dir: PathBuf,
        select: Option<PathBuf>,
        row: Option<usize>,
        mark: HashSet<PathBuf>,
        up_if_gone: bool,
        cx: &mut Context<Self>,
    ) {
        let (target, window) = (dir.clone(), self.window);
        if dir != self.dir {
            self.table
                .update(cx, |table, _| table.delegate_mut().visual = None);
        }
        self.dir = dir.clone();
        // Until the listing arrives, the tab is what it will show.
        let tab = &mut self.tabs[self.shown];
        (tab.dir, tab.select, tab.row, tab.mark) = (dir.clone(), select.clone(), row, mark.clone());
        self.find.clear();
        self.watching.send(dir.clone()).ok();
        self.table.update(cx, |t, cx| {
            t.delegate_mut().loading = true;
            cx.notify();
        });
        let (sort, show_hidden) = (self.sort(cx), self.show_hidden);
        let collation = sort::collation();
        let listing = cx.background_executor().spawn(async move {
            let result = list_dir(&dir, sort, show_hidden);
            let up = match &result {
                Err(e) if up_if_gone && gone(e) => nearest_existing_parent(&dir),
                _ => None,
            }
            .map(|up| (removed_note(&dir, &up), up));
            (result, up, space(&dir).map(|s| s.free), archive_of(&dir))
        });
        // Replacing the task drops (cancels) any listing still in flight.
        self._load = cx.spawn(async move |this, cx| {
            let (result, up, free, archive) = listing.await;
            let landing = match result.as_ref().map_err(archive::problem) {
                Err(Some(archive::Problem::NeedsPassword(locked))) => locked
                    .parent()
                    .map(|folder| (folder.to_path_buf(), locked.clone())),
                _ => None,
            };
            if let Some((folder, locked)) = landing {
                cx.update_window(window, |_, window, cx| {
                    this.update(cx, |this, cx| {
                        this.land(folder, &locked, &target, select.clone(), cx);
                        let then = Then::List {
                            place: target,
                            select,
                        };
                        this.ask_password(locked, then, window, cx);
                    })
                })
                .ok();
                return;
            }
            this.update(cx, |this, cx| {
                if let Some((note, up)) = up {
                    this.navigate(up, None, HashSet::new(), cx);
                    this.set_note(note, cx);
                    return;
                }
                // Go to goes into a path inside an archive it couldn't look up, as when a
                // password hides the archive's names, and the path may turn out to be a file.
                if archive.is_some()
                    && let Err(e) = &result
                    && e.kind() == io::ErrorKind::NotADirectory
                    && let Some(folder) = target.parent()
                {
                    this.list(folder.to_path_buf(), Some(target), None, mark, false, cx);
                    return;
                }
                (this.free, this.archive) = (free, archive);
                let in_order = this.in_order(sort, &collation, cx);
                this.show(result, in_order, select, row, mark, cx);
                if mem::take(&mut this.stale) {
                    this.refresh(cx);
                }
            })
            .ok();
        });
    }

    /// Shows `folder` with the cursor on `archive`, the archive in it whose
    /// password listing `target` needs, in `target`'s stead: the shown tab's
    /// place becomes `folder`, with no new step in its history. A step back
    /// to `folder` itself, which going back would stay put on, is taken back,
    /// leaving `target` ahead with the cursor on `select`. Each landing goes
    /// up, so one under another locked archive lands further up and never
    /// comes back down.
    fn land(
        &mut self,
        folder: PathBuf,
        archive: &Path,
        target: &Path,
        select: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let history = &mut self.tabs[self.shown].history;
        if history
            .steps(Way::Back)
            .next()
            .is_some_and(|step| step.dir == folder)
        {
            let ahead = Step {
                dir: target.to_path_buf(),
                select,
                row: None,
            };
            history.go(Way::Back, 0, ahead);
        }
        self.list(
            folder,
            Some(archive.to_path_buf()),
            None,
            HashSet::new(),
            false,
            cx,
        );
    }

    /// Shows the listing `result` as the folder's rows, or its error, with the
    /// cursor on `select`, or else on row `same_row` (the last row if there are
    /// fewer), or else on the first row; marks the entries at `mark`. Puts the
    /// rows in the pane's order unless `in_order` says they are in it already.
    fn show(
        &mut self,
        result: io::Result<Vec<Entry>>,
        in_order: bool,
        select: Option<PathBuf>,
        same_row: Option<usize>,
        mark: HashSet<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let mut entries = match result {
            Ok(entries) => {
                self.error = None;
                entries
            }
            Err(e) => {
                self.error = Some(error_text(&e).into());
                Vec::new()
            }
        };
        if !in_order {
            self.sort(cx).apply(&mut entries);
        }
        let last = entries.len().saturating_sub(1);
        let row = select
            .and_then(|p| entries.iter().position(|e| e.path == p))
            .or(same_row.map(|row| row.min(last)))
            .unwrap_or(0);
        let has_rows = !entries.is_empty();
        self.table.update(cx, |t, cx| {
            let files = t.delegate_mut();
            files.marks = Marks::new(entries.len());
            for (ix, entry) in entries.iter().enumerate() {
                if mark.contains(&entry.path) {
                    files.marks.toggle(ix);
                }
            }
            // The range's start follows its entry to its new row, or keeps its
            // row if the entry is gone.
            files.visual = files.visual.map(|row| {
                let path = files.entries.get(row).map(|e| &e.path);
                (entries.iter().position(|e| Some(&e.path) == path)).unwrap_or(row)
            });
            // A rename in progress follows its entry to its new row, or ends if it's gone.
            files.rename = files.rename.take().and_then(|(row, input)| {
                let path = &files.entries.get(row)?.path;
                Some((entries.iter().position(|e| &e.path == path)?, input))
            });
            files.entries = entries;
            files.loading = false;
            t.refresh(cx);
            if !has_rows {
                t.clear_selection(cx);
            } else if same_row != Some(row) || t.selected_row() != Some(row) {
                // Setting the row scrolls to it, so a row that stays isn't set again.
                t.set_selected_row(row, cx);
            }
        });
        cx.notify();
    }

    fn open(&mut self, _: &Open, window: &mut Window, cx: &mut Context<Self>) {
        let table = self.table.read(cx);
        let Some(entry) = table
            .selected_row()
            .and_then(|ix| table.delegate().entries.get(ix))
        else {
            return;
        };
        let path = entry.path.clone();
        if goes_in(entry) {
            self.navigate(path, None, HashSet::new(), cx);
        } else if self.archive.is_some() {
            self.open_copy(path, window, cx);
        } else {
            let opened = crate::opener::open(&path, cx);
            cx.spawn(async move |this, cx| {
                if !opened.await {
                    let note = t!("note-no-app-opened", name = file_name(&path));
                    this.update(cx, |this, cx| this.set_note(note, cx)).ok();
                }
            })
            .detach();
        }
    }

    /// Shows the first of the [`Pane::targets`] in the system's file manager;
    /// inside an archive, the archive file on disk it is in.
    fn reveal(&mut self, _: &RevealInFileManager, _: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.targets(cx).into_iter().next() else {
            return;
        };
        let path = match self.archive {
            Some(_) => archive::boundary(&path).map_or(path, |(file, _)| file),
            None => path,
        };
        crate::opener::reveal(&path, cx);
    }

    /// The paths an operation applies to: the visual range's entries in
    /// visual mode, else the marked entries, or the cursor entry when nothing
    /// is marked.
    pub fn targets(&self, cx: &App) -> Vec<PathBuf> {
        let table = self.table.read(cx);
        let files = table.delegate();
        let rows = match files.range(table.selected_row()) {
            Some(range) => range.collect(),
            None => files.marks.targets(table.selected_row()),
        };
        rows.into_iter()
            .filter_map(|ix| files.entries.get(ix))
            .map(|e| e.path.clone())
            .collect()
    }

    /// Marks or unmarks the cursor row, then moves the cursor down; in
    /// visual mode, marks the range instead (see [`Pane::mark_range`]).
    fn toggle_mark(&mut self, _: &ToggleMark, _: &mut Window, cx: &mut Context<Self>) {
        if self.mark_range(cx) {
            return;
        }
        self.table.update(cx, |t, cx| {
            let Some(row) = t.selected_row() else {
                return;
            };
            t.delegate_mut().marks.toggle(row);
            let last = t.delegate().entries.len().saturating_sub(1);
            t.set_selected_row((row + 1).min(last), cx);
            cx.notify();
        });
    }

    /// Moves the cursor to the row `to` picks from the cursor row and the last
    /// row, extending the Shift selection to it.
    fn mark_move(&mut self, to: impl FnOnce(usize, usize) -> usize, cx: &mut Context<Self>) {
        self.table.update(cx, |t, cx| {
            let Some(from) = t.selected_row() else {
                return;
            };
            let to = to(from, t.delegate().entries.len().saturating_sub(1));
            t.delegate_mut().marks.extend(from, to);
            t.set_selected_row(to, cx);
            cx.notify();
        });
    }

    fn mark_up(&mut self, _: &MarkUp, _: &mut Window, cx: &mut Context<Self>) {
        self.mark_move(|from, _| from.saturating_sub(1), cx);
    }

    fn mark_down(&mut self, _: &MarkDown, _: &mut Window, cx: &mut Context<Self>) {
        self.mark_move(|from, last| (from + 1).min(last), cx);
    }

    fn mark_to_start(&mut self, _: &MarkToStart, _: &mut Window, cx: &mut Context<Self>) {
        self.mark_move(|_, _| 0, cx);
    }

    fn mark_to_end(&mut self, _: &MarkToEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.mark_move(|_, last| last, cx);
    }

    fn update_marks(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Marks)) {
        self.table.update(cx, |t, cx| {
            change(&mut t.delegate_mut().marks);
            cx.notify();
        });
    }

    fn mark_all(&mut self, _: &MarkAll, _: &mut Window, cx: &mut Context<Self>) {
        self.update_marks(cx, |marks| marks.set_all(true));
    }

    fn invert_marks(&mut self, _: &InvertMarks, _: &mut Window, cx: &mut Context<Self>) {
        self.update_marks(cx, Marks::invert);
    }

    fn clear_marks(&mut self, _: &ClearMarks, _: &mut Window, cx: &mut Context<Self>) {
        self.find.clear();
        self.update_marks(cx, |marks| marks.set_all(false));
    }

    /// Opens the right-click menu of the marks or the cursor row under the
    /// cursor row, scrolled into view, as Shift+F10 asks. With no cursor row,
    /// or while a name is being edited, the key goes on to the folder's menu.
    fn show_row_menu(&mut self, _: &ShowContextMenu, window: &mut Window, cx: &mut Context<Self>) {
        let table = self.table.clone();
        let Some(cursor) = table.read(cx).delegate().cursor else {
            return;
        };
        let menu = PopupMenu::build(window, cx, |menu, _, cx| {
            row_menu(table.read(cx).delegate(), cursor, menu, cx)
        });
        if menu.read(cx).is_empty() {
            return;
        }
        cx.stop_propagation();
        menu.focus_handle(cx).focus(window, cx);
        let closed = cx.subscribe(&menu, |this, _, _: &DismissEvent, cx| {
            this.table.update(cx, |table, cx| {
                table.delegate_mut().key_menu = None;
                cx.notify();
            });
        });
        table.update(cx, |table, cx| {
            if !table.visible_range().rows().contains(&cursor) {
                table.scroll_to_row(cursor, cx);
            }
            table.delegate_mut().key_menu = Some((menu, closed));
            cx.notify();
        });
        cx.notify();
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.refuse_in_archive(cx) {
            return;
        }
        let paths = self.targets(cx);
        self.run_delete(paths, ops::Delete::ToTrash, false, window, cx);
    }

    fn delete_permanently(
        &mut self,
        _: &DeletePermanently,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refuse_in_archive(cx) {
            return;
        }
        let paths = self.targets(cx);
        if paths.is_empty() {
            return;
        }
        self.prompt = Some(Prompt::DeletePermanently(paths));
        self.prompt_focus.focus(window, cx);
        cx.notify();
    }

    /// Deletes `paths` off the UI thread, then reloads the folder with the
    /// cursor on the nearest entry that wasn't deleted, preferring the ones
    /// after it, and asks about deleting for good those that can't go to the
    /// Recycle Bin. With `keep_last`, Ctrl+Z still undoes what it did before.
    fn run_delete(
        &mut self,
        paths: Vec<PathBuf>,
        how: ops::Delete,
        keep_last: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() {
            return;
        }
        let next = self.nearest_survivor(&paths, cx);
        let busy = t!("note-deleting", count = paths.len());
        self.run_op(busy, Vec::new(), window, cx, move || {
            let (failed, no_bin) = match ops::delete(&paths, how) {
                Ok(()) => (None, Vec::new()),
                Err(mut e) => {
                    let no_bin = std::mem::take(&mut e.no_bin);
                    ((!e.paths.is_empty()).then_some(e), no_bin)
                }
            };
            let still_there = failed.as_ref().map_or(&[][..], |e| &e.paths[..]);
            let binned: Vec<PathBuf> = paths
                .into_iter()
                .filter(|p| !still_there.contains(p) && !no_bin.contains(p))
                .collect();
            let binned_some = !binned.is_empty();
            let what = match binned.as_slice() {
                [one] => t!("done-delete", name = file_name(one)),
                many => t!("done-delete-many", count = many.len()),
            };
            let last = match how {
                _ if keep_last => None,
                ops::Delete::Permanently => Some(Last::Permanent),
                ops::Delete::ToTrash if !binned_some => None,
                ops::Delete::ToTrash => Some(Last::Did(Done::Binned(binned), what)),
            };
            // The cursor waits on what the question is about, so Esc leaves it there.
            let select = no_bin.first().cloned().or(next);
            let prompt = (!no_bin.is_empty()).then_some(Prompt::NoBin {
                paths: no_bin,
                binned_some,
            });
            Outcome {
                select,
                error: failed.map(|e| e.to_string()),
                last,
                prompt,
                ..Outcome::default()
            }
        });
    }

    /// Runs `op` off the UI thread with `busy` in the status bar, then reloads
    /// the folder as its [`Outcome`] says and announces that the folder it
    /// ran in and `elsewhere` changed. The operation belongs to the tab shown
    /// when it started: if another tab is shown when it ends, that tab only
    /// relists when it shows the same folder, keeping its own cursor, and the
    /// operation's tab finds the cursor on its result when shown again.
    fn run_op(
        &mut self,
        busy: String,
        elsewhere: Vec<PathBuf>,
        window: &Window,
        cx: &mut Context<Self>,
        op: impl FnOnce() -> Outcome + Send + 'static,
    ) {
        self.busy = Some(busy.into());
        self.op_error = None;
        self.note = None;
        cx.notify();
        let (tab, dir) = (self.shown_tab(), self.dir.clone());
        let running = cx.background_executor().spawn(async move {
            let outcome = op();
            let hidden = outcome.select.as_deref().is_some_and(spud_core::is_hidden);
            (outcome, hidden)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (outcome, hidden) = running.await;
            this.update_in(cx, |this, window, cx| {
                this.busy = None;
                let mut changed = elsewhere;
                changed.push(dir.clone());
                if tab == this.shown_tab() {
                    // The item the cursor was meant to land on, such as a folder just made,
                    // isn't listed; the note says where it went.
                    let unlisted = (hidden && !this.show_hidden)
                        .then(|| outcome.select.as_deref().map(file_name))
                        .flatten();
                    this.navigate(this.dir.clone(), outcome.select, outcome.mark, cx);
                    if let Some(name) = unlisted {
                        this.set_note(t!("note-hidden", name = name), cx);
                    }
                } else {
                    // The tab it ran in finds the cursor on its result when shown again; a
                    // tab shown meanwhile on the same folder keeps its own cursor.
                    if let Some(tab) = this.tabs.iter_mut().find(|t| t.id == tab) {
                        (tab.select, tab.mark) = (outcome.select, outcome.mark);
                    }
                    if this.dir == dir {
                        this.refresh(cx);
                    }
                }
                this.op_error = outcome.error.map(Into::into);
                if let Some(last) = outcome.last {
                    this.jobs.update(cx, |jobs, _| jobs.remember(last));
                }
                if let Some(prompt) = outcome.prompt {
                    this.prompt = Some(prompt);
                    this.prompt_focus.focus(window, cx);
                }
                cx.emit(Changed(changed));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Sends every tab showing a folder under one of `roots` to the home
    /// folder, with no step in its history; gives where each was.
    pub fn move_off(&mut self, roots: &[PathBuf], cx: &mut Context<Self>) -> Vec<Moved> {
        let Some(home) = std::env::home_dir() else {
            return Vec::new();
        };
        let mut moved = Vec::new();
        for ix in 0..self.tabs.len() {
            let dir = self.tabs[ix].dir.clone();
            if !roots.iter().any(|root| dir.starts_with(root)) {
                continue;
            }
            let loading = self.table.read(cx).delegate().loading;
            let (select, row, mark) = if ix == self.shown && !loading {
                self.held(cx)
            } else {
                let tab = &self.tabs[ix];
                (tab.select.clone(), tab.row, tab.mark.clone())
            };
            moved.push(Moved {
                tab: self.tabs[ix].id,
                home: home.clone(),
                dir,
                select,
                row,
                mark,
            });
            if ix == self.shown {
                self.list(home.clone(), None, None, HashSet::new(), false, cx);
            } else {
                let tab = &mut self.tabs[ix];
                (tab.dir, tab.select, tab.row, tab.mark) =
                    (home.clone(), None, None, HashSet::new());
            }
        }
        cx.notify();
        moved
    }

    /// Puts each tab of `moved` still showing the home folder back where it
    /// was, if that's still there: folder, cursor and marks; a shown tab is
    /// listed there again. Whether it's there is looked up off the UI thread.
    pub fn move_back(&mut self, mut moved: Vec<Moved>, cx: &mut Context<Self>) {
        let there = cx.background_executor().spawn(async move {
            moved.retain(|was| was.dir.is_dir());
            moved
        });
        cx.spawn(async move |this, cx| {
            let there = there.await;
            this.update(cx, |this, cx| {
                for was in there {
                    let Some(ix) = this.tabs.iter().position(|t| t.id == was.tab) else {
                        continue;
                    };
                    if ix == this.shown {
                        if this.dir == was.home {
                            this.list(was.dir, was.select, was.row, was.mark, true, cx);
                        }
                    } else if this.tabs[ix].dir == was.home {
                        let tab = &mut this.tabs[ix];
                        (tab.dir, tab.select, tab.row, tab.mark) =
                            (was.dir, was.select, was.row, was.mark);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Shows `note` in the status bar until the next file operation starts.
    pub fn set_note(&mut self, note: String, cx: &mut Context<Self>) {
        self.note = Some(note.into());
        self.notes += 1;
        cx.notify();
    }

    /// Clears the status note if it still says `note`.
    pub fn take_back_note(&mut self, note: &str, cx: &mut Context<Self>) {
        if self.note.as_deref() == Some(note) {
            self.note = None;
            cx.notify();
        }
    }

    /// The entry the cursor should land on once `deleted` are gone.
    fn nearest_survivor(&self, deleted: &[PathBuf], cx: &App) -> Option<PathBuf> {
        let table = self.table.read(cx);
        let entries = &table.delegate().entries;
        let cursor = table.selected_row()?.min(entries.len());
        let deleted: HashSet<&PathBuf> = deleted.iter().collect();
        let survives = |e: &&Entry| !deleted.contains(&e.path);
        entries[cursor..]
            .iter()
            .find(survives)
            .or_else(|| entries[..cursor].iter().rev().find(survives))
            .map(|e| e.path.clone())
    }

    fn parent(&mut self, _: &Parent, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(parent) = self.dir.parent().map(Path::to_path_buf) {
            let from = self.dir.clone();
            self.navigate(parent, Some(from), HashSet::new(), cx);
        }
    }

    /// Type-to-find: typed characters build a prefix (reset after a pause)
    /// and select the first entry whose name starts with it.
    fn on_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &ev.keystroke;
        // Keys typed into a prompt or a name field aren't searches.
        if !self.focus_handle(cx).is_focused(window)
            || ks.modifiers.control
            || ks.modifiers.alt
            || ks.modifiers.platform
        {
            return;
        }
        // With the vim keys, letters are commands and digits count.
        if keys::vim(cx) {
            self.count_digit(ks, cx);
            return;
        }
        let typed = if ks.key == "space" {
            Some(" ")
        } else {
            ks.key_char
                .as_deref()
                .filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
        };
        let Some(typed) = typed else {
            return;
        };
        // Space opens the viewer, so it only counts while a name is being typed.
        if typed == " " && !self.finding() {
            return;
        }
        self.extend_find(typed, cx);
    }

    /// Whether a name is being typed to find it.
    fn finding(&self) -> bool {
        !self.find.is_empty() && self.last_key.elapsed() <= FIND_RESET
    }

    fn extend_find(&mut self, typed: &str, cx: &mut Context<Self>) {
        if self.last_key.elapsed() > FIND_RESET {
            self.find.clear();
        }
        self.last_key = Instant::now();
        self.find.push_str(typed);
        // The status line shows the typed name only until it resets.
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FIND_RESET).await;
            this.update(cx, |_, cx| cx.notify()).ok();
        })
        .detach();
        if let Some(ix) = find_prefix(&self.table.read(cx).delegate().entries, &self.find) {
            self.table.update(cx, |t, cx| t.set_selected_row(ix, cx));
        }
        cx.notify();
    }
}

impl EventEmitter<Changed> for Pane {}

impl Focusable for Pane {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.table.focus_handle(cx)
    }
}

/// Whether opening `entry` goes into it as into a folder: a folder, or an
/// archive spud can read.
fn goes_in(entry: &Entry) -> bool {
    entry.is_dir || archive::Format::of(&entry.name).is_some()
}

/// The nearest place above `dir` that still lists, or the home folder: a
/// folder on disk, an archive's top, or a folder inside an archive. May read
/// the archives on the way.
fn nearest_existing_parent(dir: &Path) -> Option<PathBuf> {
    let archive = archive::boundary(dir).map(|(file, _)| file);
    dir.ancestors()
        .skip(1)
        .find(|a| match &archive {
            Some(file) if a.starts_with(file) => {
                a == file || archive::entry(a).is_ok_and(|entry| goes_in(&entry))
            }
            _ => a.is_dir(),
        })
        .map(Path::to_path_buf)
        .or_else(std::env::home_dir)
}

/// Why the name typed in `input` can't be used, according to `check`; `None`
/// while nothing is typed.
fn problem(
    input: &Entity<InputState>,
    cx: &App,
    check: impl FnOnce(&str) -> Option<String>,
) -> Option<String> {
    let name = input.read(cx).value();
    if name.is_empty() { None } else { check(&name) }
}

/// The name typed in `input` if it isn't empty and `check` finds no problem with it.
fn usable(
    input: &Entity<InputState>,
    cx: &App,
    check: impl FnOnce(&str) -> Option<String>,
) -> Option<String> {
    let name = input.read(cx).value();
    (!name.is_empty() && check(&name).is_none()).then(|| name.to_string())
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// How messages name `paths`: the item's name, or how many there are.
pub fn what(paths: &[PathBuf]) -> String {
    match paths {
        [one] => one.file_name().map_or_else(
            || t!("pane-items", count = 1),
            |n| n.to_string_lossy().into_owned(),
        ),
        many => t!("pane-items", count = many.len()),
    }
}

/// The note saying what went from under `dir` when the pane goes up to `up`
/// for it: the archive file, when an archive `dir` was inside is no longer
/// there, or else `dir` itself, as when the archive was rewritten without it.
/// Checks the disk.
fn removed_note(dir: &Path, up: &Path) -> String {
    let gone = dir.ancestors().find(|a| a.parent() == Some(up));
    let archive = gone.filter(|gone| {
        let name = gone.file_name().unwrap_or_default().to_string_lossy();
        archive::Format::of(&name).is_some() && !gone.exists()
    });
    match archive {
        Some(archive) => t!("note-archive-removed", name = folder_name(archive)),
        None => t!("note-folder-removed", name = folder_name(dir)),
    }
}

/// The total size of `entries`, as the status line shows it, or `None` when
/// one's size isn't known (see [`Entry::size_known`]).
fn total_size<'a>(entries: impl IntoIterator<Item = &'a Entry>) -> Option<String> {
    // Saturating: sizes inside an archive are what it records, which a hostile zip64 can make
    // anything.
    let sum = entries.into_iter().try_fold(0, |sum: u64, e| {
        e.size_known.then(|| sum.saturating_add(e.size))
    })?;
    Some(format_size(sum))
}

/// How messages name the folder at `path`: its name, or the whole path for a drive's root.
pub fn folder_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// `sources` grouped by the folder each is in, in the order first met;
/// paths without a parent or a name are left out.
fn by_folder(sources: Vec<PathBuf>) -> Vec<(PathBuf, Vec<PathBuf>)> {
    let mut groups: Vec<(PathBuf, Vec<PathBuf>)> = Vec::new();
    for source in sources {
        let (Some(from), Some(_)) = (source.parent(), source.file_name()) else {
            continue;
        };
        match groups.iter_mut().find(|(f, _)| f == from) {
            Some((_, group)) => group.push(source),
            None => groups.push((from.to_path_buf(), vec![source])),
        }
    }
    groups
}

/// Whether `a` and `b` name one folder, however they're spelled.
fn same_folder(a: &Path, b: &Path) -> bool {
    a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

/// Whether listing a folder failed because it's no longer there: removed,
/// moved away, or on a drive that's gone.
fn gone(e: &io::Error) -> bool {
    // ERROR_INVALID_DRIVE and ERROR_NOT_READY: the drive letter is gone, or the drive holds no disk.
    e.kind() == io::ErrorKind::NotFound
        || cfg!(windows) && matches!(e.raw_os_error(), Some(15 | 21))
}

#[cfg(test)]
mod tests;
