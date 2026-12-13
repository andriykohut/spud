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

pub(crate) mod vim;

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
        RevealInFileManager
    ]
);

/// The commands that would change the folder they run in, or that copy out
/// of it. Inside an archive the menus grey them out and the palette draws
/// them quiet; run anyway, by their keys or from the palette, they only say
/// why in the note (see [`Pane::refuse_in_archive`]).
pub const CHANGES: &[&dyn Action] = &[
    &Delete,
    &DeletePermanently,
    &Rename,
    &NewFolder,
    &workspace::MoveTo,
    &workspace::CutFiles,
    &workspace::PasteFiles,
    #[cfg(target_os = "macos")]
    &workspace::MoveHere,
    // Copying out of an archive takes extracting, which spud can't do yet; dragging out is refused
    // for the same reason (see `Files::dragged`).
    &workspace::CopyTo,
    &workspace::CopyFiles,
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
/// The path bar while a path is being typed in it.
pub(crate) const PATH_BAR: &str = "PathBar";
/// How many of the folders a typed path could be heading for are listed under it.
const SUGGESTIONS: usize = 8;
/// The size of the path bar's text, at the default text size.
const PATH_TEXT: f32 = 12.;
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
        keys::guard(secondary!("j"), FIELD),
        keys::guard(workspace::COPY_PATHS, FIELD),
        // Bound after Tab's guard above so that, matching at the same depth, these win.
        KeyBinding::new("tab", NextClash, Some("TransferBar > NameField")),
        KeyBinding::new("shift-tab", PreviousClash, Some("TransferBar > NameField")),
        KeyBinding::new("tab", FillIn, Some("PathBar > NameField")),
    ]);
    // Tab keys act on the file list only; in a name field they stop there.
    bind_tab_key(secondary!("t"), NewTab, cx);
    bind_tab_key(secondary!("enter"), OpenInNewTab, cx);
    bind_tab_key(secondary!("w"), CloseTab, cx);
    bind_tab_key("ctrl-tab", NextTab, cx);
    bind_tab_key("ctrl-shift-tab", PreviousTab, cx);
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

struct Files {
    entries: Vec<Entry>,
    marks: Marks,
    loading: bool,
    /// Row and position of a left-button press that may turn into a drag out of the window.
    press: Option<(usize, Point<Pixels>)>,
    /// The row being renamed and the field holding its new name.
    rename: Option<(usize, Entity<InputState>)>,
    /// Items cut to the clipboard, shown dimmed.
    cut: HashSet<PathBuf>,
    /// The cursor's row, whether the pane has the focus, and the width left
    /// for names: what the pane knows and the rows are drawn from.
    cursor: Option<usize>,
    active: bool,
    /// Whether the folder is inside an archive, which nothing changes or
    /// drags out of.
    in_archive: bool,
    /// Whether each name has its kind's icon before it, and is drawn in its
    /// kind's colour, as the settings say.
    icons: bool,
    colours: bool,
    name_width: Pixels,
    /// The widths of the Size and Modified columns, measured in the fonts the window draws.
    size_width: Pixels,
    modified_width: Pixels,
    /// How many columns there's room for, from the left: Name, Size, Modified.
    columns: usize,
    /// How much bigger than at the default text size the columns are drawn.
    scale: f32,
    /// How wide the vim keys' gutter of row numbers is; `None` with the
    /// default keys, which draw a dot on marked rows in its place.
    gutter: Option<Pixels>,
    /// The order `entries` are in.
    sort: Sort,
    /// The folder row lit as where files dragged over the pane would go.
    drop_row: Option<usize>,
    /// Where visual mode started its range, which runs from here to the
    /// cursor; `None` outside visual mode.
    visual: Option<usize>,
    /// The text the `/` line looks for, whose match the cursor row lights.
    found: Option<String>,
    /// The pane, told when a header is clicked, when files are dragged over
    /// a folder row, and when a drag out of the window fails.
    pane: WeakEntity<Pane>,
    /// The table's own focus, where the right-click menu's commands run.
    focus: Option<FocusHandle>,
    /// The row menu Shift+F10 opened, drawn under the cursor row, and what
    /// forgets it as it closes.
    key_menu: Option<(Entity<PopupMenu>, Subscription)>,
}

/// The rows' height, at the default text size.
const ROW_HEIGHT: f32 = 22.;

impl Files {
    /// The rows of the visual range when the cursor is on `cursor`, in
    /// order; `None` outside visual mode or with no rows. A range whose
    /// start is past the listing's end, after a refresh dropped rows, starts
    /// at the last row.
    fn range(&self, cursor: Option<usize>) -> Option<RangeInclusive<usize>> {
        let last = self.entries.len().checked_sub(1)?;
        let (start, cursor) = (self.visual?.min(last), cursor?.min(last));
        Some(start.min(cursor)..=start.max(cursor))
    }
}

impl TableDelegate for Files {
    fn columns_count(&self, _: &App) -> usize {
        self.columns
    }

    fn rows_count(&self, _: &App) -> usize {
        self.entries.len()
    }

    fn column(&self, col_ix: usize, _: &App) -> Column {
        let edges = |left: f32, right: f32| Edges {
            left: px(left) * self.scale,
            right: px(right) * self.scale,
            ..Default::default()
        };
        let column = match col_ix {
            0 => {
                let mut paddings = edges(14., 8.);
                paddings.left += self.gutter.unwrap_or_default();
                Column::new("name", t!("pane-column-name").to_uppercase())
                    .width(self.name_width)
                    .paddings(paddings)
            }
            1 => Column::new("size", t!("pane-column-size").to_uppercase())
                .width(self.size_width)
                .paddings(edges(0., 8.))
                .text_right(),
            _ => Column::new("modified", t!("pane-column-modified").to_uppercase())
                .width(self.modified_width)
                .paddings(edges(6., 14.))
                .text_right(),
        };
        column.resizable(false).movable(false)
    }

    fn render_th(
        &mut self,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let tones = ink::tones(cx);
        // What the header is called, and each way round as its accessible name says it.
        let (by, name, ways) = match col_ix {
            0 => (
                SortBy::Name,
                "pane-column-name",
                ["pane-sort-a-to-z", "pane-sort-z-to-a"],
            ),
            1 => (
                SortBy::Size,
                "pane-column-size",
                ["pane-sort-smallest-first", "pane-sort-largest-first"],
            ),
            _ => (
                SortBy::Modified,
                "pane-column-modified",
                ["pane-sort-oldest-first", "pane-sort-newest-first"],
            ),
        };
        let sorted = self.sort.by == by;
        let (name, way) = (t!(name), t!(ways[usize::from(self.sort.descending)]));
        let arrow = || {
            div()
                .text_size(ink::scaled(ARROW_TEXT))
                .child(if self.sort.descending { "▼" } else { "▲" })
        };
        let pane = self.pane.clone();
        h_flex()
            .id(("sort-by", col_ix))
            .aria_label(if sorted {
                format!("{name}, {way}")
            } else {
                name
            })
            .test_support()
            .w_full()
            .gap_1()
            .when(col_ix > 0, |th| th.justify_end())
            .text_size(ink::scaled(HEADER_TEXT))
            .when(sorted, |th| {
                th.text_color(rgb(if self.active {
                    tones.bright
                } else {
                    tones.folder_inactive
                }))
            })
            .cursor_pointer()
            .on_click(cx.listener(move |_, _, _, cx| {
                // The pane re-sorts through this table, so it waits until the click is handled.
                let pane = pane.clone();
                cx.defer(move |cx| {
                    pane.update(cx, |pane, cx| {
                        let sort = pane.sort(cx).pick(by);
                        pane.set_sort(sort, cx);
                    })
                    .ok();
                });
            }))
            // The arrow goes on the label's inner side, keeping the right-aligned labels flush
            // with the numbers under them.
            .when(sorted && col_ix > 0, |th| th.child(arrow()))
            .child(self.column(col_ix, cx).name)
            .when(sorted && col_ix == 0, |th| th.child(arrow()))
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let tones = ink::tones(cx);
        h_flex()
            .size_full()
            .justify_center()
            .text_color(rgb(tones.faint))
            .child(t!("pane-empty-folder"))
    }

    /// The right-click menu for a row: [`row_menu`]. The folder's menu, past
    /// the last row, is [`folder_menu`].
    fn context_menu(
        &mut self,
        _: usize,
        menu: PopupMenu,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> PopupMenu {
        // The table outlines the right-clicked row until this is cleared, over the cursor row that
        // already shows it; the menu is built once, as it opens, so it no longer needs the row.
        let table = cx.entity();
        cx.defer(move |cx| table.update(cx, |table, cx| table.set_right_clicked_row(None, cx)));
        row_menu(self, menu, cx)
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let tones = ink::tones(cx);
        let e = &self.entries[row_ix];
        let theme = cx.theme();
        let lit = self.active && self.cursor == Some(row_ix);
        if col_ix > 0 {
            let text = match col_ix {
                1 if e.is_dir => String::new(),
                1 if !e.size_known => String::new(),
                // The column's header says it's a size, so plain bytes go without a unit.
                1 if e.size < 1024 => e.size.to_string(),
                1 => format_size(e.size),
                _ => e.modified.map(format_modified).unwrap_or_default(),
            };
            // A size's unit and a date's time of day step back from the figures before them.
            let after = match col_ix {
                1 => text.rfind(char::is_alphabetic),
                _ => text.find(' '),
            };
            let fainter = after.map(|at| {
                let faint = HighlightStyle {
                    color: Some(
                        rgb(match (lit, self.active) {
                            (true, _) => tones.file,
                            (_, true) => tones.faint,
                            (_, false) => tones.separator,
                        })
                        .into(),
                    ),
                    ..Default::default()
                };
                (at..text.len(), faint)
            });
            return div()
                .id((if col_ix == 1 { "size" } else { "modified" }, row_ix))
                .aria_label(text.clone())
                .test_support()
                .font_family(theme.mono_font_family.clone())
                .text_size(theme.mono_font_size)
                .text_color(match (lit, self.active) {
                    (true, _) => rgb(tones.bright).into(),
                    (_, true) => theme.muted_foreground,
                    (_, false) => rgb(tones.quiet).into(),
                })
                .child(StyledText::new(text).with_highlights(fainter))
                .into_any_element();
        }
        let kind = Kind::of(&e.name, e.is_dir);
        let (icon, kind_name, tint) = kind_look(kind, cx);
        // The kind's colour as this row draws it; a pane without the focus draws it dimmer.
        let dimmed = |tint: Hsla| if self.active { tint } else { tint.opacity(0.5) };
        let coloured = tint.filter(|_| self.colours);
        let icon_color = match (lit, e.hidden, tint) {
            (true, ..) => rgb(tones.bright).into(),
            (_, true, _) => rgb(tones.quiet).into(),
            (_, _, Some(tint)) => dimmed(tint),
            (_, _, None) if self.active => rgb(tones.file_inactive).into(),
            (_, _, None) => rgb(tones.quiet).into(),
        };
        let icon = self.icons.then(|| {
            div()
                .id(("icon", row_ix))
                .aria_label(t!(kind_name))
                .test_support()
                .flex_none()
                .mr(ink::scaled(7.))
                .child(
                    Icon::default()
                        .data(icon)
                        .size(ink::scaled(13.))
                        .text_color(icon_color),
                )
        });
        if let Some((row, input)) = &self.rename
            && *row == row_ix
        {
            let problem = problem(input, cx, |name| ops::rename_problem(&e.path, name));
            return h_flex()
                .w_full()
                .children(icon)
                .child(name_field(input, problem.map(Message::Problem), cx))
                .into_any_element();
        }
        let color = if self.marks.is_marked(row_ix) {
            theme.yellow
        } else {
            match (lit, self.active, e.is_dir) {
                (true, ..) => rgb(tones.bright).into(),
                _ if e.hidden => rgb(tones.quiet).into(),
                _ if coloured.is_some() => coloured.map(dimmed).unwrap_or_default(),
                (_, true, true) => theme.foreground,
                (_, true, false) => rgb(tones.file).into(),
                (_, false, true) => rgb(tones.folder_inactive).into(),
                (_, false, false) => rgb(tones.file_inactive).into(),
            }
        };
        // A name too long for its column ends in "…", a folder's in "…/". The
        // slash is part of the text: drawn after it, it would sit past the room
        // a cut name leaves unused. It draws fainter than the name, and so does
        // a file's extension.
        let slash = if e.is_dir {
            let faint = match coloured {
                Some(_) if !lit => HighlightStyle {
                    fade_out: Some(0.55),
                    ..Default::default()
                },
                _ => HighlightStyle {
                    color: Some(rgb(tones.faint).into()),
                    ..Default::default()
                },
            };
            Some((e.name.len()..e.name.len() + 1, faint))
        } else {
            let faded = HighlightStyle {
                fade_out: Some(0.45),
                ..Default::default()
            };
            extension_start(&e.name)
                .filter(|_| !e.hidden)
                .map(|at| (at..e.name.len(), faded))
        };
        let found = (self.found.as_deref())
            .filter(|_| self.cursor == Some(row_ix))
            .and_then(|typed| vim::match_range(&e.name, typed))
            .map(|range| {
                let lit = HighlightStyle {
                    color: Some(theme.background),
                    background_color: Some(theme.blue),
                    ..Default::default()
                };
                (range, lit)
            });
        let highlights = vim::with_match(slash, found);
        let text = if e.is_dir {
            format!("{}/", e.name)
        } else {
            e.name.clone()
        };
        let name = h_flex()
            .w_full()
            .min_w_0()
            .text_color(color)
            .children(icon)
            .child(
                div()
                    .id(("name", row_ix))
                    .test_support()
                    .min_w_0()
                    .truncate()
                    .when(e.is_dir, |name| {
                        name.text_overflow(TextOverflow::Truncate("…/".into()))
                    })
                    .child(StyledText::new(text).with_highlights(highlights)),
            )
            .when(e.is_dir, |name| name.font_weight(FontWeight::MEDIUM));
        // A hidden item's name draws quiet and a cut row dimmed; the labels say why.
        let name = if e.hidden {
            div()
                .id(("hidden", row_ix))
                .aria_label(t!("pane-hidden", name = e.name.as_str()))
                .test_support()
                .child(name)
                .into_any_element()
        } else {
            name.into_any_element()
        };
        if self.cut.contains(&e.path) {
            return div()
                .id(("cut", row_ix))
                .aria_label(t!("pane-cut", name = e.name.as_str()))
                .test_support()
                .child(name)
                .into_any_element();
        }
        name
    }

    fn render_tr(
        &mut self,
        row_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        let tones = ink::tones(cx);
        let theme = cx.theme();
        let (fill, tick) = if self.active {
            (tones.cursor, theme.blue)
        } else {
            (tones.cursor_inactive, rgb(tones.tick_inactive).into())
        };
        let marked = theme.yellow;
        let accent = theme.blue;
        let renaming = self.rename.as_ref().is_some_and(|(row, _)| *row == row_ix);
        let pane = self.pane.clone();
        let row = div()
            .id(("row", row_ix))
            .on_mouse_down(MouseButton::Middle, move |_, _, cx| {
                pane.update(cx, |pane, cx| pane.open_in_new_tab_at(row_ix, cx))
                    .ok();
            })
            .relative()
            .when(
                self.entries
                    .get(row_ix)
                    .is_some_and(|e| self.cut.contains(&e.path)),
                |row| row.opacity(0.5),
            )
            .when(self.cursor == Some(row_ix), |row| {
                row.children(self.key_menu.as_ref().map(|(menu, _)| {
                    div().absolute().left_0().bottom_0().child(
                        deferred(
                            anchored()
                                .snap_to_window_with_margin(px(8.))
                                .child(menu.clone()),
                        )
                        .with_priority(1),
                    )
                }))
                .child(div().absolute().inset_0().bg(rgb(fill)))
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top(ink::scaled(3.))
                        .bottom(ink::scaled(3.))
                        .w(ink::scaled(2.))
                        .rounded(ink::scaled(1.))
                        .bg(tick),
                )
            })
            .when_some(self.gutter.zip(self.cursor), |row, (gutter, cursor)| {
                // The cursor row shows its place, counted from 1; the others
                // how far they are from it, as vim's relative numbers do.
                let (number, color) = match row_ix.abs_diff(cursor) {
                    0 if self.active => (row_ix + 1, theme.blue),
                    0 => (row_ix + 1, rgb(tones.quiet).into()),
                    away => (away, rgb(tones.faint).into()),
                };
                row.child(
                    div()
                        .id(("number", row_ix))
                        .aria_label(number.to_string())
                        .test_support()
                        .absolute()
                        .left(px(6.) * self.scale)
                        .top_0()
                        .bottom_0()
                        .w(gutter)
                        .flex()
                        .items_center()
                        .justify_end()
                        .font_family(theme.mono_font_family.clone())
                        .text_size(theme.mono_font_size)
                        .text_color(color)
                        .child(number.to_string()),
                )
            })
            .when(
                self.range(self.cursor)
                    .is_some_and(|range| range.contains(&row_ix)),
                |row| {
                    row.child(
                        div()
                            .id(("in-range", row_ix))
                            .test_support()
                            .absolute()
                            .inset_0()
                            .bg(marked.opacity(0.12)),
                    )
                },
            )
            .when(
                self.marks.is_marked(row_ix) && self.gutter.is_none(),
                |row| {
                    row.child(
                        div()
                            .id(("mark-dot", row_ix))
                            .test_support()
                            .absolute()
                            .left(ink::scaled(6.))
                            .top(ink::scaled(9.))
                            .size(ink::scaled(4.))
                            .rounded_full()
                            .bg(marked),
                    )
                },
            )
            .when(self.drop_row == Some(row_ix), |row| {
                row.child(
                    div()
                        .id(("drop-row", row_ix))
                        .test_support()
                        .absolute()
                        .inset_0()
                        .bg(accent.opacity(0.14)),
                )
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top(ink::scaled(3.))
                        .bottom(ink::scaled(3.))
                        .w(ink::scaled(2.))
                        .rounded(ink::scaled(1.))
                        .bg(accent),
                )
            });
        // Clicks and drags in the rename field edit the name, not the marks.
        if renaming {
            return row;
        }
        // The pane decides whether the row is a folder's that takes the files (see
        // `Pane::drop_target`).
        let row = row.on_drag_move(cx.listener(claim_drop::<ExternalPaths>(row_ix)));
        #[cfg(not(windows))]
        let row = row.on_drag_move(cx.listener(claim_drop::<DraggedRows>(row_ix)));
        let row = row
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |table, _, window, cx| {
                    // As in Explorer and Finder: a right-click on an unmarked row leaves only that
                    // row chosen, and on a marked one the menu acts on all the marks.
                    let files = table.delegate_mut();
                    files.visual = None;
                    if !files.marks.is_marked(row_ix) {
                        files.marks.set_all(false);
                    }
                    table.set_selected_row(row_ix, cx);
                    // Selecting forgets the right-clicked row, which the menu is built for.
                    table.set_right_clicked_row(Some(row_ix), cx);
                    table.focus_handle(cx).focus(window, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |table, ev: &MouseDownEvent, _, cx| {
                    // The table moves the cursor on mouse up, so here it is still the Shift+click anchor.
                    let anchor = table.selected_row().unwrap_or(row_ix);
                    let files = table.delegate_mut();
                    files.press = Some((row_ix, ev.position));
                    files.visual = None;
                    if ev.modifiers.secondary(cx) {
                        files.marks.toggle(row_ix);
                    } else if ev.modifiers.shift {
                        files
                            .marks
                            .set_range(anchor.min(row_ix)..=anchor.max(row_ix), true);
                    } else if !files.marks.is_marked(row_ix) {
                        files.marks.set_all(false);
                    }
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|table, ev: &MouseUpEvent, _, cx| {
                    // A plain click on a marked row keeps the marks until release, so they can be
                    // dragged; released without dragging, it leaves only the cursor row, as in Explorer.
                    let files = table.delegate_mut();
                    if files.press.take().is_some()
                        && !ev.modifiers.secondary(cx)
                        && !ev.modifiers.shift
                    {
                        files.marks.set_all(false);
                        cx.notify();
                    }
                }),
            );
        #[cfg(windows)]
        let row = row.on_mouse_move(cx.listener(|table, ev: &MouseMoveEvent, window, cx| {
            let Some((row, start)) = table.delegate().press else {
                return;
            };
            if ev.pressed_button != Some(MouseButton::Left) {
                table.delegate_mut().press = None;
                return;
            }
            let moved = ev.position - start;
            if moved.x.abs() + moved.y.abs() < px(DRAG_THRESHOLD) {
                return;
            }
            table.delegate_mut().press = None;
            let paths: Vec<PathBuf> = table
                .delegate()
                .dragged(row)
                .map(|e| e.path.clone())
                .collect();
            if paths.is_empty() {
                return;
            }
            let pane = table.delegate().pane.clone();
            start_drag_out(paths, pane, window, cx);
        }));
        // Elsewhere GPUI runs the drag and hands the files to macOS or Wayland once it leaves the
        // window; on X11 the pane takes it from there (see `Pane::drag_out_of_window`).
        #[cfg(not(windows))]
        let row = row.when(!self.in_archive, |row| {
            row.on_drag(
                DraggedRows {
                    table: cx.entity().downgrade(),
                    row: row_ix,
                },
                |dragged, offset, _, cx| {
                    let label =
                        dragged
                            .table
                            .upgrade()
                            .map_or_else(SharedString::default, |table| {
                                let files = table.read(cx).delegate();
                                match files.dragged(dragged.row).collect::<Vec<_>>().as_slice() {
                                    [one] => one.name.clone().into(),
                                    many => t!("pane-items", count = many.len()).into(),
                                }
                            });
                    // Once dragging, releasing the button leaves the marks as they were.
                    let _ = dragged
                        .table
                        .update(cx, |table, _| table.delegate_mut().press = None);
                    cx.new(|_| DragLabel { label, offset })
                },
            )
            .external_drag_payload(|dragged: &DraggedRows, _, cx| {
                let table = dragged.table.upgrade()?;
                let files = table.read(cx).delegate();
                let paths = files
                    .dragged(dragged.row)
                    .map(|e| (e.path.clone(), e.is_dir));
                Some(ExternalDragPayload::Files(FileDragPaths::new(paths)))
            })
        });
        row
    }

    fn loading(&self, _: &App) -> bool {
        self.loading
    }
}

/// The right-click menu for the rows of `files`, whose commands act on the
/// marks or the cursor row as their keys do: empty (so not shown) while a name
/// is being edited, when a right-click in the name field gets the field's own.
/// Inside an archive the [`CHANGES`] are greyed out.
fn row_menu(files: &Files, menu: PopupMenu, cx: &App) -> PopupMenu {
    let (Some(focus), None) = (&files.focus, &files.rename) else {
        return menu;
    };
    let archive = files.in_archive;
    menu.action_context(focus.clone())
        .menu(t!("cmd-open"), Box::new(Open))
        .when(Store::get(cx).switch(&TABS), |menu| {
            menu.menu(t!("cmd-open-in-a-new-tab"), Box::new(OpenInNewTab))
        })
        .menu(t!("cmd-open-with"), Box::new(workspace::OpenWith))
        .menu(t!("cmd-quick-preview"), Box::new(workspace::QuickView))
        .menu(
            t!("cmd-reveal-in-file-manager"),
            Box::new(RevealInFileManager),
        )
        .separator()
        .menu_with_disabled(
            t!("cmd-copy-to-the-other-pane"),
            Box::new(workspace::CopyTo),
            archive,
        )
        .menu_with_disabled(
            t!("cmd-move-to-the-other-pane"),
            Box::new(workspace::MoveTo),
            archive,
        )
        .separator()
        .menu_with_disabled(t!("cmd-copy"), Box::new(workspace::CopyFiles), archive)
        .menu_with_disabled(t!("cmd-cut"), Box::new(workspace::CutFiles), archive)
        .menu_with_disabled(t!("cmd-paste"), Box::new(workspace::PasteFiles), archive)
        .menu(t!("cmd-copy-full-paths"), Box::new(workspace::CopyPaths))
        .separator()
        .menu_with_disabled(t!("cmd-rename"), Box::new(Rename), archive)
        .menu_with_disabled(t!("cmd-delete"), Box::new(Delete), archive)
        .item(
            PopupMenuItem::new(t!("cmd-delete-permanently"))
                .action(Box::new(DeletePermanently))
                .danger()
                .disabled(archive),
        )
}

/// The right-click menu for the folder `files` shows, past its last row: empty
/// (so not shown) while a name is being edited. Inside an archive the
/// [`CHANGES`] are greyed out.
fn folder_menu(files: &Files, menu: PopupMenu) -> PopupMenu {
    let (Some(focus), None) = (&files.focus, &files.rename) else {
        return menu;
    };
    let archive = files.in_archive;
    menu.action_context(focus.clone())
        .menu_with_disabled(t!("cmd-new-folder"), Box::new(NewFolder), archive)
        .menu_with_disabled(t!("cmd-paste"), Box::new(workspace::PasteFiles), archive)
        .separator()
        .menu(t!("cmd-show-or-hide-hidden-files"), Box::new(ToggleHidden))
        .menu(t!("cmd-refresh"), Box::new(Refresh))
}

/// A kind's icon as an SVG, what the icon is called for those who can't see
/// it, and the kind's colour if it has one.
fn kind_look(kind: Kind, cx: &App) -> (&'static [u8], &'static str, Option<Hsla>) {
    let tones = ink::tones(cx);
    macro_rules! icon {
        ($name:literal) => {
            include_bytes!(concat!("../icons/kinds/", $name, ".svg")).as_slice()
        };
    }
    let tint = |color: u32| Some(rgb(color).into());
    match kind {
        Kind::Folder => (icon!("folder"), "kind-folder", Some(cx.theme().blue)),
        Kind::Code => (icon!("file-code"), "kind-code", tint(tones.code)),
        Kind::Document => (icon!("file-text"), "kind-document", None),
        Kind::Picture => (icon!("image"), "kind-picture", tint(tones.picture)),
        Kind::Video => (icon!("film"), "kind-video", tint(tones.media)),
        Kind::Audio => (icon!("music"), "kind-audio", tint(tones.media)),
        Kind::Archive => (icon!("package"), "kind-archive", tint(tones.archive)),
        Kind::Other => (icon!("file"), "kind-file", None),
    }
}

impl Files {
    /// The items a drag from `row` takes: the marked ones when `row` is
    /// marked, or else `row` alone; none inside an archive.
    fn dragged(&self, row: usize) -> impl Iterator<Item = &Entry> {
        let marked = self.marks.is_marked(row);
        let rows: Vec<usize> = if self.in_archive {
            Vec::new()
        } else if marked {
            self.marks.marked().collect()
        } else {
            vec![row]
        };
        rows.into_iter().filter_map(|ix| self.entries.get(ix))
    }
}

/// Rows being dragged out of a file list, by the row the drag started on.
#[cfg(not(windows))]
pub(crate) struct DraggedRows {
    table: WeakEntity<TableState<Files>>,
    row: usize,
}

#[cfg(not(windows))]
impl DraggedRows {
    /// The items being dragged; none once their list is gone.
    fn paths(&self, cx: &App) -> Vec<PathBuf> {
        self.table.upgrade().map_or_else(Vec::new, |table| {
            let files = table.read(cx).delegate();
            files.dragged(self.row).map(|e| e.path.clone()).collect()
        })
    }
}

/// An element over all of `pane` that hands it files let go of over it.
///
/// GPUI's own `on_drop` takes only drops on an element it counts as hovered,
/// and after a key press it counts none hovered until the mouse moves; a drag
/// from another app doesn't count as moving it. So a drop right after typing
/// would be lost.
fn drop_catcher(pane: WeakEntity<Pane>) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            window.on_mouse_event(move |ev: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Bubble
                    && cx.has_active_drag()
                    && bounds.contains(&ev.position)
                {
                    let _ = pane.update(cx, Pane::take_drop);
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

/// What row `row` does as files dragged over the pane, as a drag of `T`,
/// move: tells the pane they're on it while the pointer is.
fn claim_drop<T: 'static>(
    row: usize,
) -> impl Fn(&mut TableState<Files>, &DragMoveEvent<T>, &mut Window, &mut Context<TableState<Files>>)
+ 'static {
    move |table, ev, _, cx| {
        if ev.bounds.contains(&ev.event.position) {
            let pane = table.delegate().pane.clone();
            let _ = pane.update(cx, |pane, cx| pane.drag_over_row(row, cx));
        }
    }
}

/// What a drag out of a file list shows at the pointer while inside the
/// window: the file's name, or how many items go.
#[cfg(not(windows))]
struct DragLabel {
    label: SharedString,
    /// Where the pointer was within the row when the drag started.
    offset: Point<Pixels>,
}

#[cfg(not(windows))]
impl Render for DragLabel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        // GPUI draws the view where the row was, as grabbed; the padding puts the label just
        // below and right of the pointer.
        div()
            .pl(self.offset.x + px(12.))
            .pt(self.offset.y + px(12.))
            .child(
                div()
                    .id("drag-label")
                    .aria_label(self.label.clone())
                    .test_support()
                    .px_2()
                    .py_0p5()
                    .rounded_md()
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.secondary)
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(self.label.clone()),
            )
    }
}

/// Drags `paths` out of the window, showing in `pane`'s note why if it fails.
#[cfg(windows)]
fn start_drag_out(
    paths: Vec<PathBuf>,
    pane: WeakEntity<Pane>,
    window: &mut Window,
    cx: &mut Context<TableState<Files>>,
) {
    let Ok(raw) = window.window_handle().map(|h| h.as_raw()) else {
        return;
    };
    // The drag blocks in a modal loop, so it starts from a task that runs
    // after GPUI's mouse dispatch returns rather than nested inside it (see zed#66635).
    cx.spawn(async move |_, cx| {
        if let Err(e) = spud_platform::drag_files_out(raw, paths) {
            pane.update(cx, |pane, cx| pane.set_note(drag_failed(e), cx))
                .ok();
        }
    })
    .detach();
}

/// The note shown when a drag out of the window fails.
#[cfg(any(windows, target_os = "linux"))]
fn drag_failed(e: impl std::fmt::Display) -> String {
    t!("note-drag-failed", error = e.to_string())
}

/// A question in the bar at the bottom of the pane, answered with Enter or Esc.
enum Prompt {
    DeletePermanently(Vec<PathBuf>),
    /// Deleting for good the items a delete couldn't send to the Recycle
    /// Bin; `binned_some` when it sent others there, which Ctrl+Z keeps undoing.
    NoBin {
        paths: Vec<PathBuf>,
        binned_some: bool,
    },
}

/// What the text field in the bar at the bottom of the pane is for.
enum Bar {
    NewFolder,
    /// Copying or moving `sources` to the path typed, settling items already
    /// there by `on_clash`.
    Transfer {
        how: Transfer,
        sources: Vec<PathBuf>,
        on_clash: Clash,
    },
    /// Asking the password of `archive`, an archive as shown, to do `then`
    /// with; `wrong` once a password tried wasn't it.
    Password {
        archive: PathBuf,
        then: Then,
        wrong: bool,
    },
}

/// What the password bar does once it's given the right password.
pub(crate) enum Then {
    /// Lists the place, which runs through the archive.
    List(PathBuf),
    /// Opens the file inside the archive in its app.
    Open(PathBuf),
    /// Opens the items inside the archive in the app `choice` stands for, as
    /// [`workspace::open_in`] does.
    OpenWith {
        paths: Vec<PathBuf>,
        choice: crate::open_with::Choice,
    },
    /// Previews the cursor's item.
    Preview,
}

/// The path bar's text field while a path is being typed to go to.
struct GoTo {
    input: Entity<InputState>,
    /// The folders the text typed could be heading for; none until something is typed.
    suggestions: Vec<String>,
    /// The suggestion Up and Down picked.
    picked: Option<usize>,
    /// Whether the path typed leads nowhere.
    missing: bool,
    _lookup: Task<()>,
}

/// Files being dragged over a pane.
struct Dropping {
    paths: Vec<PathBuf>,
    /// The row under the pointer.
    row: Option<usize>,
}

/// Where files dragged over a pane would go.
struct DropTarget {
    folder: PathBuf,
    /// The folder's row, when they'd go into a listed folder rather than the one shown.
    row: Option<usize>,
    /// The ones that would be copied: those not in `folder` already.
    going: Vec<PathBuf>,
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

/// One of a pane's folders. The shown tab's folder, order, cursor and marks
/// live in the pane itself while it's shown; the others wait here.
struct Tab {
    /// Tells tabs apart for the session, since two tabs can show one folder.
    id: u64,
    dir: PathBuf,
    sort: Sort,
    /// The cursor's item, and its row for when that item is gone.
    select: Option<PathBuf>,
    row: Option<usize>,
    mark: HashSet<PathBuf>,
    history: History,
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

    /// The innermost archive the shown place is inside, as spud shows it
    /// (`D:\dl\outer.zip\inner.zip` for `D:\dl\outer.zip\inner.zip\docs`), or
    /// the outermost when an archive on the way can't be read, as of the last
    /// listing; `None` outside archives.
    pub fn archive(&self) -> Option<&Path> {
        self.archive.as_deref()
    }

    /// Where the open password bar leads once given the password: the place
    /// it lists, the file it opens, the first of the items it opens in
    /// another app, or for a preview the archive; `None` while it isn't open.
    pub(crate) fn password_place(&self) -> Option<&Path> {
        match &self.bar {
            Some((Bar::Password { archive, then, .. }, _)) => Some(match then {
                Then::List(path) | Then::Open(path) => path,
                Then::OpenWith { paths, .. } => paths.first()?,
                Then::Preview => archive,
            }),
            _ => None,
        }
    }

    /// Where a job started from this pane now would come from: the pane and
    /// its shown tab.
    pub fn origin(&self, cx: &Context<Self>) -> Origin {
        Origin {
            pane: cx.weak_entity(),
            tab: self.shown_tab(),
        }
    }

    /// The shown tab, by the id that tells it apart for the session.
    pub fn shown_tab(&self) -> u64 {
        self.tabs[self.shown].id
    }

    /// How many tabs the pane has.
    pub fn tab_count(&self) -> usize {
        self.tabs.len()
    }

    /// Draws the tab row or not, as `on` says.
    pub fn set_tab_row(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.tab_row != on {
            self.tab_row = on;
            cx.notify();
        }
    }

    /// Copies the shown folder's order, cursor and marks into its tab. While
    /// a listing is on its way the rows on screen aren't the ones coming, so
    /// the tab keeps the cursor and marks that listing was started with.
    fn save_shown(&mut self, cx: &App) {
        let sort = self.sort(cx);
        let loading = self.table.read(cx).delegate().loading;
        let held = (!loading).then(|| self.held(cx));
        let tab = &mut self.tabs[self.shown];
        tab.sort = sort;
        if let Some((select, row, mark)) = held {
            (tab.select, tab.row, tab.mark) = (select, row, mark);
        }
    }

    /// Shows tab `ix` as it was left.
    fn show_tab(&mut self, ix: usize, cx: &mut Context<Self>) {
        // A click on a row drawn before a tab closed can name a tab that's gone.
        if ix == self.shown || ix >= self.tabs.len() {
            return;
        }
        self.save_shown(cx);
        self.shown = ix;
        self.load_shown(cx);
    }

    /// Lists the shown tab's folder in its order, with its cursor and marks.
    fn load_shown(&mut self, cx: &mut Context<Self>) {
        let tab = &self.tabs[self.shown];
        let on_top = Store::get(cx).switch(&FOLDERS_ON_TOP);
        let (dir, sort, select, row, mark) = (
            tab.dir.clone(),
            tab.sort.with_folders_first(on_top),
            tab.select.clone(),
            tab.row,
            tab.mark.clone(),
        );
        self.table.update(cx, |t, _| t.delegate_mut().sort = sort);
        self.list(dir, select, row, mark, true, cx);
        cx.notify();
    }

    /// Opens a tab on `dir` after the shown one, in the shown tab's order,
    /// with the cursor on `select`, and shows it; does nothing while tabs are
    /// off in the settings.
    fn open_tab(&mut self, dir: PathBuf, select: Option<PathBuf>, cx: &mut Context<Self>) {
        if !Store::get(cx).switch(&TABS) {
            return;
        }
        let tab = Tab {
            id: self.next_tab,
            dir,
            sort: self.sort(cx),
            select,
            row: None,
            mark: HashSet::new(),
            history: History::default(),
        };
        self.next_tab += 1;
        self.tabs.insert(self.shown + 1, tab);
        self.show_tab(self.shown + 1, cx);
    }

    /// Closes tab `ix`, unless it's the only one; closing the shown tab
    /// shows the one after it, or the one before when it was the last.
    fn close_tab(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.tabs.len() < 2 || ix >= self.tabs.len() {
            return;
        }
        self.tabs.remove(ix);
        if ix == self.shown {
            self.shown = ix.min(self.tabs.len() - 1);
            self.load_shown(cx);
        } else {
            if ix < self.shown {
                self.shown -= 1;
            }
            cx.notify();
        }
    }

    /// Opens the folder or archive in row `row`, if it is one, in a new tab.
    fn open_in_new_tab_at(&mut self, row: usize, cx: &mut Context<Self>) {
        let entry = self.table.read(cx).delegate().entries.get(row);
        if let Some(path) = entry.filter(|e| goes_in(e)).map(|e| e.path.clone()) {
            self.open_tab(path, None, cx);
        }
    }

    /// Runs `step` with the pane's tabs, if tabs are on in the settings.
    fn with_tabs(
        &mut self,
        cx: &mut Context<Self>,
        step: impl FnOnce(&mut Self, &mut Context<Self>),
    ) {
        if Store::get(cx).switch(&TABS) {
            step(self, cx);
        }
    }

    /// Shows tab `ix`, counted from 0, if there is one.
    fn go_to_tab(&mut self, ix: usize, cx: &mut Context<Self>) {
        if ix < self.tabs.len() {
            self.show_tab(ix, cx);
        }
    }

    /// Shows the tab `step` tabs on from the shown one, wrapping around.
    fn step_tab(&mut self, step: usize, cx: &mut Context<Self>) {
        let count = self.tabs.len();
        self.show_tab((self.shown + step) % count, cx);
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
    /// `a (2).txt`; a move into its own folder leaves it be.
    pub fn paste(&mut self, how: Transfer, sources: Vec<PathBuf>, cx: &mut Context<Self>) {
        for (from, sources) in by_folder(sources) {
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
            let origin = self.origin(cx);
            self.jobs.update(cx, |jobs, cx| {
                jobs.add(how, sources, dests, Clash::Ask, origin, cx);
            });
        }
    }

    /// Notes the files at `paths` being dragged over the pane, or with
    /// `None` that none are; a drag without files counts as none.
    fn drag_over(&mut self, paths: Option<Vec<PathBuf>>, cx: &mut Context<Self>) {
        let dropping = paths
            .filter(|paths| !paths.is_empty())
            .map(|paths| Dropping { paths, row: None });
        if self.dropping.is_none() && dropping.is_none() {
            return;
        }
        // Each move starts over; a folder row under the pointer claims it after this.
        self.dropping = dropping;
        cx.notify();
    }

    /// Notes the files dragged over the pane being on row `row`.
    fn drag_over_row(&mut self, row: usize, cx: &mut Context<Self>) {
        if let Some(dropping) = &mut self.dropping {
            dropping.row = Some(row);
            cx.notify();
        }
    }

    /// Where the files `dropping` says would go: into the folder row they're
    /// on, unless it's one of them, or else into the folder shown.
    fn drop_target(&self, dropping: &Dropping, cx: &App) -> DropTarget {
        let entries = &self.table.read(cx).delegate().entries;
        let row = dropping.row.filter(|&ix| {
            entries
                .get(ix)
                .is_some_and(|e| e.is_dir && !dropping.paths.contains(&e.path))
        });
        let folder = row.map_or_else(|| self.dir.clone(), |ix| entries[ix].path.clone());
        let going = dropping
            .paths
            .iter()
            .filter(|p| p.parent() != Some(folder.as_path()))
            .cloned()
            .collect();
        DropTarget { folder, row, going }
    }

    /// Copies the files dragged over the pane, now dropped, where they were
    /// shown to go: a job per folder they come from. Inside an archive the
    /// note says it can't be changed instead.
    fn take_drop(&mut self, cx: &mut Context<Self>) {
        let Some(dropping) = self.dropping.take() else {
            return;
        };
        cx.notify();
        if self.refuse_in_archive(cx) {
            return;
        }
        let DropTarget { folder, going, .. } = self.drop_target(&dropping, cx);
        for (_, sources) in by_folder(going) {
            let dests: Vec<PathBuf> = sources
                .iter()
                .map(|s| folder.join(s.file_name().unwrap_or_default()))
                .collect();
            if let Err(problem) = transfer::check(&sources, &dests) {
                self.set_note(problem, cx);
                continue;
            }
            let origin = self.origin(cx);
            self.jobs.update(cx, |jobs, cx| {
                jobs.add_dropped(sources, dests, origin, cx);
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
    /// holding that archive instead, and asks for the password (see
    /// [`Pane::land`]).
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
                        this.land(folder, &locked, &target, cx);
                        this.ask_password(locked, Then::List(target), window, cx);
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
    /// leaving `target` ahead. Each landing goes up, so one under another
    /// locked archive lands further up and never comes back down.
    fn land(&mut self, folder: PathBuf, archive: &Path, target: &Path, cx: &mut Context<Self>) {
        let history = &mut self.tabs[self.shown].history;
        if history
            .steps(Way::Back)
            .next()
            .is_some_and(|step| step.dir == folder)
        {
            let ahead = Step {
                dir: target.to_path_buf(),
                select: None,
                row: None,
            };
            history.go(Way::Back, 0, ahead);
        }
        let select = Some(archive.to_path_buf());
        self.list(folder, select, None, HashSet::new(), false, cx);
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

    /// Opens the file at `path` inside the shown archive in its app, from its
    /// copy in the temporary folder (see [`Pane::copy_out`]); the note says
    /// the copy is temporary. An archive that needs a password not given yet
    /// opens the password bar instead, which opens the file once it's given.
    fn open_copy(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let (name, archive) = (file_name(&path), self.archive.as_deref().map(file_name));
        let Some(copied) = self.copy_out(vec![path.clone()], cx) else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let copied = copied.await;
            let opened = this.update_in(cx, |this, window, cx| match copied {
                Ok(copies) => Some(crate::opener::open(&copies[0], cx)),
                Err(e) => {
                    match archive::problem(&e) {
                        Some(archive::Problem::NeedsPassword(archive)) => {
                            this.ask_password(archive.clone(), Then::Open(path), window, cx);
                        }
                        _ => this.set_note(error_text(&e), cx),
                    }
                    None
                }
            });
            let Ok(Some(opened)) = opened else {
                return;
            };
            let note = if opened.await {
                t!("note-opened-copy", name = archive.unwrap_or_default())
            } else {
                t!("note-no-app-opened", name = name)
            };
            this.update(cx, |this, cx| this.set_note(note, cx)).ok();
        })
        .detach();
    }

    /// Copies `paths`, files inside the shown archive, to the temporary
    /// folder off the UI thread, the note saying so meanwhile; the task gives
    /// the copies. `None`, doing nothing, while any of them is still being
    /// copied for an earlier open.
    pub(crate) fn copy_out(
        &mut self,
        paths: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) -> Option<Task<io::Result<Vec<PathBuf>>>> {
        if paths.iter().any(|path| self.copying.contains(path)) {
            return None;
        }
        self.copying.extend(paths.iter().cloned());
        let note = match paths.as_slice() {
            [one] => t!("note-extracting", name = folder_name(one)),
            many => t!("note-extracting-many", count = many.len()),
        };
        self.set_note(note.clone(), cx);
        let copied = cx.background_executor().spawn({
            let paths = paths.clone();
            async move { paths.iter().map(|p| archive::local_copy(p)).collect() }
        });
        Some(cx.spawn(async move |this, cx| {
            let copies = copied.await;
            this.update(cx, |this, cx| {
                for path in &paths {
                    this.copying.remove(path);
                }
                this.take_back_note(&note, cx);
            })
            .ok();
            copies
        }))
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
            cx.propagate();
            return;
        };
        let menu = PopupMenu::build(window, cx, |menu, _, cx| {
            row_menu(table.read(cx).delegate(), menu, cx)
        });
        if menu.read(cx).is_empty() {
            cx.propagate();
            return;
        }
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

    fn confirm_prompt(&mut self, _: &ConfirmPrompt, window: &mut Window, cx: &mut Context<Self>) {
        let Some(prompt) = self.prompt.take() else {
            return;
        };
        self.focus_handle(cx).focus(window, cx);
        match prompt {
            Prompt::DeletePermanently(paths) => {
                self.run_delete(paths, ops::Delete::Permanently, false, window, cx)
            }
            Prompt::NoBin { paths, binned_some } => {
                self.run_delete(paths, ops::Delete::Permanently, binned_some, window, cx)
            }
        }
    }

    fn cancel_prompt(&mut self, _: &CancelPrompt, window: &mut Window, cx: &mut Context<Self>) {
        self.prompt = None;
        self.focus_handle(cx).focus(window, cx);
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

    /// Whether the pane is inside an archive, which nothing changes; if so,
    /// the note says it can't be changed.
    pub fn refuse_in_archive(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(archive) = self.archive() else {
            return false;
        };
        let note = archive::read_only(archive);
        self.set_note(note, cx);
        true
    }

    /// Clears the status note if it still says `note`.
    pub fn take_back_note(&mut self, note: &str, cx: &mut Context<Self>) {
        if self.note.as_deref() == Some(note) {
            self.note = None;
            cx.notify();
        }
    }

    /// Opens the bar for copying or moving the targets to `to`, with the name
    /// selected after it when there's a single target.
    pub fn open_transfer(
        &mut self,
        how: Transfer,
        to: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sources = self.targets(cx);
        if self.busy.is_some() || sources.is_empty() {
            return;
        }
        let mut text = to.display().to_string();
        if !text.ends_with(std::path::is_separator) {
            text.push(MAIN_SEPARATOR);
        }
        let start = text.len();
        if let [one] = sources.as_slice()
            && let Some(name) = one.file_name()
        {
            text.push_str(&name.to_string_lossy());
        }
        let input = self.open_field(&text, start..text.len(), window, cx);
        let on_clash = Clash::Ask;
        self.bar = Some((
            Bar::Transfer {
                how,
                sources,
                on_clash,
            },
            input,
        ));
        cx.notify();
    }

    /// Turns the path bar into a text field holding the folder's path, all
    /// selected, for typing a path to go to.
    fn open_go_to(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_fields(cx);
        let text = self.dir.display().to_string();
        let input = self.open_field(&text, 0..text.len(), window, cx);
        cx.subscribe(&input, |this, _, ev: &InputEvent, cx| {
            if let InputEvent::Change = ev {
                this.look_up(cx);
            }
        })
        .detach();
        self.go_to = Some(GoTo {
            input,
            suggestions: Vec::new(),
            picked: None,
            missing: false,
            _lookup: Task::ready(()),
        });
        cx.notify();
    }

    /// Finds, off the UI thread, the folders the typed path could be heading
    /// for and whether it leads anywhere.
    fn look_up(&mut self, cx: &mut Context<Self>) {
        let Some(go_to) = &mut self.go_to else {
            return;
        };
        let typed = go_to.input.read(cx).value().to_string();
        let base = self.dir.clone();
        let lookup = cx.background_executor().spawn(async move {
            let missing = goto::resolve(&base, &typed).is_some_and(|path| !path.exists());
            (goto::suggestions(&base, &typed), missing)
        });
        go_to._lookup = cx.spawn(async move |this, cx| {
            let (suggestions, missing) = lookup.await;
            this.update(cx, |this, cx| {
                if let Some(go_to) = &mut this.go_to {
                    go_to.suggestions = suggestions;
                    go_to.picked = None;
                    go_to.missing = missing;
                    cx.notify();
                }
            })
            .ok();
        });
    }

    /// Moves the pick among the suggestions by `step` rows; up from the first
    /// one picks none.
    fn pick(&mut self, step: isize, cx: &mut Context<Self>) {
        let Some(go_to) = &mut self.go_to else {
            return;
        };
        let shown = go_to.suggestions.len().min(SUGGESTIONS);
        go_to.picked = match (go_to.picked, step) {
            _ if shown == 0 => None,
            (None, 1..) => Some(0),
            (None, _) | (Some(0), ..0) => None,
            (Some(ix), step) => Some(ix.saturating_add_signed(step).min(shown - 1)),
        };
        cx.notify();
    }

    /// Puts the picked suggestion, or the first, in place of the typed path's last part.
    fn fill_in(&mut self, _: &FillIn, window: &mut Window, cx: &mut Context<Self>) {
        let Some(go_to) = &self.go_to else {
            return;
        };
        let Some(name) = go_to.suggestions.get(go_to.picked.unwrap_or(0)) else {
            return;
        };
        let text = goto::fill_in(&go_to.input.read(cx).value(), name);
        let input = go_to.input.clone();
        input.update(cx, |input, cx| input.set_value(text, window, cx));
        // The field scrolls to its cursor by the text it last laid out, so the
        // end, where typing goes on, comes into view only once the new text
        // has been: after the frame that draws it, not the one already due.
        window.on_next_frame(move |window, _| {
            window.on_next_frame(move |window, cx| {
                input.update(cx, |input, cx| {
                    input.set_cursor_position(Position::new(0, u32::MAX), window, cx);
                });
            });
        });
        self.look_up(cx);
    }

    /// Goes where the typed path, or the picked suggestion, leads: into a
    /// folder, an archive or a folder inside one, or to a file's folder, on
    /// disk or inside an archive, with the cursor on the file. Says so next
    /// to the field when it leads nowhere.
    fn confirm_go_to(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(go_to) = &mut self.go_to else {
            return;
        };
        let typed = go_to.input.read(cx).value().to_string();
        let typed = match go_to.picked.and_then(|ix| go_to.suggestions.get(ix)) {
            Some(name) => goto::fill_in(&typed, name),
            None => typed,
        };
        let Some(path) = goto::resolve(&self.dir, &typed) else {
            return;
        };
        let kind = cx.background_executor().spawn({
            let path = path.clone();
            async move {
                // Inside an archive a file is gone to as on disk, and anything else gone into: an
                // archive in it, its top, and what can't be read, whose listing then says why.
                if archive::boundary(&path).is_some() {
                    return Some(archive::entry(&path).map_or(true, |entry| goes_in(&entry)));
                }
                std::fs::metadata(&path).map(|m| m.is_dir()).ok()
            }
        });
        go_to._lookup = cx.spawn_in(window, async move |this, cx| {
            let is_dir = kind.await;
            this.update_in(cx, |this, window, cx| match (is_dir, path.parent()) {
                (Some(true), _) | (Some(false), None) => {
                    this.cancel_field(&CancelField, window, cx);
                    this.go(path, cx);
                }
                (Some(false), Some(folder)) => {
                    let folder = folder.to_path_buf();
                    this.cancel_field(&CancelField, window, cx);
                    this.navigate(folder, Some(path), HashSet::new(), cx);
                }
                (None, _) => {
                    if let Some(go_to) = &mut this.go_to {
                        go_to.missing = true;
                        go_to.suggestions.clear();
                        cx.notify();
                    }
                }
            })
            .ok();
        });
    }

    /// Goes to the folder `to`; going up puts the cursor on the folder the pane came out of.
    fn go(&mut self, to: PathBuf, cx: &mut Context<Self>) {
        let came_from = self
            .dir
            .strip_prefix(&to)
            .ok()
            .and_then(|rest| rest.components().next())
            .map(|part| to.join(part));
        self.navigate(to, came_from, HashSet::new(), cx);
    }

    /// Opens the rename field in the cursor row with the name selected up to
    /// its extension; with several items marked, leaves it to the workspace
    /// to list their names. Inside an archive the note says it can't be
    /// changed instead.
    fn rename(&mut self, _: &Rename, window: &mut Window, cx: &mut Context<Self>) {
        // A running operation reloads the rows when it finishes, which would move the field.
        if self.busy.is_some() || self.refuse_in_archive(cx) {
            return;
        }
        if self.targets(cx).len() > 1 {
            cx.propagate();
            return;
        }
        let table = self.table.read(cx);
        let Some((row, entry)) = table
            .selected_row()
            .and_then(|ix| Some((ix, table.delegate().entries.get(ix)?)))
        else {
            return;
        };
        let name = entry.name.clone();
        let stem = match name.rfind('.') {
            Some(dot) if dot > 0 && !entry.is_dir => dot,
            _ => name.len(),
        };
        let input = self.open_field(&name, 0..stem, window, cx);
        self.table.update(cx, |t, cx| {
            t.delegate_mut().rename = Some((row, input));
            cx.notify();
        });
    }

    /// Renames each item of `pairs`, all of them in the folder shown, from
    /// its first path to its second. Those that couldn't be renamed stay marked.
    pub fn rename_all(
        &mut self,
        pairs: Vec<(PathBuf, PathBuf)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let table = self.table.read(cx);
        let cursor = table
            .selected_row()
            .and_then(|ix| Some(table.delegate().entries.get(ix)?.path.clone()));
        let count = pairs.len();
        let busy = t!("note-renaming-many", count = count);
        self.run_op(busy, Vec::new(), window, cx, move || {
            let renamed = bulk::rename(&pairs);
            let select = cursor.map(|path| {
                let new = renamed.done.iter().find(|(from, _)| *from == path);
                new.map_or(path, |(_, to)| to.clone())
            });
            let failed = renamed.failed.len();
            let error = renamed.failed.first().map(|(_, why)| {
                let why = error_text(why);
                t!(
                    "note-rename-failed",
                    failed = failed,
                    count = count,
                    why = why
                )
            });
            let last = match &renamed.done[..] {
                [] => None,
                [(from, to)] => Some(t!(
                    "done-rename",
                    from = file_name(from),
                    to = file_name(to)
                )),
                done => Some(t!("done-rename-many", count = done.len())),
            };
            Outcome {
                select,
                mark: renamed.failed.into_iter().map(|(path, _)| path).collect(),
                error,
                last: last.map(|what| Last::Did(Done::Renamed(renamed.done), what)),
                prompt: None,
            }
        });
    }

    fn new_folder(&mut self, _: &NewFolder, window: &mut Window, cx: &mut Context<Self>) {
        if self.refuse_in_archive(cx) {
            return;
        }
        self.bar = Some((Bar::NewFolder, self.open_field("", 0..0, window, cx)));
        cx.notify();
    }

    /// Opens the password bar, in place of any field open, asking the
    /// password of `archive`, an archive as shown, then does `then` once the
    /// right one is given. Esc, or the focus leaving the bar, gives up.
    pub(crate) fn ask_password(
        &mut self,
        archive: PathBuf,
        then: Then,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // An open field losing the focus to this one would close every field, this one too.
        self.close_fields(cx);
        let input = self.open_field("", 0..0, window, cx);
        input.update(cx, |input, cx| input.set_masked(true, window, cx));
        self.bar = Some((
            Bar::Password {
                archive,
                then,
                wrong: false,
            },
            input,
        ));
        cx.notify();
    }

    /// Tries the password typed in the password bar off the UI thread. The
    /// right one closes the bar and does what it was asked for; a wrong one
    /// empties the field and says so; an error closes the bar and shows as
    /// a note.
    fn try_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((Bar::Password { archive, .. }, input)) = &self.bar else {
            return;
        };
        let password = input.read(cx).value().to_string();
        if password.is_empty() {
            return;
        }
        let archive = archive.clone();
        let tried = cx
            .background_executor()
            .spawn(async move { archive::try_password(&archive, &password) });
        let field = input.clone();
        cx.spawn_in(window, async move |this, cx| {
            let tried = tried.await;
            this.update_in(cx, |this, window, cx| {
                // The bar closed, or another opened, meanwhile.
                let Some((Bar::Password { wrong, .. }, input)) = &mut this.bar else {
                    return;
                };
                if *input != field {
                    return;
                }
                match tried {
                    Ok(true) => {
                        let Some((Bar::Password { then, .. }, _)) = this.bar.take() else {
                            return;
                        };
                        this.cancel_field(&CancelField, window, cx);
                        match then {
                            Then::List(place) => this.navigate(place, None, HashSet::new(), cx),
                            Then::Open(file) => this.open_copy(file, window, cx),
                            Then::OpenWith { paths, choice } => {
                                // `open_in` reads the pane, which can't be read while it's
                                // being updated here.
                                let pane = cx.entity();
                                window.defer(cx, move |window, cx| {
                                    workspace::open_in(pane, paths, choice, window, cx);
                                });
                            }
                            Then::Preview => {
                                window.dispatch_action(workspace::QuickView.boxed_clone(), cx);
                            }
                        }
                    }
                    Ok(false) => {
                        *wrong = true;
                        field.update(cx, |input, cx| input.set_value("", window, cx));
                        cx.notify();
                    }
                    Err(e) => {
                        this.cancel_field(&CancelField, window, cx);
                        this.set_note(error_text(&e), cx);
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    /// A focused text field holding `text` with `selected` selected. Focus
    /// leaving it, such as a click elsewhere, closes it.
    fn open_field(
        &mut self,
        text: &str,
        selected: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        let input = cx.new(|cx| {
            let mut input = InputState::new(window, cx);
            input.set_value(text.to_string(), window, cx);
            input.set_selected_range(selected, cx);
            input
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, _, cx| {
            if let InputEvent::Blur = ev {
                this.close_fields(cx);
            }
        })
        .detach();
        input
    }

    /// Does what the open field is for with the text typed in it, unless it's
    /// empty or can't be used.
    fn confirm_field(&mut self, _: &ConfirmField, window: &mut Window, cx: &mut Context<Self>) {
        if self.go_to.is_some() {
            self.confirm_go_to(window, cx);
            return;
        }
        let dir = self.dir.clone();
        match &self.bar {
            Some((Bar::NewFolder, input)) => {
                let Some(name) = usable(input, cx, |name| ops::new_folder_problem(&dir, name))
                else {
                    return;
                };
                self.cancel_field(&CancelField, window, cx);
                self.run_op(
                    t!("note-creating-folder"),
                    Vec::new(),
                    window,
                    cx,
                    move || {
                        let made = ops::new_folder(&dir, &name);
                        let last = made.as_ref().ok().map(|(_, made)| {
                            Last::Did(
                                Done::MadeFolders(made.clone()),
                                t!("done-new-folder", name = name.as_str()),
                            )
                        });
                        Outcome {
                            last,
                            ..Outcome::landing(made.map(|(listed, _)| listed), None)
                        }
                    },
                );
                return;
            }
            Some((
                Bar::Transfer {
                    how,
                    sources,
                    on_clash,
                },
                input,
            )) => {
                let to = input.read(cx).value();
                let dests = transfer::destinations(sources, &dir, &to);
                if to.is_empty() || transfer::check(sources, &dests).is_err() {
                    return;
                }
                let (how, sources, on_clash) = (*how, sources.clone(), *on_clash);
                self.cancel_field(&CancelField, window, cx);
                let origin = self.origin(cx);
                self.jobs.update(cx, |jobs, cx| {
                    jobs.add(how, sources, dests, on_clash, origin, cx);
                });
                return;
            }
            Some((Bar::Password { .. }, _)) => {
                self.try_password(window, cx);
                return;
            }
            None => {}
        }
        let files = self.table.read(cx).delegate();
        let Some((row, input)) = &files.rename else {
            return;
        };
        let path = files.entries[*row].path.clone();
        let Some(name) = usable(input, cx, |name| ops::rename_problem(&path, name)) else {
            return;
        };
        self.cancel_field(&CancelField, window, cx);
        self.run_op(t!("note-renaming"), Vec::new(), window, cx, move || {
            let renamed = ops::rename(&path, &name);
            let last = renamed.as_ref().ok().map(|to| {
                let what = t!("done-rename", from = file_name(&path), to = name.as_str());
                Last::Did(Done::Renamed(vec![(path.clone(), to.clone())]), what)
            });
            Outcome {
                last,
                ..Outcome::landing(renamed, Some(path))
            }
        });
    }

    /// Steps the copy or move bar's clash policy one way or the other, wrapping around.
    fn cycle_clash(&mut self, back: bool, cx: &mut Context<Self>) {
        const ORDER: [Clash; 5] = [
            Clash::Ask,
            Clash::Skip,
            Clash::Overwrite,
            Clash::OverwriteOlder,
            Clash::KeepBoth,
        ];
        if let Some((Bar::Transfer { on_clash, .. }, _)) = &mut self.bar {
            let ix = ORDER.iter().position(|c| c == on_clash).unwrap_or(0);
            let step = if back { ORDER.len() - 1 } else { 1 };
            *on_clash = ORDER[(ix + step) % ORDER.len()];
            cx.notify();
        }
    }

    fn cancel_field(&mut self, _: &CancelField, window: &mut Window, cx: &mut Context<Self>) {
        self.close_fields(cx);
        self.focus_handle(cx).focus(window, cx);
    }

    fn close_fields(&mut self, cx: &mut Context<Self>) {
        self.bar = None;
        self.go_to = None;
        self.table.update(cx, |t, cx| {
            t.delegate_mut().rename = None;
            cx.notify();
        });
        cx.notify();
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

    /// Carries on a drag of rows that leaves the window on X11, where GPUI
    /// can't hand files to other apps, with spud's own XDND drag; on Wayland
    /// GPUI does that itself.
    #[cfg(target_os = "linux")]
    fn drag_out_of_window(
        &mut self,
        ev: &DragMoveEvent<DraggedRows>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use raw_window_handle::RawWindowHandle;
        if Bounds::new(Point::default(), window.viewport_size()).contains(&ev.event.position) {
            return;
        }
        let own = match window.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Xcb(h)) => h.window.get(),
            Ok(RawWindowHandle::Xlib(h)) => h.window as u32,
            _ => return,
        };
        let row = ev.drag(cx).row;
        let files = self.table.read(cx).delegate();
        let paths: Vec<PathBuf> = files.dragged(row).map(|e| e.path.clone()).collect();
        cx.stop_active_drag(window);
        cx.spawn(async move |this, cx| {
            let drag = async move { spud_platform::xdnd::drag_files_out(own, &paths) };
            if let Err(e) = cx.background_spawn(drag).await {
                this.update(cx, |this, cx| this.set_note(drag_failed(e), cx))
                    .ok();
            }
        })
        .detach();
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

impl Render for Pane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tones = ink::tones(cx);
        // The pane keeps its focused look while its own prompt, bar or path field has the keys.
        let active = self.focus_handle(cx).contains_focused(window, cx)
            || self.prompt_focus.is_focused(window)
            || (self.bar.iter().map(|(_, input)| input))
                .chain(self.go_to.iter().map(|go_to| &go_to.input))
                .chain(self.find_line.iter().map(|line| &line.input))
                .any(|input| input.focus_handle(cx).contains_focused(window, cx));
        let table = self.table.read(cx);
        let files = table.delegate();
        let count = files.entries.len();
        let (summary, marked) = match (files.range(table.selected_row()), files.marks.count()) {
            (Some(range), _) => {
                let n = range.clone().count();
                let summary = match total_size(range.map(|ix| &files.entries[ix])) {
                    Some(size) => t!("pane-in-range", count = n, size = size),
                    None => t!("pane-in-range-no-size", count = n),
                };
                (summary, true)
            }
            (None, 0) => {
                let summary = match total_size(files.entries.iter().filter(|e| !e.is_dir)) {
                    Some(size) => t!("pane-listed", count = count, size = size),
                    None => t!("pane-items", count = count),
                };
                (summary, false)
            }
            (None, marked) => {
                let summary = match total_size(files.marks.marked().map(|ix| &files.entries[ix])) {
                    Some(size) => t!("pane-marked", count = marked, size = size),
                    None => t!("pane-marked-no-size", count = marked),
                };
                (summary, true)
            }
        };
        let position = match table.selected_row() {
            Some(row) if count > 0 => format!("{} / {count}", row + 1),
            _ => count.to_string(),
        };
        let cursor = table.selected_row();
        // Files dragged over the pane, while a drag is on: a drag that ended elsewhere may not
        // have said so here. Nothing can be dropped inside an archive.
        let drop_to = self
            .dropping
            .as_ref()
            .filter(|_| cx.has_active_drag() && self.archive.is_none())
            .map(|dropping| self.drop_target(dropping, cx));
        let drop_row = drop_to.as_ref().and_then(|to| to.row);
        let found = self.find_text(cx);
        let hint = drop_to.as_ref().map(|to| {
            let name = folder_name(&to.folder);
            if to.going.is_empty() {
                t!("pane-drop-already-in", name = name)
            } else {
                t!("pane-drop-copy", what = what(&to.going), name = name)
            }
        });
        let in_archive = self.archive.is_some();
        let settings = Store::get(cx);
        let (icons, colours) = (settings.switch(&ICONS), settings.switch(&COLOUR_BY_KIND));
        let scaled = |pixels: f32| ink::scaled_px(pixels, window);
        let scale = window.rem_size() / px(ink::BASE);
        // Half the window's content, less the margin and half the gap the workspace leaves,
        // and the frame's line on each side.
        let width = content_width(window) / 2. - margin(window) * 1.5 - px(2.);
        let (size_width, modified_width) = column_widths(window, cx);
        let name_min = scaled(NAME_MIN);
        let taken = [px(0.), size_width, size_width + modified_width];
        let columns = (1..=3)
            .rev()
            .find(|&n| width - taken[n - 1] >= name_min)
            .unwrap_or(1);
        // Name, the column always shown, takes what's left, however little.
        let name_width = (width - taken[columns - 1]).max(px(0.));
        let gutter = keys::vim(cx).then(|| {
            let count = self.table.read(cx).delegate().entries.len();
            gutter_width(count, window, cx)
        });
        let layout = (
            name_width,
            size_width,
            modified_width,
            columns,
            scale,
            gutter,
        );
        self.table.update(cx, |table, cx| {
            let files = table.delegate_mut();
            files.cursor = cursor;
            files.active = active;
            files.in_archive = in_archive;
            files.icons = icons;
            files.colours = colours;
            files.drop_row = drop_row;
            files.found = found;
            let shown = (
                files.name_width,
                files.size_width,
                files.modified_width,
                files.columns,
                files.scale,
                files.gutter,
            );
            if shown != layout {
                (
                    files.name_width,
                    files.size_width,
                    files.modified_width,
                    files.columns,
                    files.scale,
                    files.gutter,
                ) = layout;
                table.refresh(cx);
            }
        });
        let tab_row = self
            .tab_row
            .then(|| self.tab_row(active, width, window, cx));
        let theme = cx.theme();
        let accent = theme.blue;
        let mut parts = path_parts(&self.dir);
        // A path too long for the bar loses its outer folders, so the folder shown stays in view.
        let room = width - scaled(28.);
        // The bar's text takes the font the window's text style gives it, as measured here.
        let inherited = window.text_style().font();
        let text_width = |text: &str, weight: FontWeight| {
            let font = Font {
                weight,
                ..inherited.clone()
            };
            text_width(window, text, font, scaled(PATH_TEXT))
        };
        // Each part but the last is followed by a separator and its margins.
        let separator = text_width(MAIN_SEPARATOR_STR, FontWeight::NORMAL) + scaled(12.);
        let fits = |parts: &[(String, PathBuf)]| {
            let Some(((shown, _), outer)) = parts.split_last() else {
                return true;
            };
            let outer = outer.iter().fold(px(0.), |sum, (part, _)| {
                sum + text_width(part, FontWeight::NORMAL) + separator
            });
            outer + text_width(shown, FontWeight::MEDIUM) <= room
        };
        if !fits(&parts) {
            let up = parts[0].1.parent().map(Path::to_path_buf);
            parts.insert(0, ("…".into(), up.unwrap_or_default()));
            while parts.len() > 2 && !fits(&parts) {
                parts[0].1 = parts.remove(1).1;
            }
        }
        let last = parts.len() - 1;
        // The status's summary and free space, which take only the room the rest of it leaves.
        // Inside an archive, which nothing can be put into, the summary names the archive instead
        // of telling the free space.
        let summary = match self.archive() {
            Some(archive) => t!(
                "pane-in-archive",
                count = summary,
                name = file_name(archive)
            ),
            None => summary,
        };
        let summary = div()
            .id("pane-summary")
            .min_w_0()
            .truncate()
            .aria_label(summary.clone())
            .when(marked, |summary| summary.text_color(theme.yellow))
            .child(summary)
            .test_support();
        let free = self.free.filter(|_| self.archive.is_none()).map(|free| {
            let free = t!("pane-free", size = format_size(free));
            div()
                .id("pane-free")
                .min_w_0()
                .truncate()
                .aria_label(free.clone())
                .child(free)
                .test_support()
        });
        let mono = theme.mono_font_family.clone();
        let here = if active {
            theme.foreground
        } else {
            rgb(tones.folder_inactive).into()
        };

        v_flex()
            .key_context(CONTEXT)
            .on_action(cx.listener(Self::open))
            .on_action(cx.listener(Self::reveal))
            .on_action(cx.listener(Self::parent))
            .map(|list| Self::vim_actions(list, cx))
            .on_action(cx.listener(|this, _: &GoBack, _, cx| this.travel(Way::Back, cx)))
            .on_action(cx.listener(|this, _: &GoForward, _, cx| this.travel(Way::Forward, cx)))
            .on_action(cx.listener(Self::bookmark_this_folder))
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|this, _, window, cx| {
                    this.focus_handle(cx).focus(window, cx);
                    this.travel(Way::Back, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Forward),
                cx.listener(|this, _, window, cx| {
                    this.focus_handle(cx).focus(window, cx);
                    this.travel(Way::Forward, cx);
                }),
            )
            .on_action(cx.listener(Self::toggle_mark))
            .on_action(cx.listener(Self::mark_up))
            .on_action(cx.listener(Self::mark_down))
            .on_action(cx.listener(Self::mark_to_start))
            .on_action(cx.listener(Self::mark_to_end))
            .on_action(cx.listener(Self::mark_all))
            .on_action(cx.listener(Self::invert_marks))
            .on_action(cx.listener(Self::clear_marks))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::delete_permanently))
            .on_action(cx.listener(Self::confirm_prompt))
            .on_action(cx.listener(Self::cancel_prompt))
            .on_action(cx.listener(Self::rename))
            .on_action(cx.listener(Self::new_folder))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| this.refresh(cx)))
            .on_action(cx.listener(|this, _: &GoToPath, window, cx| this.open_go_to(window, cx)))
            .on_action(cx.listener(Self::fill_in))
            .on_action(cx.listener(Self::confirm_field))
            .on_action(cx.listener(Self::cancel_field))
            .on_action(cx.listener(|this, _: &NextClash, _, cx| this.cycle_clash(false, cx)))
            .on_action(cx.listener(|this, _: &PreviousClash, _, cx| this.cycle_clash(true, cx)))
            .on_action(cx.listener(|this, _: &SortByName, _, cx| {
                this.set_sort(this.sort(cx).pick(SortBy::Name), cx)
            }))
            .on_action(cx.listener(|this, _: &SortBySize, _, cx| {
                this.set_sort(this.sort(cx).pick(SortBy::Size), cx)
            }))
            .on_action(cx.listener(|this, _: &SortByModified, _, cx| {
                this.set_sort(this.sort(cx).pick(SortBy::Modified), cx)
            }))
            .on_action(cx.listener(|this, _: &ReverseSort, _, cx| {
                this.set_sort(this.sort(cx).reversed(), cx)
            }))
            // Both panes follow the setting, through the store.
            .on_action(cx.listener(|_, _: &ToggleHidden, _, cx| {
                let shown = Store::get(cx).switch(&SHOW_HIDDEN);
                Store::set(&SHOW_HIDDEN, Value::Switch(!shown), cx);
            }))
            .on_action(cx.listener(|this, _: &NewTab, _, cx| {
                this.with_tabs(cx, |this, cx| {
                    let (select, _, _) = this.held(cx);
                    this.open_tab(this.dir.clone(), select, cx);
                })
            }))
            .on_action(cx.listener(|this, _: &OpenInNewTab, _, cx| {
                this.with_tabs(cx, |this, cx| {
                    if let Some(row) = this.table.read(cx).selected_row() {
                        this.open_in_new_tab_at(row, cx);
                    }
                })
            }))
            .on_action(cx.listener(|this, _: &CloseTab, _, cx| {
                this.with_tabs(cx, |this, cx| this.close_tab(this.shown, cx))
            }))
            // With a count typed before it, as in vim's 3gt, goes to that tab.
            .on_action(cx.listener(|this, _: &NextTab, _, cx| {
                this.with_tabs(cx, |this, cx| match this.take_count() {
                    Some(n) => this.go_to_tab(n - 1, cx),
                    None => this.step_tab(1, cx),
                })
            }))
            .on_action(cx.listener(|this, _: &PreviousTab, _, cx| {
                this.with_tabs(cx, |this, cx| match this.take_count() {
                    Some(n) => this.go_to_tab(n - 1, cx),
                    None => this.step_tab(this.tabs.len() - 1, cx),
                })
            }))
            .on_action(cx.listener(|this, _: &GoToTab1, _, cx| {
                this.with_tabs(cx, |this, cx| this.go_to_tab(0, cx))
            }))
            .on_action(cx.listener(|this, _: &GoToTab2, _, cx| {
                this.with_tabs(cx, |this, cx| this.go_to_tab(1, cx))
            }))
            .on_action(cx.listener(|this, _: &GoToTab3, _, cx| {
                this.with_tabs(cx, |this, cx| this.go_to_tab(2, cx))
            }))
            .on_action(cx.listener(|this, _: &GoToTab4, _, cx| {
                this.with_tabs(cx, |this, cx| this.go_to_tab(3, cx))
            }))
            .on_action(cx.listener(|this, _: &GoToTab5, _, cx| {
                this.with_tabs(cx, |this, cx| this.go_to_tab(4, cx))
            }))
            .on_action(cx.listener(|this, _: &GoToTab6, _, cx| {
                this.with_tabs(cx, |this, cx| this.go_to_tab(5, cx))
            }))
            .on_action(cx.listener(|this, _: &GoToTab7, _, cx| {
                this.with_tabs(cx, |this, cx| this.go_to_tab(6, cx))
            }))
            .on_action(cx.listener(|this, _: &GoToTab8, _, cx| {
                this.with_tabs(cx, |this, cx| this.go_to_tab(7, cx))
            }))
            .on_action(cx.listener(|this, _: &GoToLastTab, _, cx| {
                this.with_tabs(cx, |this, cx| this.go_to_tab(this.tabs.len() - 1, cx))
            }))
            .on_key_down(cx.listener(Self::on_key_down))
            .on_drag_move(
                cx.listener(|this, ev: &DragMoveEvent<ExternalPaths>, _, cx| {
                    let inside = ev.bounds.contains(&ev.event.position);
                    let paths = inside.then(|| ev.drag(cx).paths().to_vec());
                    this.drag_over(paths, cx);
                }),
            )
            .map(|root| {
                #[cfg(not(windows))]
                let root = root.on_drag_move(cx.listener(
                    |this, ev: &DragMoveEvent<DraggedRows>, _, cx| {
                        let inside = ev.bounds.contains(&ev.event.position);
                        let paths = inside.then(|| ev.drag(cx).paths(cx));
                        this.drag_over(paths, cx);
                    },
                ));
                #[cfg(target_os = "linux")]
                let root = root.on_drag_move(cx.listener(Self::drag_out_of_window));
                root
            })
            .size_full()
            .map(|pane| ink::framed(pane, active, cx))
            .children(tab_row)
            .child(
                // The path is the legend on the frame's top line, and a click anywhere on that
                // line opens the field a path is typed into, which takes its whole length.
                ink::legend(cx)
                    .id("pane-path")
                    .aria_label(self.dir.display().to_string())
                    .test_support()
                    .gap_0()
                    .overflow_hidden()
                    .text_size(ink::scaled(PATH_TEXT))
                    .text_color(rgb(tones.quiet))
                    .map(|bar| match &self.go_to {
                        Some(go_to) => {
                            let nowhere = go_to.missing && go_to.suggestions.is_empty();
                            let problem =
                                nowhere.then(|| Message::Problem(t!("pane-no-such-folder")));
                            bar.flex_1()
                                .text_color(theme.foreground)
                                .key_context(PATH_BAR)
                                // A one-line field does nothing with Up and Down, so they pick suggestions.
                                .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                                    this.pick(-1, cx);
                                    cx.stop_propagation();
                                }))
                                .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                                    this.pick(1, cx);
                                    cx.stop_propagation();
                                }))
                                .child(name_field(&go_to.input, problem, cx))
                        }
                        None => {
                            bar.children(parts.into_iter().enumerate().map(|(ix, (part, path))| {
                                h_flex()
                                    .id(("path-part", ix))
                                    .test_support()
                                    .flex_none()
                                    .child(
                                        div()
                                            .when(ix == last, |part| {
                                                part.font_weight(FontWeight::MEDIUM)
                                                    .text_color(here)
                                            })
                                            .when(ix < last, |part| {
                                                part.hover(|part| part.text_color(here))
                                            })
                                            .child(part),
                                    )
                                    .when(ix < last, |part| {
                                        part.cursor_pointer()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.go(path.clone(), cx);
                                            }))
                                            .child(
                                                div()
                                                    .mx(ink::scaled(6.))
                                                    .text_color(rgb(tones.separator))
                                                    .child(MAIN_SEPARATOR.to_string()),
                                            )
                                    })
                            }))
                        }
                    })
                    .map(|path| {
                        let line = ink::on_top_line().id("pane-path-line").child(path);
                        if self.go_to.is_some() {
                            line.top(ink::scaled((ink::LEGEND - GO_TO_FIELD) / 2.))
                                .h(ink::scaled(GO_TO_FIELD))
                        } else {
                            line.on_click(
                                cx.listener(|this, _, window, cx| this.open_go_to(window, cx)),
                            )
                        }
                    }),
            )
            .children(
                self.error
                    .clone()
                    .or_else(|| self.op_error.clone())
                    .map(|e| {
                        div()
                            .id("pane-error")
                            .aria_label(e.clone())
                            .test_support()
                            .px_3()
                            .text_color(theme.danger)
                            .child(e)
                    }),
            )
            .child(
                div()
                    .id("folder-menu")
                    .flex_1()
                    .min_h_0()
                    .capture_any_mouse_down(cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                        if ev.button == MouseButton::Right {
                            this.table.focus_handle(cx).focus(window, cx);
                        }
                    }))
                    // Runs before the folder menu's own Shift+F10, which opens only when this
                    // passes the key on.
                    .on_action(cx.listener(Self::show_row_menu))
                    // Holds the rows still under the Shift+F10 menu, as a right-click menu does.
                    .when(self.table.read(cx).delegate().key_menu.is_some(), |list| {
                        list.child(deferred(
                            div()
                                .absolute()
                                .inset_0()
                                .on_scroll(|_, _, cx| cx.stop_propagation()),
                        ))
                    })
                    // The table's menu is empty past the last row and in an empty folder, which
                    // hands the right-click out to this one.
                    .context_menu({
                        let table = self.table.downgrade();
                        move |menu, _, cx| match table.upgrade() {
                            Some(table) => folder_menu(table.read(cx).delegate(), menu),
                            None => menu,
                        }
                    })
                    .child(
                        DataTable::new(&self.table)
                            .with_size(gpui_kit::component::Size::Size(scaled(ROW_HEIGHT)))
                            .header_row_height(scaled(ROW_HEIGHT))
                            .bordered(false)
                            // The cursor row and the pane's tone already show where the focus is.
                            .focus_ring(false),
                    ),
            )
            .child(match &self.prompt {
                Some(prompt) => {
                    let (question, keys) = prompt_text(prompt);
                    let text = format!("{question}   {keys}");
                    div()
                        .child(
                            div()
                                .id("pane-prompt")
                                .aria_label(text.clone())
                                .track_focus(&self.prompt_focus)
                                .key_context(PROMPT)
                                .min_h(ink::scaled(26.))
                                .px(ink::scaled(14.))
                                .py(ink::scaled(4.))
                                .flex()
                                .items_center()
                                .text_size(ink::scaled(12.))
                                .bg(theme.danger.opacity(0.12))
                                .text_color(theme.danger)
                                // The keys go under a question that leaves no room beside it.
                                .flex_wrap()
                                .gap_x(ink::scaled(20.))
                                .child(div().max_w_full().child(question))
                                .child(keys)
                                .test_support(),
                        )
                        .into_any_element()
                }
                None => match &self.bar {
                    Some((bar, input)) => {
                        let (label, message, on_clash) = match bar {
                            Bar::NewFolder => (
                                t!("cmd-new-folder").into_any_element(),
                                problem(input, cx, |name| ops::new_folder_problem(&self.dir, name))
                                    .map(Message::Problem),
                                None,
                            ),
                            Bar::Transfer {
                                how,
                                sources,
                                on_clash,
                            } => (
                                transfer_label(*how, sources).into_any_element(),
                                transfer_message(input, sources, &self.dir, cx),
                                Some(*on_clash),
                            ),
                            Bar::Password { archive, wrong, .. } => {
                                let question = if *wrong {
                                    t!("archive-wrong-password")
                                } else {
                                    t!("archive-needs-password", name = file_name(archive))
                                };
                                let label = div()
                                    .id("pane-password")
                                    .aria_label(question.clone())
                                    .child(question)
                                    .test_support();
                                (label.into_any_element(), None, None)
                            }
                        };
                        h_flex()
                            .id("pane-bar")
                            .test_support()
                            .min_h(ink::scaled(26.))
                            .px(ink::scaled(14.))
                            .gap_2()
                            .text_size(ink::scaled(12.))
                            .text_color(rgb(tones.file))
                            .child(label)
                            .child(name_field(input, message, cx))
                            .when_some(on_clash, |bar, on_clash| {
                                bar.key_context(TRANSFER_BAR).child(
                                    h_flex()
                                        .flex_none()
                                        .gap_1()
                                        .text_color(theme.muted_foreground)
                                        .child(t!("pane-on-clash"))
                                        .child(
                                            div()
                                                .text_color(theme.foreground)
                                                .child(clash_name(on_clash)),
                                        )
                                        .child(ink::key_hint("Tab", cx).ml_2()),
                                )
                            })
                            .into_any_element()
                    }
                    None => {
                        // The status is legends on the frame's bottom line, with the line
                        // showing between them: what the pane has to say and its summary on
                        // the left, the free space and the cursor's position on the right.
                        let legend = || ink::legend(cx);
                        let told = self.busy.is_some() || self.finding() || self.note.is_some();
                        ink::on_bottom_line()
                            .id("pane-status")
                            .test_support()
                            // What doesn't fit ends in "…"; the position on the right stays whole.
                            .font_family(mono)
                            .text_size(theme.mono_font_size)
                            .text_color(rgb(tones.quiet))
                            .map(|status| match &hint {
                                // While files are dragged over the pane, it says only where they'd go.
                                Some(hint) => status.child(
                                    legend().child(
                                        div()
                                            .id("pane-drop")
                                            .min_w_0()
                                            .truncate()
                                            .aria_label(hint.clone())
                                            .text_color(theme.foreground)
                                            .child(hint.clone())
                                            .test_support(),
                                    ),
                                ),
                                None => status
                                    .children(told.then(|| {
                                        legend()
                                            .overflow_hidden()
                                            .children(self.busy.as_ref().map(|busy| {
                                                div().min_w_0().truncate().child(busy.to_string())
                                            }))
                                            .children(self.finding().then(|| {
                                                let find =
                                                    t!("pane-find", text = self.find.as_str());
                                                div()
                                                    .id("pane-find")
                                                    .min_w_0()
                                                    .truncate()
                                                    .aria_label(find.clone())
                                                    .child(find)
                                                    .test_support()
                                            }))
                                            .children(self.note.clone().map(|note| {
                                                // No role, so no accessibility node of its
                                                // own: the region is the one a screen
                                                // reader meets, and it reads the note out.
                                                div()
                                                    .id("pane-note")
                                                    .min_w_0()
                                                    .truncate()
                                                    .aria_label(note.clone())
                                                    .text_color(theme.foreground)
                                                    .child(
                                                        LiveRegion::new(("said", self.notes), note)
                                                            .truncate(),
                                                    )
                                                    .test_support()
                                            }))
                                    }))
                                    // The summary and the free space take only the room the
                                    // rest leaves, so they go before what the pane says is cut.
                                    .child(
                                        h_flex()
                                            .h_full()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .child(legend().child(summary))
                                            .child(div().flex_1())
                                            .children(free.map(|free| legend().child(free))),
                                    )
                                    .child(
                                        legend().flex_none().child(
                                            div()
                                                .id("pane-position")
                                                .flex_none()
                                                .aria_label(position.clone())
                                                .child(position)
                                                .test_support(),
                                        ),
                                    ),
                            })
                            .into_any_element()
                    }
                },
            })
            .children(self.suggestion_list(cx))
            .child(drop_catcher(cx.weak_entity()))
            .children(drop_to.filter(|to| to.row.is_none()).map(|_| {
                div()
                    .id("drop-outline")
                    .test_support()
                    .absolute()
                    .top(ink::scaled(ink::LEGEND / 2.))
                    .bottom(ink::scaled(ink::LEGEND / 2.))
                    .left_0()
                    .right_0()
                    .rounded(ink::scaled(7.))
                    .border_1()
                    .border_color(accent)
            }))
    }
}

impl Pane {
    /// The row of the pane's tabs in a pane `width` wide, each named after its
    /// folder, the shown one lit with a line under it. Names too long for the
    /// row are cut down to a shared width, but not below their first few
    /// letters; past that the row scrolls, with a mark at each end that has
    /// more beyond it. The shown tab is brought into view whenever it, the
    /// tabs, their names, the width or the text size change.
    fn tab_row(
        &mut self,
        active: bool,
        width: Pixels,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let tones = ink::tones(cx);
        // Whole pixels throughout: the layout rounds to them, and fractions would add up past
        // the row's end.
        let scaled = |pixels: f32| ink::scaled_px(pixels, window).round();
        let (pad, gap, mark_gap) = (scaled(14.), scaled(16.), scaled(6.));
        let font = window.text_style().font();
        let size = ink::scaled_px(PATH_TEXT, window);
        let measure = |text: &str| text_width(window, text, font.clone(), size).ceil();
        let shortest = measure("nnnn\u{2026}");
        let mark = measure("\u{d7}");
        let close = if self.tabs.len() > 1 {
            mark + mark_gap
        } else {
            px(0.)
        };
        let names: Vec<String> = (0..self.tabs.len())
            .map(|ix| {
                tab_name(if ix == self.shown {
                    &self.dir
                } else {
                    &self.tabs[ix].dir
                })
            })
            .collect();
        let natural: Vec<Pixels> = names.iter().map(|name| measure(name)).collect();
        let least: Vec<Pixels> = natural.iter().map(|&w| w.min(shortest)).collect();
        let count = names.len() as f32;
        let viewport = (width - pad * 2.).floor();
        let room = viewport - gap * (count - 1.) - close * count;
        let widths = fit_names(&natural, &least, room);
        let starts: Vec<Pixels> = widths
            .iter()
            .scan(px(0.), |x, &w| {
                let start = *x;
                *x += w + close + gap;
                Some(start)
            })
            .collect();
        let content = starts[starts.len() - 1] + widths[widths.len() - 1] + close;
        let fit = (
            self.shown,
            self.tabs.len(),
            width,
            window.rem_size(),
            content,
        );
        if self.tab_fit != fit {
            self.tab_fit = fit;
            let (start, end) = (
                starts[self.shown],
                starts[self.shown] + widths[self.shown] + close,
            );
            let mut offset = self.tab_scroll.offset().x;
            if start + offset < px(0.) {
                offset = -start;
            } else if end + offset > viewport {
                offset = viewport - end;
            }
            let offset = offset.max(viewport - content).min(px(0.));
            self.tab_scroll.set_offset(point(offset, px(0.)));
        }
        // The end marks follow the row as laid out, which may be a pixel or two off the width
        // reckoned here.
        let offset = self.tab_scroll.offset().x;
        let more_left = offset < px(-0.5);
        let more_right = -offset < self.tab_scroll.max_offset().x - px(0.5);
        let (here, line) = if active {
            (cx.theme().foreground, cx.theme().blue)
        } else {
            (
                rgb(tones.folder_inactive).into(),
                rgb(tones.tick_inactive).into(),
            )
        };
        let surface = cx.theme().background;
        let faint = rgb(tones.faint);
        let closable = self.tabs.len() > 1;
        let more = |id: &'static str, mark: &'static str| {
            div()
                .id(id)
                .test_support()
                .absolute()
                .top_0()
                .bottom_0()
                .flex()
                .items_center()
                .px(ink::scaled(4.))
                .bg(surface)
                .text_color(faint)
                .child(mark)
        };
        let tabs = names
            .into_iter()
            .zip(widths)
            .enumerate()
            .map(|(ix, (name, width))| {
                let shown = ix == self.shown;
                let label = if shown {
                    t!("pane-tab-shown", name = name.as_str())
                } else {
                    name.clone()
                };
                let group = SharedString::from(format!("tab-{ix}"));
                div()
                    .id(("tab", ix))
                    .aria_label(label)
                    .test_support()
                    .group(group.clone())
                    .relative()
                    .flex_none()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap(mark_gap)
                    .cursor_pointer()
                    .when(shown, |tab| {
                        tab.text_color(here).child(
                            div()
                                .absolute()
                                .left_0()
                                .w(width)
                                .bottom_0()
                                .h(ink::scaled(2.))
                                .bg(line),
                        )
                    })
                    .when(!shown, |tab| tab.hover(|tab| tab.text_color(here)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.show_tab(ix, cx);
                        this.focus_handle(cx).focus(window, cx);
                    }))
                    .on_mouse_down(
                        MouseButton::Middle,
                        cx.listener(move |this, _, _, cx| this.close_tab(ix, cx)),
                    )
                    .child(div().w(width).truncate().child(name))
                    // The close mark keeps its room while hidden, so names don't move under the pointer.
                    .when(closable, |tab| {
                        tab.child(
                            div()
                                .id(("tab-close", ix))
                                .test_support()
                                .flex_none()
                                .w(mark)
                                .text_color(transparent_black())
                                .group_hover(group, |mark| mark.text_color(faint))
                                .hover(|mark| mark.text_color(here))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.close_tab(ix, cx);
                                }))
                                .child("\u{d7}"),
                        )
                    })
            });
        div()
            .relative()
            .flex_none()
            .h(ink::scaled(24.))
            .px(pad)
            .child(
                h_flex()
                    .id("tabs")
                    .test_support()
                    .size_full()
                    .gap(gap)
                    .overflow_x_scroll()
                    .track_scroll(&self.tab_scroll)
                    .text_size(ink::scaled(PATH_TEXT))
                    .text_color(rgb(tones.quiet))
                    .children(tabs),
            )
            .when(more_left, |row| {
                row.child(more("tabs-more-left", "\u{2039}").left_0())
            })
            .when(more_right, |row| {
                row.child(more("tabs-more-right", "\u{203a}").right_0())
            })
    }

    /// The folders the typed path could be heading for, listed under the path
    /// bar; `None` while there are none.
    fn suggestion_list(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let tones = ink::tones(cx);
        let go_to = self.go_to.as_ref()?;
        if go_to.suggestions.is_empty() {
            return None;
        }
        let more = go_to.suggestions.len().saturating_sub(SUGGESTIONS);
        let row = || h_flex().h(ink::scaled(ROW_HEIGHT)).px(ink::scaled(10.));
        Some(
            v_flex()
                .id("suggestions")
                .occlude()
                .absolute()
                .top(ink::scaled((ink::LEGEND + GO_TO_FIELD) / 2. + 2.))
                .left(ink::scaled(8.))
                .right(ink::scaled(8.))
                .py(ink::scaled(4.))
                .rounded(ink::scaled(4.))
                .border_1()
                .border_color(rgb(tones.frame))
                .bg(rgb(tones.field))
                .text_size(ink::scaled(12.))
                .text_color(rgb(tones.file))
                .children(go_to.suggestions.iter().take(SUGGESTIONS).enumerate().map(
                    |(ix, name)| {
                        row()
                            .id(("suggestion", ix))
                            .aria_label(name.clone())
                            .test_support()
                            .cursor_pointer()
                            .when(go_to.picked == Some(ix), |row| {
                                row.bg(rgb(tones.cursor)).text_color(rgb(tones.bright))
                            })
                            .child(name.clone())
                            .child(
                                div()
                                    .text_color(rgb(tones.faint))
                                    .child(MAIN_SEPARATOR.to_string()),
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if let Some(go_to) = &mut this.go_to {
                                    go_to.picked = Some(ix);
                                }
                                this.confirm_go_to(window, cx);
                            }))
                    },
                ))
                .when(more > 0, |list| {
                    list.child(
                        row()
                            .text_color(rgb(tones.faint))
                            .child(t!("pane-more", count = more)),
                    )
                }),
        )
    }
}

/// The widths of the Size and Modified columns, paddings included: room for
/// the widest size and date, or for the header and its sort arrow where that's
/// wider, in the fonts and at the size the window draws them.
fn column_widths(window: &Window, cx: &App) -> (Pixels, Pixels) {
    let scaled = |pixels: f32| ink::scaled_px(pixels, window);
    let label = window.text_style().font();
    let theme = cx.theme();
    let figures = Font {
        family: theme.mono_font_family.clone(),
        ..label.clone()
    };
    let header = |name: &str| {
        text_width(window, name, label.clone(), scaled(HEADER_TEXT))
            + window.rem_size() * 0.25
            + text_width(window, "▼", label.clone(), scaled(ARROW_TEXT))
    };
    // 8 is the widest figure in most fonts; a size has at most four before its unit.
    let widest = |sample: &str| text_width(window, sample, figures.clone(), theme.mono_font_size);
    let size = widest("8888.8M").max(header("SIZE"));
    let modified = widest("88-88 88:88").max(header("MODIFIED"));
    (size + scaled(8.), modified + scaled(6. + 14.))
}

/// The width of the vim keys' gutter for a folder of `count` items: room for
/// as many digits as `count` has, and at least two, in the figures' font.
fn gutter_width(count: usize, window: &Window, cx: &App) -> Pixels {
    let theme = cx.theme();
    let figures = Font {
        family: theme.mono_font_family.clone(),
        ..window.text_style().font()
    };
    let digits = count.to_string().len().max(2);
    text_width(window, &"8".repeat(digits), figures, theme.mono_font_size)
}

/// The widths tab names with `natural` widths get in `room`: their own when
/// they all fit; otherwise the longest are cut down to one shared width, but
/// none below its `least`, so the row may still need more than `room`.
fn fit_names(natural: &[Pixels], least: &[Pixels], room: Pixels) -> Vec<Pixels> {
    let total = |cap: Pixels| {
        natural
            .iter()
            .zip(least)
            .fold(px(0.), |sum, (&w, &l)| sum + w.min(cap).max(l))
    };
    let longest = natural.iter().copied().fold(px(0.), Pixels::max);
    // The shared width is found by halving: the widest that still fits.
    let (mut fits, mut too_wide) = (px(0.), longest + px(1.));
    for _ in 0..24 {
        let cap = (fits + too_wide) / 2.;
        if total(cap) <= room {
            fits = cap;
        } else {
            too_wide = cap;
        }
    }
    natural
        .iter()
        .zip(least)
        .map(|(&w, &l)| w.min(fits.floor()).max(l))
        .collect()
}

/// The name a tab on `dir` goes by: the path bar's last part.
pub(crate) fn tab_name(dir: &Path) -> String {
    path_parts(dir)
        .pop()
        .map(|(name, _)| name)
        .unwrap_or_default()
}

/// Whether opening `entry` goes into it as into a folder: a folder, or an
/// archive spud can read.
fn goes_in(entry: &Entry) -> bool {
    entry.is_dir || archive::Format::of(&entry.name).is_some()
}

/// The innermost archive the place `dir` is inside, as spud shows it, or the
/// outermost when an archive on the way to it can't be read; `None` outside
/// archives. May read the archives on the way.
fn archive_of(dir: &Path) -> Option<PathBuf> {
    let (outermost, _) = archive::boundary(dir)?;
    Some(archive::shown_archive(dir).unwrap_or(outermost))
}

/// The nearest folder above `dir` that's still there, or the home folder.
fn nearest_existing_parent(dir: &Path) -> Option<PathBuf> {
    dir.ancestors()
        .skip(1)
        .find(|a| a.is_dir())
        .map(Path::to_path_buf)
        .or_else(std::env::home_dir)
}

/// The parts of `dir` as the path bar shows them, outermost first, each with
/// the folder it stands for: the home folder is `~`, a Windows drive or
/// network share is one part, and the root of a Unix path is an empty part
/// (so the separator after it draws the leading slash) unless it is the
/// whole path.
fn path_parts(dir: &Path) -> Vec<(String, PathBuf)> {
    let home = std::env::home_dir().filter(|home| dir.starts_with(home));
    let mut parts = Vec::new();
    let mut at = PathBuf::new();
    if let Some(home) = &home {
        at.clone_from(home);
        parts.push(("~".to_string(), home.clone()));
    }
    let rest = home
        .as_ref()
        .map_or(dir, |home| dir.strip_prefix(home).unwrap_or(dir));
    for part in rest.components() {
        at.push(part);
        match part {
            // The drive or share before it stands for its root.
            Component::RootDir if cfg!(windows) => {
                if let Some((_, path)) = parts.last_mut() {
                    path.clone_from(&at);
                }
            }
            Component::RootDir => parts.push((String::new(), at.clone())),
            part => parts.push((part.as_os_str().to_string_lossy().into_owned(), at.clone())),
        }
    }
    if let [(only, _)] = parts.as_mut_slice()
        && only.is_empty()
    {
        *only = MAIN_SEPARATOR.to_string();
    }
    parts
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

/// What a text field says next to it about the text typed.
enum Message {
    /// Why Enter won't act on it.
    Problem(String),
    /// Something worth knowing before pressing Enter.
    Note(String),
}

/// A text field for a file or folder name, a path or a password, with
/// `message` next to it.
fn name_field(input: &Entity<InputState>, message: Option<Message>, cx: &App) -> Div {
    let theme = cx.theme();
    h_flex()
        .key_context(FIELD)
        .flex_1()
        .gap_2()
        .child(div().flex_1().child(ink::field(input, cx)))
        .children(message.map(|message| {
            let (id, color, text) = match message {
                Message::Problem(text) => ("name-problem", theme.danger, text),
                Message::Note(text) => ("field-note", theme.muted_foreground, text),
            };
            div()
                .id(id)
                .aria_label(text.clone())
                .flex_none()
                .text_color(color)
                .child(text)
                .test_support()
        }))
}

/// The label in front of the copy or move bar, such as "Copy 3 items to".
fn transfer_label(how: Transfer, sources: &[PathBuf]) -> String {
    let what = match sources {
        [one] => file_name(one),
        many => t!("pane-items", count = many.len()),
    };
    match how {
        Transfer::Copy => t!("pane-copy-to", what = what),
        Transfer::Move => t!("pane-move-to", what = what),
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn clash_name(on_clash: Clash) -> String {
    t!(match on_clash {
        Clash::Ask => "pane-clash-ask",
        Clash::Skip => "pane-clash-skip",
        Clash::Overwrite => "pane-clash-overwrite",
        Clash::OverwriteOlder => "pane-clash-overwrite-older",
        Clash::KeepBoth => "pane-clash-keep-both",
    })
}

/// What the copy or move bar says about the path typed in `input`.
fn transfer_message(
    input: &Entity<InputState>,
    sources: &[PathBuf],
    dir: &Path,
    cx: &App,
) -> Option<Message> {
    let to = input.read(cx).value();
    if to.is_empty() {
        return None;
    }
    match transfer::check(sources, &transfer::destinations(sources, dir, &to)) {
        Err(problem) => Some(Message::Problem(problem)),
        Ok(note) => note.map(Message::Note),
    }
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

fn prompt_text(prompt: &Prompt) -> (String, String) {
    match prompt {
        Prompt::DeletePermanently(paths) => (
            t!("ask-delete-permanently", what = what(paths)),
            t!("ask-delete-permanently-keys"),
        ),
        Prompt::NoBin { paths, .. } => {
            (t!("ask-no-bin", what = what(paths)), t!("ask-no-bin-keys"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // `gpui_kit::*` brings GPUI's `test` macro into scope; the expansion of
    // `#[gpui_kit::test]` needs the built-in `#[test]` instead.
    use crate::{clipboard::Held, fonts::tests::with_fonts, workspace::Workspace};
    use core::prelude::v1::test;
    use gpui_kit::test::{TestQueryExt, TestWindowExt};
    use spud_core::settings::{BUNDLED_FONT, LINE_NUMBERS};
    use spud_core::{
        drives::{Details, Kind, Space, Volume},
        settings::{Settings, short_path},
        state::{Start, State},
    };
    use std::{collections::HashMap, fs};

    mod language;
    mod menu;
    mod update;
    mod vim;

    /// The General page's rows: `rows`, then the menu bar's switch where the
    /// window draws the menu bar (not on the Mac, whose menu bar is the system's),
    /// then the language.
    fn general(rows: [&'static str; 3]) -> Vec<&'static str> {
        let mut rows = rows.to_vec();
        if !cfg!(target_os = "macos") {
            rows.push("Show the menu bar: on");
        }
        rows.push("Language: System");
        rows
    }

    /// What the UI should call the place deleted items go to here.
    #[cfg(any(windows, target_os = "linux"))]
    const BIN: &str = if cfg!(windows) {
        "Recycle Bin"
    } else {
        "Trash"
    };

    /// A folder whose listing is `dir`, `a.txt` .. `e.txt` (rows 0..=5); `dir` holds `inner.txt`.
    fn sample_dir(name: &str) -> PathBuf {
        sample_dir_in(&std::env::temp_dir(), name)
    }

    /// A fresh [`sample_dir`] in `parent`.
    fn sample_dir_in(parent: &Path, name: &str) -> PathBuf {
        let root = parent.join(format!("spud-pane-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("dir")).unwrap();
        fs::write(root.join("dir").join("inner.txt"), "").unwrap();
        for file in ["a", "b", "c", "d", "e"] {
            fs::write(root.join(format!("{file}.txt")), "").unwrap();
        }
        root
    }

    /// A tab on `dir` in the default order, with no cursor item.
    fn tab_state(dir: &Path) -> PaneState {
        PaneState {
            dir: dir.to_path_buf(),
            sort: Sort::default(),
            cursor: None,
        }
    }

    /// A pane's only tab, `tab`.
    fn one(tab: PaneState) -> PaneTabs {
        PaneTabs {
            tabs: vec![tab],
            shown: 0,
        }
    }

    /// A workspace whose left pane has a tab on each of `count` folders with
    /// 40-letter names, made in a fresh sample folder, showing the first.
    fn open_long_tabs<'a>(cx: &'a mut TestAppContext, name: &str, count: usize) -> Ui<'a> {
        let dir = sample_dir(name);
        let tabs: Vec<PaneState> = (0..count)
            .map(|ix| {
                let folder = dir.join(format!("{ix:02}-a-folder-name-forty-letters-long-xxxxx"));
                fs::create_dir(&folder).unwrap();
                tab_state(&folder)
            })
            .collect();
        let mut other = dir.clone().into_os_string();
        other.push("-to");
        let other = PathBuf::from(other);
        let _ = fs::remove_dir_all(&other);
        fs::create_dir_all(&other).unwrap();
        let start = Start {
            panes: [PaneTabs { tabs, shown: 0 }, one(tab_state(&other))],
            focused: 0,
            window: None,
            hidden_update: None,
        };
        Ui::open_started(cx, dir, other, start, false, "")
    }

    /// A workspace window whose left pane, focused, is the one under test.
    /// Both panes' folders are removed when it's dropped.
    struct Ui<'a> {
        cx: &'a mut TestAppContext,
        window: AnyWindowHandle,
        pane: Entity<Pane>,
        dir: PathBuf,
        /// The right pane, the default destination of copies and moves.
        other_pane: Entity<Pane>,
        other: PathBuf,
        /// The settings folder, a scratch one next to `dir`.
        config: PathBuf,
        workspace: Entity<crate::workspace::Workspace>,
    }

    impl Drop for Ui<'_> {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
            let _ = fs::remove_dir_all(&self.other);
            let _ = fs::remove_dir_all(&self.config);
        }
    }

    /// A fresh [`sample_dir`] on a drive without a Recycle Bin: the temp
    /// folder reached through its drive's admin share, a network path.
    #[cfg(windows)]
    fn without_bin(name: &str) -> PathBuf {
        let path = sample_dir(name);
        let path = path.to_str().unwrap();
        PathBuf::from(format!(r"\\localhost\{}${}", &path[..1], &path[2..]))
    }

    /// A fresh [`sample_dir`] on a mount without a trash of its own.
    #[cfg(target_os = "linux")]
    fn without_bin(name: &str) -> PathBuf {
        sample_dir_in(&no_trash_scratch(), name)
    }

    /// A folder the user owns on a mount whose root only root can write, so
    /// it has no trash of its own; the tests that need it fail without it.
    #[cfg(target_os = "linux")]
    fn no_trash_scratch() -> PathBuf {
        let mounts = fs::read_to_string("/proc/mounts").unwrap_or_default();
        let scratch = PathBuf::from("/srv/spud-notrash/scratch");
        assert!(
            mounts.contains(" /srv/spud-notrash ") && scratch.is_dir(),
            "missing test fixture /srv/spud-notrash, a mount without a trash; make it once with:\n\
             sudo mkdir -p /srv/spud-notrash/scratch && sudo chown $USER: /srv/spud-notrash/scratch \
             && echo '/srv/spud-notrash /srv/spud-notrash none bind 0 0' | sudo tee -a /etc/fstab \
             && sudo systemctl daemon-reload && sudo mount /srv/spud-notrash"
        );
        scratch
    }

    /// An empty sparse file of 15 TiB at `path`: bigger than any Recycle Bin
    /// on a drive up to that size, yet taking no space.
    #[cfg(windows)]
    fn huge_file(path: &Path) {
        use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
        use windows_sys::Win32::{System::IO::DeviceIoControl, System::Ioctl::FSCTL_SET_SPARSE};
        let file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .share_mode(0)
            .open(path)
            .unwrap();
        let ok = unsafe {
            DeviceIoControl(
                file.as_raw_handle(),
                FSCTL_SET_SPARSE,
                std::ptr::null(),
                0,
                std::ptr::null_mut(),
                0,
                &mut 0,
                std::ptr::null_mut(),
            )
        };
        assert_ne!(ok, 0, "{}", std::io::Error::last_os_error());
        file.set_len(15 << 40).unwrap();
    }

    /// Empties the Recycle Bin of items deleted from one test folder, even when the test fails.
    struct BinCleanup(PathBuf);

    #[cfg(not(target_os = "macos"))]
    impl Drop for BinCleanup {
        fn drop(&mut self) {
            let _ = trash::os_limited::purge_all(binned_items(&self.0));
        }
    }

    #[cfg(target_os = "macos")]
    impl Drop for BinCleanup {
        fn drop(&mut self) {
            for (_, at) in binned_items(&self.0) {
                let _ = fs::remove_dir_all(&at).or_else(|_| fs::remove_file(&at));
            }
        }
    }

    /// The bin's items deleted from a folder named like `dir`.
    #[cfg(not(target_os = "macos"))]
    fn binned_items(dir: &Path) -> Vec<trash::TrashItem> {
        trash::os_limited::list()
            .unwrap()
            .into_iter()
            .filter(|item| item.original_parent.file_name() == dir.file_name())
            .collect()
    }

    /// The Trash's items deleted from a folder named like `dir`, by this
    /// process (macOS has no API to list the Trash): each one's old path and
    /// its path in the Trash.
    #[cfg(target_os = "macos")]
    fn binned_items(dir: &Path) -> Vec<(PathBuf, PathBuf)> {
        spud_core::recycle::trashed()
            .into_iter()
            .filter(|(from, _)| from.parent().and_then(Path::file_name) == dir.file_name())
            .collect()
    }

    /// The names of the bin's items deleted from a folder named like `dir`, sorted.
    fn binned_names(dir: &Path) -> Vec<String> {
        #[cfg(not(target_os = "macos"))]
        let names = binned_items(dir).into_iter().map(|item| item.name);
        #[cfg(target_os = "macos")]
        let names = binned_items(dir)
            .into_iter()
            .filter_map(|(from, _)| from.file_name().map(ToOwned::to_owned));
        let mut names: Vec<String> = names
            .map(|name| name.to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    impl<'a> Ui<'a> {
        /// Opens a focused pane on a fresh sample folder and waits for its listing.
        fn open(cx: &'a mut TestAppContext, name: &str) -> Self {
            Self::open_in(cx, sample_dir(name))
        }

        /// Opens a focused pane on `dir` and waits for its listing.
        /// Opens a focused pane on `dir`, with an empty folder in the right pane.
        fn open_in(cx: &'a mut TestAppContext, dir: PathBuf) -> Self {
            Self::open_in_set(cx, dir, "")
        }

        /// [`Ui::open_in`] with the settings file holding `settings` from the start.
        fn open_in_set(cx: &'a mut TestAppContext, dir: PathBuf, settings: &str) -> Self {
            let mut other = dir.clone().into_os_string();
            other.push("-to");
            let other = PathBuf::from(other);
            let _ = fs::remove_dir_all(&other);
            fs::create_dir_all(&other).unwrap();
            Self::open_pair_set(cx, dir, other, settings)
        }

        /// Opens a workspace on `dir` and `other`, focuses `dir`'s pane and waits for the listings.
        fn open_pair(cx: &'a mut TestAppContext, dir: PathBuf, other: PathBuf) -> Self {
            Self::open_pair_set(cx, dir, other, "")
        }

        /// [`Ui::open_pair`] with the settings file holding `settings` from the start.
        fn open_pair_set(
            cx: &'a mut TestAppContext,
            dir: PathBuf,
            other: PathBuf,
            settings: &str,
        ) -> Self {
            let start = Start {
                panes: [dir.clone(), other.clone()].map(|dir| one(tab_state(&dir))),
                focused: 0,
                window: None,
                hidden_update: None,
            };
            Self::open_started(cx, dir, other, start, false, settings)
        }

        /// Opens a workspace on `dir` and `other` as `start` says; with
        /// `remembering`, what spud remembers goes to `state.toml` in the
        /// scratch settings folder. The settings file there holds `settings`,
        /// or is missing when that's empty.
        fn open_started(
            cx: &'a mut TestAppContext,
            dir: PathBuf,
            other: PathBuf,
            start: Start,
            remembering: bool,
            settings: &str,
        ) -> Self {
            // Copies extracted from archives go to a scratch folder rather than the user's cache
            // folder; what earlier runs left there is cleared once per process.
            static SESSION_ROOT: std::sync::Once = std::sync::Once::new();
            SESSION_ROOT.call_once(|| {
                archive::set_session_root(std::env::temp_dir().join("spud-tests"));
                archive::clear_stale_temp();
            });
            // The panes' watch threads wake them from outside the test's scheduler.
            cx.executor().allow_parking();
            let mut config = dir.clone().into_os_string();
            config.push("-config");
            let config = PathBuf::from(config);
            let _ = fs::remove_dir_all(&config);
            if !settings.is_empty() {
                fs::create_dir_all(&config).unwrap();
                fs::write(config.join("settings.toml"), settings).unwrap();
            }
            let state_file = remembering.then(|| config.join("state.toml"));
            let opened = cx.update(|cx| {
                gpui_kit::init(cx);
                crate::theme::init(cx);
                Store::init(Some(config.clone()), cx);
                crate::language::follow(cx);
                crate::theme::follow_settings(cx);
                crate::settings_screen::bind_keys(cx);
                bind_keys(cx);
                crate::workspace::bind_keys(cx);
                crate::jobs::bind_keys(cx);
                crate::viewer::bind_keys(cx);
                crate::compare::bind_keys(cx);
                crate::rename_list::bind_keys(cx);
                crate::keys::follow(cx);
                let options = WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: Point::default(),
                        size: size(px(1000.), px(400.)),
                    })),
                    ..Default::default()
                };
                gpui_kit::open_window(options, cx, |window, cx| {
                    cx.new(|cx| Workspace::new(start, state_file, window, cx))
                })
            });
            let (window, workspace) = cx.foreground_executor().block_test(opened).unwrap();
            cx.run_until_parked();
            let [pane, other_pane] = cx.read(|cx| workspace.read(cx).panes.clone());
            Self {
                cx,
                window,
                pane,
                dir,
                other_pane,
                other,
                config,
                workspace,
            }
        }

        fn exists(&self, name: &str) -> bool {
            self.dir.join(name).exists()
        }

        /// Names of the items from this folder that are in the Recycle Bin, sorted.
        fn binned(&self) -> Vec<String> {
            binned_names(&self.dir)
        }

        /// Presses each space-separated key in turn.
        fn press(&mut self, keys: &str) -> &mut Self {
            self.cx
                .update_window(self.window, |_, window, cx| {
                    for key in keys.split_whitespace() {
                        window.press(key, cx);
                    }
                })
                .unwrap();
            self.cx.run_until_parked();
            self
        }

        /// Presses each space-separated key in turn without letting background
        /// work run, so jobs started by the keys haven't run yet afterwards.
        fn press_now(&mut self, keys: &str) -> &mut Self {
            self.cx
                .update_window(self.window, |_, window, cx| {
                    for key in keys.split_whitespace() {
                        window.press(key, cx);
                    }
                })
                .unwrap();
            self
        }

        /// Lets background work, such as jobs, run until nothing is left to do.
        fn wait(&mut self) -> &mut Self {
            self.cx.run_until_parked();
            self
        }

        /// Gives the panes' watches time to start, so a change made next
        /// reaches them as a change, not as part of their first listing.
        fn watching(&mut self) -> &mut Self {
            for _ in 0..25 {
                self.cx.executor().advance_clock(BATCH);
                self.cx.run_until_parked();
                std::thread::sleep(Duration::from_millis(20));
            }
            self
        }

        /// Lets the panes hear of changes made to their folders from outside
        /// spud, until `done` holds or 5 s pass; whether it came to hold.
        fn until(&mut self, done: impl FnMut(&mut Self) -> bool) -> bool {
            self.until_within(Duration::from_secs(5), done)
        }

        /// [`Ui::until`], giving up after `limit`.
        fn until_within(
            &mut self,
            limit: Duration,
            mut done: impl FnMut(&mut Self) -> bool,
        ) -> bool {
            let start = Instant::now();
            while start.elapsed() < limit {
                self.cx.executor().advance_clock(BATCH);
                self.cx.run_until_parked();
                if done(self) {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            false
        }

        /// Whether the element with `id` is on screen.
        fn shows(&mut self, id: &'static str) -> bool {
            self.cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    window.try_find(id).is_some()
                })
                .unwrap()
        }

        /// What the jobs drawer's row `ix` says about its job.
        fn job(&mut self, ix: usize) -> String {
            self.cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    let row = window.find(("job", ix));
                    row.label().unwrap_or_default().to_string()
                })
                .unwrap()
        }

        /// What row `ix` of the open command palette says, if it shows.
        fn command(&mut self, ix: usize) -> Option<String> {
            self.cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    let row = window.try_find(("command", ix))?;
                    Some(row.label().unwrap_or_default().to_string())
                })
                .unwrap()
        }

        /// What row `ix` of the open conflict list says, if it shows.
        fn conflict(&mut self, ix: usize) -> Option<String> {
            self.cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    let row = window.try_find(("conflict", ix))?;
                    Some(row.label().unwrap_or_default().to_string())
                })
                .unwrap()
        }

        /// The text of `name` in the right pane's folder; empty if it isn't there.
        fn other_says(&self, name: &str) -> String {
            fs::read_to_string(self.other.join(name)).unwrap_or_default()
        }

        /// What the status bar says about the last thing done; empty if nothing.
        fn note(&mut self) -> String {
            self.cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    let note = window.try_find("pane-note")?;
                    Some(note.label().unwrap_or_default().to_string())
                })
                .unwrap()
                .unwrap_or_default()
        }

        /// The question in the pane's bottom bar; empty if there is none.
        fn prompt(&mut self) -> String {
            self.cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    let prompt = window.try_find("pane-prompt")?;
                    Some(prompt.label().unwrap_or_default().to_string())
                })
                .unwrap()
                .unwrap_or_default()
        }

        /// What the clipboard holds.
        fn clipboard(&self) -> Held {
            crate::clipboard::HELD.with_borrow(Held::clone)
        }

        /// Puts `held` on the clipboard, as another app would.
        fn set_clipboard(&self, held: Held) {
            crate::clipboard::HELD.set(held);
        }

        /// The names of the rows shown dimmed as cut, in either pane.
        fn cut_rows(&mut self) -> Vec<String> {
            self.cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    window
                        .elements()
                        .iter()
                        .filter_map(|e| Some(e.label()?.strip_suffix(" (cut)")?.to_owned()))
                        .collect()
                })
                .unwrap()
        }

        /// Where the element with `id` is drawn, in whichever view drew it first.
        fn bounds_of(&mut self, id: impl Into<ElementId>) -> Option<Bounds<Pixels>> {
            let id = id.into();
            self.cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    window
                        .elements()
                        .iter()
                        .find(|e| e.path().last() == Some(&id))
                        .map(|e| e.bounds())
                })
                .unwrap()
        }

        /// Which of the footer's hints are shown, by their place in its list.
        fn hints(&mut self) -> Vec<usize> {
            (0..5)
                .filter(|&n| self.bounds_of(("hint", n)).is_some())
                .collect()
        }

        /// Which of the left pane's columns are shown: 0 Name, 1 Size, 2 Modified.
        fn columns(&mut self) -> Vec<usize> {
            (0..3)
                .filter(|&n| self.left_bounds(("sort-by", n)).is_some())
                .collect()
        }

        /// Makes the window `width` wide, keeping its height.
        fn resize(&mut self, width: f32) -> &mut Self {
            let cx = VisualTestContext::from_window(self.window, self.cx);
            cx.simulate_resize(size(px(width), px(400.)));
            self.cx.run_until_parked();
            self
        }

        /// Sends the window to the back and brings it to the front again, as
        /// switching to another app and back does.
        fn switch_away_and_back(&mut self) -> &mut Self {
            self.switch_away().activate()
        }

        /// Sends the window to the back, as switching to another app does.
        fn switch_away(&mut self) -> &mut Self {
            let mut cx = VisualTestContext::from_window(self.window, self.cx);
            cx.deactivate_window();
            self
        }

        /// Runs Compare files from the palette: it has no key.
        fn compare(&mut self) -> &mut Self {
            self.press("secondary-shift-p")
                .type_text("compare files")
                .press("enter")
        }

        /// The line of the second file at the top of the compare view.
        fn top_compared_line(&mut self) -> Option<usize> {
            let top = self.bounds_of("compare-title")?.bottom();
            self.cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    let elements = window.elements();
                    let lines = elements.iter().filter_map(|e| {
                        let line = e.label()?.strip_prefix("Select Modified line ")?;
                        Some((e.bounds().top(), line.parse().ok()?))
                    });
                    let shown = lines.filter(|(y, _)| *y >= top);
                    shown
                        .min_by(|a, b| a.0.partial_cmp(&b.0).unwrap())
                        .map(|(_, line)| line)
                })
                .unwrap()
        }

        /// What the viewer's header says; empty while it's closed.
        fn viewer_title(&mut self) -> String {
            self.label_of("viewer-title")
        }

        /// The accessible label of the left pane's element with `id`, which both
        /// panes draw; empty if it isn't shown.
        fn left(&mut self, id: impl Into<ElementId>) -> String {
            let id = id.into();
            self.cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    let elements = window.elements();
                    let drawn = elements.iter().filter(|e| e.path().last() == Some(&id));
                    let left = drawn.min_by(|a, b| {
                        let x = |e: &gpui_kit::test::ElementSnapshot| e.bounds().origin.x;
                        x(a).partial_cmp(&x(b)).unwrap()
                    })?;
                    Some(left.label().unwrap_or_default().to_string())
                })
                .unwrap()
                .unwrap_or_default()
        }

        /// The accessible label of the element with `id`; empty if it isn't shown.
        fn label_of(&mut self, id: &'static str) -> String {
            self.cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    let found = window.try_find(id)?;
                    Some(found.label().unwrap_or_default().to_string())
                })
                .unwrap()
                .unwrap_or_default()
        }

        /// The text the viewer shows of `name`, if it shows it as text.
        fn viewer_text(&mut self, name: &str) -> Option<String> {
            self.cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    let text = window.try_find_by_label(&format!("Text of {name}"))?;
                    Some(text.value().unwrap_or_default().to_string())
                })
                .unwrap()
        }

        /// How far from its left edge the viewer's text starts, past its line numbers if any.
        fn text_start(&mut self) -> Option<Pixels> {
            let workspace = self.workspace.clone();
            self.cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    let (viewer, _) = workspace.read(cx).viewer.clone()?;
                    viewer.read(cx).text_start(cx)
                })
                .unwrap()
        }

        /// The rows of the viewer's card, as "Key: value", then its note.
        fn card(&mut self) -> Vec<String> {
            self.cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    let rows = (0usize..).map_while(|ix| window.try_find(("card", ix)));
                    rows.chain(window.try_find("card-note"))
                        .map(|e| e.label().unwrap_or_default().to_string())
                        .collect()
                })
                .unwrap()
        }

        /// The text drawn on screen.
        fn painted(&mut self) -> Vec<String> {
            self.cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    gpui_kit::base::test_support::texts(window)
                        .into_iter()
                        .filter(|t| t.visible())
                        .map(|t| t.text().to_owned())
                        .collect()
                })
                .unwrap()
        }

        /// Clicks the window's close button; true if the window closed.
        fn close_window(&mut self) -> bool {
            VisualTestContext::from_window(self.window, self.cx).simulate_close()
        }

        /// Types `text` into whatever has focus.
        fn type_text(&mut self, text: &str) -> &mut Self {
            self.cx
                .update_window(self.window, |_, window, cx| window.input(text, cx))
                .unwrap();
            self.cx.run_until_parked();
            self
        }

        /// The names in the rename list; empty while it's closed.
        fn names(&mut self) -> String {
            self.cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    let list = window.try_find_by_label("New names")?;
                    Some(list.value().unwrap_or_default().to_string())
                })
                .unwrap()
                .unwrap_or_default()
        }

        /// Whether a name field is showing why the typed name can't be used.
        fn shows_problem(&mut self) -> bool {
            self.cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    window.try_find("name-problem").is_some()
                })
                .unwrap()
        }

        /// Whether a name field is showing a note about what Enter will do.
        fn shows_note(&mut self) -> bool {
            self.cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    window.try_find("field-note").is_some()
                })
                .unwrap()
        }

        /// File names an operation in the right pane would act on right now.
        fn other_targets(&mut self) -> Vec<String> {
            self.cx.update(|cx| {
                self.other_pane
                    .read(cx)
                    .targets(cx)
                    .iter()
                    .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
                    .collect()
            })
        }

        /// `parts` joined into a path inside the right pane's folder, ending in a separator.
        fn other_folder(&self, parts: &[&str]) -> String {
            let path = parts
                .iter()
                .fold(self.other.clone(), |p, part| p.join(part));
            format!("{}{}", path.display(), std::path::MAIN_SEPARATOR)
        }

        /// Names in the pane's folder as they are on disk, sorted.
        fn names_on_disk(&self) -> Vec<String> {
            let mut names: Vec<String> = fs::read_dir(&self.dir)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }

        /// Where the left pane's element with `id` is drawn, if it is.
        fn left_bounds(&mut self, id: impl Into<ElementId>) -> Option<Bounds<Pixels>> {
            let pane = self.pane.entity_id();
            self.bounds_in(pane, id)
        }

        /// Where the element with `id` drawn by the pane `pane` is.
        fn bounds_in(
            &mut self,
            pane: EntityId,
            id: impl Into<ElementId>,
        ) -> Option<Bounds<Pixels>> {
            let id = id.into();
            // An element's id path runs through the view that drew it.
            let pane = ElementId::View(pane);
            self.cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    window
                        .elements()
                        .iter()
                        .find(|e| e.path().last() == Some(&id) && e.path().contains(&pane))
                        .map(|e| e.bounds())
                })
                .unwrap()
        }

        /// Clicks the left mouse button at `at`.
        fn click_at(&mut self, at: Point<Pixels>) -> &mut Self {
            self.click_button_at(at, MouseButton::Left)
        }

        /// Clicks the middle mouse button at `at`.
        fn middle_click_at(&mut self, at: Point<Pixels>) -> &mut Self {
            self.click_button_at(at, MouseButton::Middle)
        }

        /// Right-clicks at `at` and gives the items of the menu that opens.
        fn menu_at(&mut self, at: Point<Pixels>) -> Vec<String> {
            self.click_button_at(at, MouseButton::Right);
            self.menu_items()
        }

        /// The items of the open menu.
        fn menu_items(&mut self) -> Vec<String> {
            self.cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    let items = window.within("popup-menu").find_all_by_role(Role::MenuItem);
                    items
                        .iter()
                        .filter_map(|item| item.label().map(str::to_owned))
                        .collect()
                })
                .unwrap()
        }

        /// The items of the open menu that are greyed out.
        fn disabled_items(&mut self) -> Vec<String> {
            self.cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    let items = window.within("popup-menu").find_all_by_role(Role::MenuItem);
                    items
                        .iter()
                        .filter(|item| item.disabled() == Some(true))
                        .filter_map(|item| item.label().map(str::to_owned))
                        .collect()
                })
                .unwrap()
        }

        /// Right-clicks row `ix` and gives the items of the menu that opens.
        fn menu_on(&mut self, ix: usize) -> Vec<String> {
            let row = self.left_bounds(("row", ix)).unwrap();
            self.menu_at(row.center())
        }

        /// Picks `label` in the open right-click menu.
        fn pick(&mut self, label: &str) -> &mut Self {
            let at = self
                .cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    window
                        .within("popup-menu")
                        .find_by_label(label)
                        .bounds()
                        .center()
                })
                .unwrap();
            self.click_at(at)
        }

        /// Clicks `button` at `at`.
        fn click_button_at(&mut self, at: Point<Pixels>, button: MouseButton) -> &mut Self {
            self.cx
                .update_window(self.window, |_, window, cx| {
                    let none = Modifiers::default();
                    window.dispatch_event(
                        PlatformInput::MouseDown(MouseDownEvent {
                            button,
                            position: at,
                            modifiers: none,
                            click_count: 1,
                            first_mouse: false,
                        }),
                        cx,
                    );
                    window.dispatch_event(
                        PlatformInput::MouseUp(MouseUpEvent {
                            button,
                            position: at,
                            modifiers: none,
                            click_count: 1,
                        }),
                        cx,
                    );
                })
                .unwrap();
            self.cx.run_until_parked();
            self
        }

        /// The labels of the tabs the pane `pane` draws, in order; empty
        /// when it draws no tab row.
        fn tabs_in(&mut self, pane: EntityId) -> Vec<String> {
            let view = ElementId::View(pane);
            self.cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    let elements = window.elements();
                    (0usize..)
                        .map_while(|ix| {
                            let id = ElementId::from(("tab", ix));
                            let tab = elements.iter().find(|e| {
                                e.path().last() == Some(&id) && e.path().contains(&view)
                            })?;
                            Some(tab.label().unwrap_or_default().to_string())
                        })
                        .collect()
                })
                .unwrap()
        }

        /// The left pane's tabs, as [`Ui::tabs_in`] gives them.
        fn tabs(&mut self) -> Vec<String> {
            let pane = self.pane.entity_id();
            self.tabs_in(pane)
        }

        /// The right pane's tabs, as [`Ui::tabs_in`] gives them.
        fn other_tabs(&mut self) -> Vec<String> {
            let pane = self.other_pane.entity_id();
            self.tabs_in(pane)
        }

        /// Clicks tab `ix` of the pane `pane`.
        fn click_tab(&mut self, pane: EntityId, ix: usize) -> &mut Self {
            let tab = self.bounds_in(pane, ("tab", ix)).expect("tab shown");
            self.click_at(tab.center())
        }

        /// The name of the left pane's folder.
        fn name(&self) -> String {
            file_name(&self.dir)
        }

        /// Files `names` made in the right pane's folder, for a test to drag
        /// in as if from another app.
        fn files_elsewhere(&self, names: &[&str]) -> Vec<PathBuf> {
            names
                .iter()
                .map(|name| {
                    let path = self.other.join(name);
                    fs::write(&path, *name).unwrap();
                    path
                })
                .collect()
        }

        /// A spot on the left pane's row `ix`.
        fn on_row(&mut self, ix: usize) -> Point<Pixels> {
            self.left_bounds(("row", ix)).unwrap().center()
        }

        /// A spot in the left pane's empty space, below its rows.
        fn below_rows(&mut self) -> Point<Pixels> {
            let left = self.pane.entity_id();
            self.below_rows_in(left)
        }

        /// A spot in the right pane's empty space, below its rows.
        fn below_other_rows(&mut self) -> Point<Pixels> {
            let right = self.other_pane.entity_id();
            self.below_rows_in(right)
        }

        fn below_rows_in(&mut self, pane: EntityId) -> Point<Pixels> {
            let status = self.bounds_in(pane, "pane-status").unwrap();
            point(status.center().x, status.top() - px(20.))
        }

        /// Hands the window file drag events one after another, as the OS
        /// does, then lets what they started run.
        fn file_drags(&mut self, events: impl IntoIterator<Item = FileDropEvent>) -> &mut Self {
            self.cx
                .update_window(self.window, |_, window, cx| {
                    for event in events {
                        window.dispatch_event(PlatformInput::FileDrop(event), cx);
                    }
                })
                .unwrap();
            self.cx.run_until_parked();
            self
        }

        fn file_drag(&mut self, event: FileDropEvent) -> &mut Self {
            self.file_drags([event])
        }

        /// Drags the files at `paths` in from another app and holds them at `at`.
        fn hover_files(&mut self, paths: &[PathBuf], at: Point<Pixels>) -> &mut Self {
            self.file_drags(hovering(paths, at))
        }

        /// Drags the files at `paths` in from another app and lets go at `at`.
        fn drop_files(&mut self, paths: &[PathBuf], at: Point<Pixels>) -> &mut Self {
            self.file_drags(dropping(paths, at))
        }

        /// What the left pane's status line says while files are dragged
        /// over it; empty when it says nothing about a drop.
        fn drop_hint(&mut self) -> String {
            let left = self.pane.entity_id();
            self.label_in(left, "pane-drop")
        }

        /// The accessible label of the element with `id` drawn by the pane
        /// `pane`; empty if it isn't shown.
        fn label_in(&mut self, pane: EntityId, id: impl Into<ElementId>) -> String {
            let id = id.into();
            let pane = ElementId::View(pane);
            self.cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    let elements = window.elements();
                    let found = elements
                        .iter()
                        .find(|e| e.path().last() == Some(&id) && e.path().contains(&pane))?;
                    Some(found.label().unwrap_or_default().to_string())
                })
                .unwrap()
                .unwrap_or_default()
        }

        /// The left pane's cursor row.
        fn cursor_row(&mut self) -> Option<usize> {
            self.cx
                .update(|cx| self.pane.read(cx).viewable(cx).map(|(_, row)| row))
        }

        /// Drags with the mouse from `from` to `to`, holding the button.
        #[cfg(not(windows))]
        fn drag_mouse(&mut self, from: Point<Pixels>, to: Point<Pixels>) -> &mut Self {
            self.cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    let none = Modifiers::default();
                    window.dispatch_event(
                        PlatformInput::MouseDown(MouseDownEvent {
                            button: MouseButton::Left,
                            position: from,
                            modifiers: none,
                            click_count: 1,
                            first_mouse: false,
                        }),
                        cx,
                    );
                    for at in [from + point(px(0.), px(8.)), to] {
                        window.dispatch_event(
                            PlatformInput::MouseMove(MouseMoveEvent {
                                position: at,
                                pressed_button: Some(MouseButton::Left),
                                modifiers: none,
                            }),
                            cx,
                        );
                        window.render_frame(cx);
                    }
                })
                .unwrap();
            self.cx.run_until_parked();
            self
        }

        /// Brings the window to the front, as it is while in use: only then
        /// does focus leaving a field close what it belongs to.
        fn activate(&mut self) -> &mut Self {
            self.cx
                .update_window(self.window, |_, window, _| window.activate_window())
                .unwrap();
            self.cx.run_until_parked();
            self
        }

        /// Presses the left mouse button at `at` and draws a frame, as the
        /// app does before the button is let go.
        fn press_mouse(&mut self, at: Point<Pixels>) -> &mut Self {
            self.cx
                .update_window(self.window, |_, window, cx| {
                    window.dispatch_event(
                        PlatformInput::MouseDown(MouseDownEvent {
                            button: MouseButton::Left,
                            position: at,
                            modifiers: Modifiers::default(),
                            click_count: 1,
                            first_mouse: false,
                        }),
                        cx,
                    );
                    window.render_frame(cx);
                })
                .unwrap();
            self.cx.run_until_parked();
            self
        }

        /// Lets go of the mouse button at `at`.
        fn release_mouse(&mut self, at: Point<Pixels>) -> &mut Self {
            self.cx
                .update_window(self.window, |_, window, cx| {
                    window.dispatch_event(
                        PlatformInput::MouseUp(MouseUpEvent {
                            button: MouseButton::Left,
                            position: at,
                            modifiers: Modifiers::default(),
                            click_count: 1,
                        }),
                        cx,
                    );
                })
                .unwrap();
            self.cx.run_until_parked();
            self
        }

        /// Whether the left pane is outlined for files dragged over it.
        fn outlined(&mut self) -> bool {
            self.left_bounds("drop-outline").is_some()
        }

        /// The left pane's rows lit for files dragged over them.
        fn lit_for_drop(&mut self) -> Vec<usize> {
            (0..self.listed().len())
                .filter(|&ix| self.left_bounds(("drop-row", ix)).is_some())
                .collect()
        }

        /// Clicks row `ix` while holding `modifiers`.
        fn click(&mut self, ix: usize, modifiers: Modifiers) -> &mut Self {
            self.cx
                .update_window(self.window, |_, window, cx| {
                    window.click_with_modifiers(("row", ix), modifiers, cx);
                })
                .unwrap();
            self.cx.run_until_parked();
            self
        }

        /// Starts dragging row `ix` with the mouse and returns the label the
        /// drag shows at the pointer; then lets go, inside the window.
        #[cfg(not(windows))]
        fn drag_label(&mut self, ix: usize) -> String {
            self.cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    let at = window.find(("row", ix)).bounds().center();
                    let to = at + point(px(40.), px(0.));
                    let none = Modifiers::default();
                    window.dispatch_event(
                        PlatformInput::MouseDown(MouseDownEvent {
                            button: MouseButton::Left,
                            position: at,
                            modifiers: none,
                            click_count: 1,
                            first_mouse: false,
                        }),
                        cx,
                    );
                    window.dispatch_event(
                        PlatformInput::MouseMove(MouseMoveEvent {
                            position: to,
                            pressed_button: Some(MouseButton::Left),
                            modifiers: none,
                        }),
                        cx,
                    );
                    window.render_frame(cx);
                    let label = window
                        .try_find("drag-label")
                        .and_then(|l| l.label().map(str::to_owned))
                        .unwrap_or_default();
                    window.dispatch_event(
                        PlatformInput::MouseUp(MouseUpEvent {
                            button: MouseButton::Left,
                            position: to,
                            modifiers: none,
                            click_count: 1,
                        }),
                        cx,
                    );
                    window.render_frame(cx);
                    label
                })
                .unwrap()
        }

        /// The settings screen's rows as their labels say them, `Folders on top: on`.
        fn settings_rows(&mut self) -> Vec<String> {
            self.cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    (0usize..)
                        .map_while(|ix| window.try_find(("setting", ix)))
                        .map(|row| row.label().unwrap_or_default().to_string())
                        .collect()
                })
                .unwrap()
        }

        /// The settings file's text; empty when there's none.
        fn settings_file(&self) -> String {
            fs::read_to_string(self.config.join("settings.toml")).unwrap_or_default()
        }

        /// Writes the settings file by hand, as an editor would.
        fn edit_settings(&self, text: &str) {
            fs::write(self.config.join("settings.toml"), text).unwrap();
        }

        /// Where the element with `id` is drawn; it must be.
        fn label_bounds(&mut self, id: impl Into<ElementId>) -> Bounds<Pixels> {
            let id = id.into();
            self.cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    window.find(id).bounds()
                })
                .unwrap()
        }

        /// What the shown commands' rows say, in order.
        fn key_rows(&mut self) -> Vec<String> {
            self.cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    (0usize..200)
                        .filter_map(|ix| window.try_find(("key", ix)))
                        .map(|row| row.label().unwrap_or_default().to_string())
                        .collect()
                })
                .unwrap()
        }

        /// What the Keys page's fixed keys say, in order.
        fn fixed_rows(&mut self) -> Vec<String> {
            self.cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    (0usize..300)
                        .filter_map(|ix| window.try_find(("fixed", ix)))
                        .map(|row| row.label().unwrap_or_default().to_string())
                        .collect()
                })
                .unwrap()
        }

        /// What the row of the command labelled `label` says; it must be shown.
        fn key_row(&mut self, label: &str) -> String {
            let rows = self.key_rows();
            rows.iter()
                .find(|row| row.starts_with(&format!("{label}: ")))
                .unwrap_or_else(|| panic!("no {label} in {rows:?}"))
                .clone()
        }

        /// The settings screen's hint at its keys; empty when there's none.
        fn settings_hint(&mut self) -> String {
            self.cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    let hint = window.try_find("settings-hint")?;
                    Some(hint.label().unwrap_or_default().to_string())
                })
                .unwrap()
                .unwrap_or_default()
        }

        /// How many commands the settings give their own keys.
        fn own_keys(&mut self) -> usize {
            self.cx.update(|cx| Store::get(cx).keys().len())
        }

        /// Clicks the left pane's header of column `col`: 0 Name, 1 Size, 2 Modified.
        fn click_header(&mut self, col: usize) -> &mut Self {
            let header = self.left_bounds(("sort-by", col)).expect("header shown");
            self.click_at(header.center())
        }

        /// What the left pane's header of column `col` says.
        fn header(&mut self, col: usize) -> String {
            self.left(("sort-by", col))
        }

        /// The left pane's item names in the order it lists them.
        fn listed(&mut self) -> Vec<String> {
            self.cx.update(|cx| {
                let (items, _) = self.pane.read(cx).viewable(cx).unwrap_or_default();
                items
                    .iter()
                    .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
                    .collect()
            })
        }

        /// Every element with an id drawn in the window, by its id path, and
        /// where it's drawn. The paths read like `pane-note` or
        /// `settings/setting#0`, with the pane's view as `@7` where it matters.
        fn drawn(&mut self) -> HashMap<String, Bounds<Pixels>> {
            self.cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    window
                        .elements()
                        .iter()
                        .map(|e| {
                            let path: Vec<String> = e
                                .path()
                                .iter()
                                .map(|id| match id {
                                    ElementId::Name(name) => name.to_string(),
                                    ElementId::NamedInteger(name, ix) => format!("{name}#{ix}"),
                                    ElementId::Integer(ix) => ix.to_string(),
                                    ElementId::View(view) => format!("@{}", view.as_u64()),
                                    other => format!("{other:?}"),
                                })
                                // The window's frame, around everything.
                                .skip_while(|id| id != "root")
                                .skip(1)
                                .collect();
                            (path.join("/"), e.bounds())
                        })
                        .collect()
                })
                .unwrap()
        }

        /// The right pane's item names in the order it lists them.
        fn other_listed(&mut self) -> Vec<String> {
            self.cx.update(|cx| {
                let (items, _) = self.other_pane.read(cx).viewable(cx).unwrap_or_default();
                items
                    .iter()
                    .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
                    .collect()
            })
        }

        /// The names of the rows shown as hidden items, in either pane.
        fn hidden_rows(&mut self) -> Vec<String> {
            self.cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    window
                        .elements()
                        .iter()
                        .filter_map(|e| Some(e.label()?.strip_suffix(" (hidden)")?.to_owned()))
                        .collect()
                })
                .unwrap()
        }

        /// File names an operation would act on right now.
        fn targets(&mut self) -> Vec<String> {
            self.cx.update(|cx| {
                self.pane
                    .read(cx)
                    .targets(cx)
                    .iter()
                    .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
                    .collect()
            })
        }
    }

    /// The events of the files at `paths` dragged in from another app to `at`.
    fn hovering(paths: &[PathBuf], at: Point<Pixels>) -> [FileDropEvent; 2] {
        let paths = ExternalPaths(paths.iter().cloned().collect());
        [
            FileDropEvent::Entered {
                position: at,
                paths,
            },
            FileDropEvent::Pending { position: at },
        ]
    }

    /// The events of the files at `paths` dragged in from another app and dropped at `at`.
    fn dropping(paths: &[PathBuf], at: Point<Pixels>) -> [FileDropEvent; 3] {
        let [entered, pending] = hovering(paths, at);
        [entered, pending, FileDropEvent::Submit { position: at }]
    }

    /// Cmd on a Mac, Ctrl elsewhere.
    const SECONDARY: Modifiers = Modifiers {
        control: !cfg!(target_os = "macos"),
        alt: false,
        shift: false,
        platform: cfg!(target_os = "macos"),
        function: false,
    };
    const SHIFT: Modifiers = Modifiers {
        control: false,
        alt: false,
        shift: true,
        platform: false,
        function: false,
    };
    const NONE: Modifiers = Modifiers {
        control: false,
        alt: false,
        shift: false,
        platform: false,
        function: false,
    };

    #[gpui_kit::test]
    fn without_marks_operations_act_on_the_cursor_row(cx: &mut TestAppContext) {
        assert_eq!(Ui::open(cx, "cursor").press("down").targets(), ["a.txt"]);
    }

    #[gpui_kit::test]
    fn insert_marks_the_cursor_row_and_moves_down(cx: &mut TestAppContext) {
        let targets = Ui::open(cx, "insert").press("insert down insert").targets();
        assert_eq!(targets, ["dir", "b.txt"]);
    }

    #[cfg(not(target_os = "macos"))]
    #[gpui_kit::test]
    fn ctrl_space_marks_the_cursor_row_and_moves_down(cx: &mut TestAppContext) {
        let targets = Ui::open(cx, "ctrl-space")
            .press("ctrl-space down ctrl-space")
            .targets();
        assert_eq!(targets, ["dir", "b.txt"]);
    }

    #[cfg(target_os = "macos")]
    #[gpui_kit::test]
    fn shift_space_marks_the_cursor_row_and_moves_down(cx: &mut TestAppContext) {
        let targets = Ui::open(cx, "mac-mark")
            .press("shift-space down shift-space")
            .targets();
        assert_eq!(targets, ["dir", "b.txt"]);
    }

    #[cfg(target_os = "macos")]
    #[gpui_kit::test]
    fn shift_space_in_a_name_types_a_space(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "mac-field-space");
        ui.press("down f2")
            .type_text("x")
            .press("shift-space")
            .type_text("y")
            .press("enter");
        assert!(ui.exists("x y.txt"));
    }

    #[cfg(target_os = "macos")]
    #[gpui_kit::test]
    fn mac_file_keys_in_a_name_stay_in_it(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "mac-field-keys");
        ui.press("f2 cmd-backspace cmd-alt-backspace cmd-up cmd-down");
        assert_eq!(ui.prompt(), "", "no delete was asked for");
        let targets = ui.press("escape").targets();
        assert!(ui.exists("dir"));
        assert_eq!(targets, ["dir"], "still in the same folder");
    }

    #[cfg(target_os = "macos")]
    #[gpui_kit::test]
    fn cmd_down_opens_a_folder_and_cmd_up_goes_back(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "mac-nav");
        assert_eq!(ui.press("cmd-down").targets(), ["inner.txt"]);
        assert_eq!(ui.press("cmd-up").targets(), ["dir"]);
    }

    #[gpui_kit::test]
    fn insert_on_a_marked_row_unmarks_it(cx: &mut TestAppContext) {
        let targets = Ui::open(cx, "unmark")
            .press("insert insert up insert")
            .targets();
        assert_eq!(targets, ["dir"]);
    }

    #[gpui_kit::test]
    fn space_does_not_mark(cx: &mut TestAppContext) {
        let targets = Ui::open(cx, "space")
            .press("down space escape down")
            .targets();
        assert_eq!(targets, ["b.txt"]);
    }

    #[gpui_kit::test]
    fn space_is_part_of_a_name_being_typed(cx: &mut TestAppContext) {
        let dir = std::env::temp_dir().join(format!("spud-pane-{}-find-space", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for name in ["a.txt", "b c.txt", "bc.txt"] {
            fs::write(dir.join(name), "").unwrap();
        }
        let targets = Ui::open_in(cx, dir).press("b space c").targets();
        assert_eq!(targets, ["b c.txt"]);
    }

    #[gpui_kit::test]
    fn shift_down_selects_a_range_from_the_anchor(cx: &mut TestAppContext) {
        let targets = Ui::open(cx, "shift-down")
            .press("down shift-down shift-down")
            .targets();
        assert_eq!(targets, ["a.txt", "b.txt", "c.txt"]);
    }

    #[gpui_kit::test]
    fn reversing_shift_direction_shrinks_the_range(cx: &mut TestAppContext) {
        let targets = Ui::open(cx, "shift-reverse")
            .press("down shift-down shift-down shift-up")
            .targets();
        assert_eq!(targets, ["a.txt", "b.txt"]);
    }

    #[gpui_kit::test]
    fn shift_range_adds_to_earlier_marks(cx: &mut TestAppContext) {
        let targets = Ui::open(cx, "shift-add")
            .press("insert down shift-down")
            .targets();
        assert_eq!(targets, ["dir", "b.txt", "c.txt"]);
    }

    #[gpui_kit::test]
    fn shrinking_a_range_keeps_marks_made_before_it(cx: &mut TestAppContext) {
        let targets = Ui::open(cx, "shift-shrink")
            .press("down down down insert up up up")
            .press("shift-down shift-down shift-down shift-up shift-up shift-up")
            .targets();
        assert_eq!(targets, ["a.txt", "c.txt"]);
    }

    #[gpui_kit::test]
    fn shift_end_selects_through_the_last_row(cx: &mut TestAppContext) {
        let targets = Ui::open(cx, "shift-end")
            .press("down down shift-end")
            .targets();
        assert_eq!(targets, ["b.txt", "c.txt", "d.txt", "e.txt"]);
    }

    #[gpui_kit::test]
    fn star_inverts_the_marks(cx: &mut TestAppContext) {
        let targets = Ui::open(cx, "invert").press("insert *").targets();
        assert_eq!(targets, ["a.txt", "b.txt", "c.txt", "d.txt", "e.txt"]);
    }

    #[gpui_kit::test]
    fn escape_clears_the_marks_but_keeps_the_cursor(cx: &mut TestAppContext) {
        let targets = Ui::open(cx, "escape")
            .press("insert insert escape")
            .targets();
        assert_eq!(targets, ["b.txt"]);
    }

    // On Windows a drag runs the system's own drag loop, which a test can't drive.
    #[cfg(not(windows))]
    #[gpui_kit::test]
    fn dragging_marked_rows_shows_how_many_go_and_keeps_the_marks(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "drag-marked");
        ui.press("insert insert insert");
        assert_eq!(ui.drag_label(1), "3 items");
        assert_eq!(ui.targets(), ["dir", "a.txt", "b.txt"]);
    }

    #[cfg(not(windows))]
    #[gpui_kit::test]
    fn dragging_an_unmarked_row_shows_its_name_and_drags_it_alone(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "drag-one");
        ui.press("insert");
        assert_eq!(ui.drag_label(4), "d.txt");
    }

    #[gpui_kit::test]
    fn entering_a_folder_drops_the_marks(cx: &mut TestAppContext) {
        let targets = Ui::open(cx, "enter").press("insert up enter").targets();
        assert_eq!(targets, ["inner.txt"]);
    }

    #[gpui_kit::test]
    fn enter_on_a_file_no_app_opens_says_so(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "no-app");
        let (a, b) = (ui.dir.join("a.txt"), ui.dir.join("b.txt"));
        crate::opener::refuse(&a);
        ui.press("down down enter");
        assert_eq!(ui.note(), "");
        ui.press("up enter");
        assert_eq!(ui.note(), "No app opened a.txt");
        assert_eq!(crate::opener::opened(), [b, a]);
    }

    #[gpui_kit::test]
    fn ctrl_click_toggles_marks_without_clearing_others(cx: &mut TestAppContext) {
        let targets = Ui::open(cx, "secondary-click")
            .click(1, SECONDARY)
            .click(3, SECONDARY)
            .targets();
        assert_eq!(targets, ["a.txt", "c.txt"]);
    }

    #[gpui_kit::test]
    fn shift_click_marks_the_range_from_the_cursor(cx: &mut TestAppContext) {
        let targets = Ui::open(cx, "shift-click")
            .press("down")
            .click(3, SHIFT)
            .targets();
        assert_eq!(targets, ["a.txt", "b.txt", "c.txt"]);
    }

    #[gpui_kit::test]
    fn plain_click_clears_the_marks(cx: &mut TestAppContext) {
        let targets = Ui::open(cx, "plain-click")
            .press("insert insert")
            .click(4, NONE)
            .targets();
        assert_eq!(targets, ["d.txt"]);
    }

    #[gpui_kit::test]
    fn right_click_on_an_unmarked_row_leaves_only_it_chosen(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "right-click-unmarked");
        ui.press("insert insert");
        let menu = ui.menu_on(4);
        assert_eq!(menu.first().map(String::as_str), Some("Open"));
        assert!(
            menu.iter()
                .any(|item| *item == t!("cmd-reveal-in-file-manager"))
        );
        assert_eq!(ui.targets(), ["d.txt"]);
    }

    #[gpui_kit::test]
    fn right_click_on_a_marked_row_keeps_the_marks(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "right-click-marked");
        ui.press("down insert insert");
        ui.menu_on(1);
        assert_eq!(ui.targets(), ["a.txt", "b.txt"]);
    }

    #[gpui_kit::test]
    fn rename_from_the_right_click_menu_renames_the_row(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "right-click-rename");
        ui.menu_on(2);
        ui.pick("Rename").type_text("x").press("enter");
        assert!(ui.exists("x.txt"));
        assert!(!ui.exists("b.txt"));
    }

    #[gpui_kit::test]
    fn shift_f10_opens_the_marks_menu_under_the_cursor_row(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "shift-f10");
        // Tall enough for the whole menu under the row.
        VisualTestContext::from_window(ui.window, ui.cx).simulate_resize(size(px(1000.), px(800.)));
        ui.press("down insert insert shift-f10");
        assert_eq!(ui.menu_items().first().map(String::as_str), Some("Open"));
        let row = ui.left_bounds(("row", 3usize)).unwrap();
        let menu = ui.bounds_of("popup-menu").unwrap();
        assert_eq!(menu.left(), row.left());
        let gap = row.bottom() - menu.top();
        assert!(
            px(0.) <= gap && gap <= px(1.),
            "{menu:?} hangs from {row:?}"
        );
        assert_eq!(ui.targets(), ["a.txt", "b.txt"]);
        ui.press("escape");
        assert_eq!(ui.bounds_of("popup-menu"), None);
    }

    #[gpui_kit::test]
    fn right_click_below_the_rows_offers_the_folders_commands(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "right-click-folder");
        let last = ui.left_bounds(("row", 5usize)).unwrap();
        let below = last.center() + point(px(0.), last.size.height * 3.);
        assert_eq!(
            ui.menu_at(below),
            [
                "New folder",
                "Paste",
                "Show or hide hidden files",
                "Refresh"
            ]
        );
    }

    #[gpui_kit::test]
    fn reveal_shows_the_cursor_item_in_the_file_manager(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "reveal");
        let (b, c) = (ui.dir.join("b.txt"), ui.dir.join("c.txt"));
        ui.press(&format!("down down {REVEAL_KEY}"));
        ui.menu_on(3);
        ui.pick(&t!("cmd-reveal-in-file-manager"));
        assert_eq!(crate::opener::revealed(), [b, c]);
    }

    fn program(name: &str, default: bool) -> spud_platform::open_with::App {
        spud_platform::open_with::App {
            name: name.into(),
            id: format!("/Apps/{name}"),
            default,
        }
    }

    #[gpui_kit::test]
    fn open_with_lists_the_apps_default_first_then_any_other(cx: &mut TestAppContext) {
        crate::opener::offer(vec![program("TextEdit", true), program("Zed", false)]);
        let mut ui = Ui::open(cx, "open-with-list");
        ui.menu_on(2);
        ui.pick("Open with…");
        assert_eq!(ui.label_of("open-with-picker"), "Open b.txt with");
        assert_eq!(
            ui.app_rows(),
            ["TextEdit default", "Zed", &t!(crate::open_with::OTHER)]
        );
    }

    #[gpui_kit::test]
    fn picking_an_app_opens_the_marked_items_in_it(cx: &mut TestAppContext) {
        crate::opener::offer(vec![program("TextEdit", true), program("Zed", false)]);
        let mut ui = Ui::open(cx, "open-with-pick");
        let (a, b) = (ui.dir.join("a.txt"), ui.dir.join("b.txt"));
        ui.press("down insert insert");
        ui.menu_on(1);
        ui.pick("Open with…");
        assert_eq!(ui.label_of("open-with-picker"), "Open 2 items with");
        ui.type_text("zed");
        assert_eq!(ui.app_rows(), ["Zed"]);
        ui.press("enter");
        assert_eq!(
            crate::opener::opened_with(),
            [(vec![a, b], "/Apps/Zed".to_owned())]
        );
        assert!(ui.app_rows().is_empty(), "the picker closes");
    }

    #[gpui_kit::test]
    fn typing_selects_the_first_matching_name(cx: &mut TestAppContext) {
        assert_eq!(Ui::open(cx, "find").press("c").targets(), ["c.txt"]);
    }

    #[gpui_kit::test]
    fn delete_sends_the_cursor_file_to_the_recycle_bin(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "del-cursor");
        let _bin = BinCleanup(ui.dir.clone());
        ui.press("down delete");
        assert!(!ui.exists("a.txt"));
        assert_eq!(ui.binned(), ["a.txt"]);
    }

    #[cfg(target_os = "macos")]
    #[gpui_kit::test]
    fn cmd_backspace_bins_and_cmd_option_backspace_asks_to_delete_for_good(
        cx: &mut TestAppContext,
    ) {
        let mut ui = Ui::open(cx, "mac-del");
        let _bin = BinCleanup(ui.dir.clone());
        ui.press("down cmd-backspace");
        assert_eq!(ui.binned(), ["a.txt"]);
        ui.press("cmd-alt-backspace");
        assert!(ui.exists("b.txt"), "nothing is deleted before confirming");
        ui.press("enter");
        assert!(!ui.exists("b.txt"));
        assert_eq!(
            ui.binned(),
            ["a.txt"],
            "a permanent delete bypasses the Trash"
        );
    }

    #[gpui_kit::test]
    fn delete_sends_every_marked_file_and_keeps_the_rest(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "del-marked");
        let _bin = BinCleanup(ui.dir.clone());
        ui.press("down insert down insert delete");
        assert_eq!(ui.binned(), ["a.txt", "c.txt"]);
        assert!(
            ["dir", "b.txt", "d.txt", "e.txt"]
                .iter()
                .all(|n| ui.exists(n))
        );
    }

    #[gpui_kit::test]
    fn after_a_delete_the_cursor_is_on_the_next_file(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "del-next");
        let _bin = BinCleanup(ui.dir.clone());
        assert_eq!(ui.press("down delete").targets(), ["b.txt"]);
    }

    #[gpui_kit::test]
    fn shift_delete_waits_for_confirmation_then_deletes_permanently(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "del-perm");
        let _bin = BinCleanup(ui.dir.clone());
        ui.press("down shift-delete");
        assert!(ui.exists("a.txt"), "nothing is deleted before confirming");
        ui.press("enter");
        assert!(!ui.exists("a.txt"));
        assert!(
            ui.binned().is_empty(),
            "a permanent delete bypasses the Recycle Bin"
        );
    }

    #[gpui_kit::test]
    fn escape_cancels_a_permanent_delete(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "del-cancel");
        let targets = ui.press("down shift-delete escape down").targets();
        assert!(ui.exists("a.txt"));
        assert_eq!(targets, ["b.txt"], "keys reach the file list again");
    }

    #[gpui_kit::test]
    fn permanent_delete_removes_a_folder_with_its_contents(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "del-dir");
        ui.press("shift-delete enter");
        assert!(!ui.exists("dir"));
        assert!(ui.exists("a.txt"));
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[gpui_kit::test]
    fn delete_asks_before_deleting_for_good_what_cant_go_to_the_bin(cx: &mut TestAppContext) {
        let mut ui = Ui::open_in(cx, without_bin("del-no-bin"));
        ui.press("down delete");
        assert!(ui.exists("a.txt"), "nothing is deleted before confirming");
        assert_eq!(
            ui.prompt(),
            format!("a.txt can't go to the {BIN}. Delete for good?   Enter delete · Esc keep")
        );
        ui.press("enter");
        assert!(!ui.exists("a.txt"));
        assert_eq!(
            ui.press("secondary-z").note(),
            "Can't undo a permanent delete"
        );
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[gpui_kit::test]
    fn escape_keeps_what_cant_go_to_the_bin(cx: &mut TestAppContext) {
        let mut ui = Ui::open_in(cx, without_bin("del-no-bin-keep"));
        ui.press("down delete");
        assert!(!ui.prompt().is_empty());
        let targets = ui.press("escape").targets();
        assert!(ui.exists("a.txt"));
        assert_eq!(targets, ["a.txt"], "the cursor stays on it");
    }

    #[cfg(windows)]
    #[gpui_kit::test]
    fn ctrl_z_brings_back_what_went_to_the_bin_after_the_rest_was_deleted_for_good(
        cx: &mut TestAppContext,
    ) {
        let dir = sample_dir("del-no-bin-mixed");
        huge_file(&dir.join("big.bin"));
        let mut ui = Ui::open_in(cx, dir);
        let _bin = BinCleanup(ui.dir.clone());
        // Rows: dir, a.txt, b.txt, big.bin.
        ui.press("down insert down insert delete");
        assert!(!ui.exists("a.txt"));
        assert_eq!(
            ui.prompt(),
            "big.bin can't go to the Recycle Bin. Delete for good?   Enter delete · Esc keep"
        );
        ui.press("enter");
        assert!(!ui.exists("big.bin"));
        ui.press("secondary-z");
        assert!(ui.exists("a.txt"));
        assert_eq!(ui.note(), "Undid delete of a.txt");
    }

    #[gpui_kit::test]
    fn rename_replaces_the_name_and_keeps_the_extension(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "ren");
        ui.press("down f2").type_text("x").press("enter");
        assert!(ui.exists("x.txt"));
        assert!(!ui.exists("a.txt"));
    }

    #[gpui_kit::test]
    fn space_types_a_space_in_the_rename_field(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "ren-space");
        ui.press("down f2")
            .type_text("x")
            .press("space")
            .type_text("y");
        assert!(!ui.shows("viewer"));
        ui.press("enter");
        assert!(ui.exists("x y.txt"));
    }

    #[gpui_kit::test]
    fn after_a_rename_the_cursor_is_on_the_renamed_file(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "ren-cursor");
        let targets = ui.press("down f2").type_text("z").press("enter").targets();
        assert_eq!(targets, ["z.txt"]);
    }

    #[gpui_kit::test]
    fn f2_lists_the_names_of_the_marked_items(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "list");
        let name = ui.dir.file_name().unwrap().to_string_lossy().into_owned();
        ui.press("down insert insert f2");
        assert_eq!(ui.names(), "a.txt\nb.txt");
        assert_eq!(
            ui.label_of("rename-title"),
            format!("Rename 2 items in {name}")
        );
    }

    #[gpui_kit::test]
    fn f2_with_one_item_marked_renames_the_cursor_row(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "list-one");
        ui.press("down insert f2").type_text("x").press("enter");
        assert!(ui.exists("a.txt"));
        assert!(ui.exists("x.txt"));
        assert!(!ui.exists("b.txt"));
    }

    #[gpui_kit::test]
    fn the_palettes_rename_lists_the_names_of_the_marked_items(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "list-palette");
        ui.press("down insert insert secondary-shift-p")
            .type_text("rename")
            .press("enter");
        assert_eq!(ui.names(), "a.txt\nb.txt");
    }

    #[gpui_kit::test]
    fn enter_renames_every_item_in_the_list(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "list-enter");
        ui.press("down insert insert insert f2 end")
            .type_text(".old")
            .press("down")
            .type_text(".bak")
            .press("enter");
        assert!(!ui.shows("rename-list"));
        assert_eq!(
            ui.names_on_disk(),
            ["a.txt.old", "b.txt.bak", "c.txt", "d.txt", "dir", "e.txt"]
        );
    }

    #[gpui_kit::test]
    fn several_cursors_edit_several_names(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "list-cursors");
        ui.press(&format!(
            "down insert insert f2 {}",
            crate::keys::ADD_CURSOR[1]
        ))
        .type_text("x")
        .press("enter");
        assert!(ui.exists("xa.txt") && ui.exists("xb.txt"));
    }

    #[gpui_kit::test]
    fn after_renaming_a_list_the_cursor_stays_on_its_item(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "list-cursor");
        let targets = ui
            .press("down insert insert up f2 down")
            .type_text("z")
            .press("enter")
            .targets();
        assert_eq!(targets, ["zb.txt"], "and nothing is marked");
    }

    #[gpui_kit::test]
    fn ctrl_z_gives_swapped_items_their_names_back(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "list-undo");
        let read = |ui: &Ui, name| fs::read_to_string(ui.dir.join(name)).unwrap();
        fs::write(ui.dir.join("a.txt"), "A").unwrap();
        fs::write(ui.dir.join("b.txt"), "B").unwrap();
        fs::write(ui.dir.join("c.txt"), "C").unwrap();
        ui.press("down insert insert insert f2 secondary-a")
            .type_text("b.txt\nc.txt\na.txt")
            .press("enter");
        assert_eq!(read(&ui, "b.txt"), "A");
        assert_eq!(read(&ui, "c.txt"), "B");
        assert_eq!(read(&ui, "a.txt"), "C");
        ui.press("secondary-z");
        assert_eq!(read(&ui, "a.txt"), "A");
        assert_eq!(read(&ui, "b.txt"), "B");
        assert_eq!(read(&ui, "c.txt"), "C");
        assert_eq!(ui.note(), "Undid rename of 3 items");
    }

    #[gpui_kit::test]
    fn ctrl_z_leaves_an_item_whose_old_name_is_taken(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "list-undo-taken");
        ui.press("down insert insert f2 secondary-a")
            .type_text("x.txt\ny.txt")
            .press("enter");
        fs::write(ui.dir.join("a.txt"), "new").unwrap();
        ui.press("secondary-z");
        assert!(ui.exists("x.txt") && ui.exists("b.txt"));
        assert!(!ui.exists("y.txt"));
        assert!(ui.note().contains("left alone: x.txt"), "{}", ui.note());
    }

    #[gpui_kit::test]
    fn a_list_left_as_it_was_renames_nothing(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "list-same");
        ui.press("down insert insert f2 enter");
        assert!(!ui.shows("rename-list"));
        assert_eq!(ui.targets(), ["a.txt", "b.txt"], "still marked");
        ui.press("secondary-z");
        assert_eq!(ui.note(), "Nothing to undo");
    }

    #[gpui_kit::test]
    fn escape_leaves_the_list_and_asks_once_names_were_edited(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "list-esc");
        ui.press("down insert insert f2 escape");
        assert!(!ui.shows("rename-list"));
        ui.press("f2").type_text("x").press("escape");
        assert_eq!(
            ui.label_of("rename-status"),
            "Esc again drops the new names"
        );
        ui.type_text("y").press("escape");
        assert!(ui.shows("rename-list"), "an edit takes the first Esc back");
        ui.press("escape");
        assert!(!ui.shows("rename-list"));
        assert!(ui.exists("a.txt"));
        let targets = ui.press("down escape").targets();
        assert_eq!(targets, ["d.txt"], "keys reach the file list again");
    }

    #[gpui_kit::test]
    fn a_name_that_cant_be_used_holds_the_list_open_on_its_line(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "list-problem");
        ui.press("down insert insert insert f2 secondary-a")
            .type_text("x.txt\ne.txt\nc.txt")
            .press("enter");
        assert_eq!(
            ui.label_of("rename-status"),
            "line 2: \"e.txt\" already exists"
        );
        assert!(ui.exists("a.txt"));
        ui.type_text("f");
        assert_eq!(ui.names(), "x.txt\nfe.txt\nc.txt", "the caret is there");
        ui.press("enter");
        assert!(ui.exists("x.txt") && ui.exists("fe.txt"));
    }

    #[gpui_kit::test]
    fn the_name_of_an_item_the_pane_doesnt_list_cant_be_used(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "list-hidden");
        fs::write(ui.dir.join(".h"), "").unwrap();
        ui.press("down insert insert f2 secondary-a")
            .type_text(".h\nb.txt");
        assert_eq!(
            ui.label_of("rename-status"),
            "line 1: \".h\" already exists"
        );
    }

    #[gpui_kit::test]
    fn the_list_says_what_an_edited_name_was(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "list-was");
        ui.press("down insert insert f2").type_text("x");
        assert_eq!(ui.label_of("rename-status"), "was a.txt");
        assert_eq!(ui.label_of("rename-count"), "1 of 2 change");
        ui.press("down");
        assert_eq!(ui.label_of("rename-status"), "");
    }

    #[gpui_kit::test]
    fn what_couldnt_be_renamed_is_told_and_stays_marked(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "list-fail");
        ui.press("down insert insert f2 secondary-a")
            .type_text("x.txt\ny.txt");
        // Taken after the list read the folder's names.
        fs::write(ui.dir.join("y.txt"), "").unwrap();
        let targets = ui.press("enter").targets();
        assert!(ui.exists("x.txt") && ui.exists("b.txt"));
        assert_eq!(targets, ["b.txt"]);
        let why = ui.left("pane-error");
        assert!(why.starts_with("Couldn't rename 1 of 2 items: "), "{why}");
        ui.press("secondary-z");
        assert!(ui.exists("a.txt"), "the one renamed can be undone");
    }

    #[gpui_kit::test]
    fn tab_and_brackets_put_nothing_of_their_own_in_a_name(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "list-tab");
        ui.press("down insert insert f2 tab end").type_text("(");
        assert_eq!(ui.names(), "a.txt(\nb.txt");
    }

    #[gpui_kit::test]
    fn finding_in_the_list_keeps_it_open(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "list-find");
        ui.press("down insert insert f2 secondary-f")
            .type_text("txt")
            .press("enter");
        assert!(ui.shows("rename-list"), "Enter goes to the next match");
        ui.press("escape");
        assert!(ui.shows("rename-list"), "Esc closes the search");
        ui.press("escape");
        assert!(!ui.shows("rename-list"));
    }

    #[gpui_kit::test]
    fn escape_goes_back_to_one_cursor_before_leaving_the_list(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "list-esc-cursors");
        ui.press(&format!(
            "down insert insert f2 {} escape",
            crate::keys::ADD_CURSOR[1]
        ));
        assert!(ui.shows("rename-list"));
        ui.press("escape");
        assert!(!ui.shows("rename-list"));
    }

    #[gpui_kit::test]
    fn ctrl_z_in_the_list_undoes_only_its_edits(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "list-text-undo");
        ui.press("down f2").type_text("z").press("enter");
        ui.press("home down insert insert f2").type_text("x");
        assert_eq!(ui.names(), "xb.txt\nc.txt");
        ui.press("secondary-z secondary-z secondary-z");
        assert_eq!(ui.names(), "b.txt\nc.txt");
        assert!(ui.exists("z.txt"), "the rename before isn't undone");
    }

    #[gpui_kit::test]
    fn window_wide_keys_leave_the_list_the_keyboard(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "list-focus");
        ui.press("down insert insert f2 secondary-j").type_text("x");
        assert_eq!(ui.names(), "xa.txt\nb.txt");
    }

    #[gpui_kit::test]
    fn the_keys_page_lists_the_rename_lists_keys(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "list-keys");
        ui.press("secondary-,").type_text("rename");
        let rows = ui.fixed_rows();
        assert!(
            rows.iter().any(|r| r.starts_with("Rename the items: ")),
            "{rows:?}"
        );
    }

    #[gpui_kit::test]
    fn a_name_typed_before_the_folder_was_read_is_checked_once_it_was(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "list-slow");
        ui.press("down insert insert").press_now("f2");
        ui.cx
            .update_window(ui.window, |_, window, cx| {
                window.render_frame(cx);
                window.press("shift-end", cx);
                window.input("e.txt", cx);
            })
            .unwrap();
        assert_eq!(ui.label_of("rename-status"), "was a.txt");
        ui.wait();
        assert_eq!(
            ui.label_of("rename-status"),
            "line 1: \"e.txt\" already exists"
        );
    }

    #[gpui_kit::test]
    fn the_rename_list_grows_with_the_text_size(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "zoom-list");
        ui.press("down insert insert f2").type_text("x");
        assert_eq!(unscaled(&mut ui), Vec::<String>::new());
    }

    #[gpui_kit::test]
    fn renaming_a_folder_replaces_its_whole_name(cx: &mut TestAppContext) {
        let dir = std::env::temp_dir().join(format!("spud-pane-{}-ren-dir", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("v1.2")).unwrap();
        let mut ui = Ui::open_in(cx, dir);
        ui.press("f2").type_text("v2").press("enter");
        assert_eq!(ui.names_on_disk(), ["v2"]);
    }

    #[gpui_kit::test]
    fn escape_cancels_a_rename(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "ren-cancel");
        let targets = ui
            .press("down f2")
            .type_text("x")
            .press("escape down")
            .targets();
        assert!(ui.exists("a.txt"));
        assert!(!ui.exists("x.txt"));
        assert_eq!(targets, ["b.txt"], "keys reach the file list again");
    }

    #[gpui_kit::test]
    fn a_rename_never_replaces_an_existing_file(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "ren-clash");
        ui.press("down f2").type_text("b");
        assert!(ui.shows_problem());
        ui.press("enter");
        assert!(
            ui.exists("a.txt"),
            "Enter does nothing while the name is taken"
        );
        ui.type_text("2").press("enter");
        assert!(!ui.exists("a.txt"));
        assert!(ui.exists("b.txt"));
        assert!(ui.exists("b2.txt"));
    }

    #[gpui_kit::test]
    fn changing_only_the_case_of_a_name_renames_it(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "ren-case");
        ui.press("down f2 secondary-a").type_text("A.TXT");
        assert!(!ui.shows_problem());
        ui.press("enter");
        assert!(ui.names_on_disk().contains(&"A.TXT".to_string()));
    }

    #[cfg(target_os = "macos")]
    #[gpui_kit::test]
    fn shift_return_renames_on_a_mac(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "ren-shift-return");
        ui.press("down shift-enter").type_text("z");
        ui.press("enter");
        assert!(ui.exists("z.txt"));
    }

    #[gpui_kit::test]
    fn keys_pressed_in_the_rename_field_stay_in_it(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "ren-keys");
        // Backspace at the start of the text would otherwise open the parent
        // folder, and Insert would mark the row.
        let targets = ui
            .press("down f2 home backspace insert left escape down")
            .targets();
        assert_eq!(targets, ["b.txt"]);
    }

    #[cfg(windows)]
    #[gpui_kit::test]
    fn names_windows_cannot_store_are_refused(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "ren-invalid");
        ui.press("down f2").type_text("what?");
        assert!(ui.shows_problem());
        ui.press("enter secondary-a").type_text("con.txt");
        assert!(ui.shows_problem());
        ui.press("enter");
        assert!(ui.exists("a.txt"));
    }

    #[gpui_kit::test]
    fn ctrl_shift_n_creates_a_folder_with_the_cursor_on_it(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "mkdir");
        let targets = ui
            .press("secondary-shift-n")
            .type_text("new")
            .press("enter")
            .targets();
        assert!(ui.dir.join("new").is_dir());
        assert_eq!(targets, ["new"]);
    }

    #[gpui_kit::test]
    fn a_new_folder_path_creates_nested_folders(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "mkdir-nested");
        let targets = ui
            .press("secondary-shift-n")
            .type_text("x/y/z")
            .press("enter")
            .targets();
        assert!(ui.dir.join("x").join("y").join("z").is_dir());
        assert_eq!(targets, ["x"]);
    }

    #[gpui_kit::test]
    fn enter_on_an_empty_new_folder_name_does_nothing(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "mkdir-empty");
        ui.press("secondary-shift-n enter")
            .type_text("n")
            .press("enter");
        assert!(ui.dir.join("n").is_dir(), "the field stayed open");
    }

    #[gpui_kit::test]
    fn a_new_folder_cannot_take_an_existing_name(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "mkdir-clash");
        ui.press("secondary-shift-n").type_text("dir");
        assert!(ui.shows_problem());
        ui.press("enter").type_text("2").press("enter");
        assert!(ui.dir.join("dir2").is_dir());
    }

    #[gpui_kit::test]
    fn escape_cancels_a_new_folder(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "mkdir-cancel");
        let targets = ui
            .press("secondary-shift-n")
            .type_text("q")
            .press("escape down")
            .targets();
        assert!(!ui.exists("q"));
        assert_eq!(targets, ["a.txt"], "keys reach the file list again");
    }

    #[gpui_kit::test]
    fn alt_c_copies_the_cursor_file_to_the_other_pane(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "copy");
        ui.press("down alt-c enter");
        assert!(ui.exists("a.txt"));
        assert!(ui.other.join("a.txt").is_file());
    }

    #[gpui_kit::test]
    fn the_other_pane_shows_what_was_copied_into_it(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "copy-refresh");
        ui.press("down alt-c enter");
        assert_eq!(ui.other_targets(), ["a.txt"]);
    }

    #[gpui_kit::test]
    fn alt_c_copies_every_marked_item_with_folder_contents(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "copy-marked");
        ui.press("insert insert alt-c enter");
        assert!(ui.other.join("dir").join("inner.txt").is_file());
        assert!(ui.other.join("a.txt").is_file());
        assert!(!ui.other.join("b.txt").exists());
    }

    #[gpui_kit::test]
    fn typing_a_name_copies_under_that_name(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "copy-name");
        ui.press("down alt-c").type_text("x.txt").press("enter");
        assert!(ui.other.join("x.txt").is_file());
        assert!(!ui.other.join("a.txt").exists());
    }

    #[gpui_kit::test]
    fn a_missing_destination_folder_is_created(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "copy-mkdir");
        let to = ui.other_folder(&["new", "deep"]);
        ui.press("down alt-c secondary-a").type_text(&to);
        assert!(ui.shows_note(), "the bar says the folder will be created");
        ui.press("enter");
        assert!(ui.other.join("new").join("deep").join("a.txt").is_file());
    }

    #[gpui_kit::test]
    fn a_copy_never_replaces_an_existing_file(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "copy-skip");
        fs::write(ui.other.join("a.txt"), "keep me").unwrap();
        ui.press("down alt-c enter");
        let kept = fs::read_to_string(ui.other.join("a.txt")).unwrap();
        assert_eq!(kept, "keep me");
    }

    #[gpui_kit::test]
    fn copied_items_are_unmarked_and_skipped_ones_stay_marked(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "copy-marks");
        fs::write(ui.other.join("b.txt"), "").unwrap();
        let targets = ui.press("down insert insert alt-c enter").targets();
        assert_eq!(targets, ["b.txt"]);
    }

    #[gpui_kit::test]
    fn copying_into_the_same_folder_needs_a_new_name(cx: &mut TestAppContext) {
        let dir = sample_dir("copy-dup");
        let mut ui = Ui::open_pair(cx, dir.clone(), dir);
        ui.press("down alt-c");
        assert!(ui.shows_problem());
        ui.press("enter").type_text("a copy.txt").press("enter");
        assert!(ui.exists("a.txt"));
        assert!(ui.exists("a copy.txt"));
    }

    #[gpui_kit::test]
    fn a_folder_cannot_be_copied_into_itself(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "copy-self");
        let inside = format!(
            "{}{sep}inside{sep}",
            ui.dir.join("dir").display(),
            sep = std::path::MAIN_SEPARATOR
        );
        ui.press("alt-c secondary-a").type_text(&inside);
        assert!(ui.shows_problem());
        ui.press("enter");
        assert!(!ui.dir.join("dir").join("inside").exists());
    }

    #[gpui_kit::test]
    fn alt_m_moves_the_marked_files(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "move");
        ui.press("down insert insert alt-m enter");
        assert!(!ui.exists("a.txt"));
        assert!(!ui.exists("b.txt"));
        assert!(ui.other.join("a.txt").is_file());
        assert!(ui.other.join("b.txt").is_file());
    }

    #[gpui_kit::test]
    fn moving_a_folder_onto_an_existing_one_merges_them(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "move-merge");
        fs::create_dir(ui.other.join("dir")).unwrap();
        fs::write(ui.other.join("dir").join("theirs.txt"), "").unwrap();
        ui.press("alt-m enter");
        assert!(!ui.exists("dir"));
        assert!(ui.other.join("dir").join("inner.txt").is_file());
        assert!(ui.other.join("dir").join("theirs.txt").is_file());
    }

    #[gpui_kit::test]
    fn a_move_never_replaces_an_existing_file(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "move-skip");
        fs::write(ui.other.join("a.txt"), "keep me").unwrap();
        ui.press("down alt-m enter");
        assert!(ui.exists("a.txt"), "the skipped file stays where it was");
        let kept = fs::read_to_string(ui.other.join("a.txt")).unwrap();
        assert_eq!(kept, "keep me");
    }

    #[gpui_kit::test]
    fn a_finished_copy_leaves_no_job_behind(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "job-clean");
        ui.press("down alt-c enter");
        assert!(ui.other.join("a.txt").is_file());
        assert!(!ui.shows("jobs-strip"));
        let to = ui.other.display().to_string();
        assert_eq!(ui.label_of("job-said"), format!("copy a.txt to {to}: done"));
    }

    #[gpui_kit::test]
    fn a_job_with_conflicts_stays_until_dismissed(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "job-problem");
        fs::write(ui.other.join("a.txt"), "").unwrap();
        ui.press("down alt-c enter");
        assert!(ui.shows("jobs-strip"));
        let to = ui.other.display().to_string();
        assert_eq!(
            ui.label_of("job-said"),
            format!("copy a.txt to {to}: 1 conflict")
        );
        ui.press("secondary-j delete");
        assert!(!ui.shows("jobs-strip"));
    }

    #[cfg(target_os = "macos")]
    #[gpui_kit::test]
    fn cmd_backspace_in_the_jobs_drawer_cancels_or_dismisses(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "mac-job-dismiss");
        fs::write(ui.other.join("a.txt"), "").unwrap();
        ui.press("down alt-c enter");
        ui.press("cmd-j cmd-backspace");
        assert!(!ui.shows("jobs-strip"));
    }

    #[gpui_kit::test]
    fn jobs_on_one_disk_run_one_after_another(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "job-queue");
        ui.press_now("down alt-c enter down alt-c enter secondary-j");
        assert!(!ui.job(0).contains("waiting"), "{}", ui.job(0));
        assert!(ui.job(1).contains("waiting for the disk"), "{}", ui.job(1));
        ui.wait();
        assert!(ui.other.join("a.txt").is_file());
        assert!(ui.other.join("b.txt").is_file());
    }

    #[gpui_kit::test]
    fn cancelling_a_waiting_job_copies_nothing(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "job-cancel");
        ui.press_now("down alt-c enter down alt-c enter secondary-j down delete")
            .wait();
        assert!(ui.other.join("a.txt").is_file());
        assert!(!ui.other.join("b.txt").exists());
    }

    #[gpui_kit::test]
    fn a_paused_job_waits_until_resumed(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "job-pause");
        ui.press_now("down alt-c enter down alt-c enter secondary-j down space")
            .wait();
        assert!(ui.other.join("a.txt").is_file());
        assert!(!ui.other.join("b.txt").exists(), "paused");
        ui.press("space");
        assert!(ui.other.join("b.txt").is_file(), "resumed");
    }

    #[gpui_kit::test]
    fn escape_closes_the_jobs_drawer_and_returns_to_the_pane(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "job-escape");
        let targets = ui.press("secondary-j escape down").targets();
        assert!(!ui.shows("jobs-drawer"));
        assert_eq!(targets, ["a.txt"]);
    }

    #[gpui_kit::test]
    fn closing_the_window_during_a_job_asks_first(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "job-close-stay");
        ui.press_now("down alt-c enter");
        assert!(!ui.close_window(), "the window stays while asking");
        assert!(ui.shows("quit-prompt"));
        ui.press("escape");
        assert!(!ui.shows("quit-prompt"));
        assert!(ui.other.join("a.txt").is_file(), "the job carried on");
    }

    #[gpui_kit::test]
    fn closing_the_window_during_a_job_closes_what_hides_the_question(cx: &mut TestAppContext) {
        for (screen, keys) in [
            ("viewer", "space"),
            ("settings", "secondary-,"),
            ("rename-list", "insert insert f2"),
        ] {
            let mut ui = Ui::open(cx, &format!("job-close-{screen}"));
            ui.press_now("down alt-c enter").press_now(keys);
            assert!(ui.shows(screen));
            assert!(!ui.close_window(), "{screen}");
            assert!(ui.shows("quit-prompt"), "{screen}");
            assert!(!ui.shows(screen));
            ui.press_now("escape");
            assert!(!ui.shows("quit-prompt"), "{screen}");
            // The copy unmarks its item once it's done.
            let targets = ui.wait().press("secondary-a").targets();
            assert_eq!(targets.len(), 6, "{screen}: the pane has the keys");
        }
    }

    #[gpui_kit::test]
    fn quitting_during_a_job_cancels_it_and_closes(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "job-close-quit");
        ui.press_now("down alt-c enter");
        ui.close_window();
        ui.press("enter");
        assert!(!ui.other.join("a.txt").exists());
        assert!(ui.cx.update(|cx| cx.windows().is_empty()));
    }

    #[cfg(not(windows))]
    #[gpui_kit::test]
    fn the_quit_key_asks_first_while_a_job_runs(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "job-quit-key");
        ui.press_now("down alt-c enter").press_now("secondary-q");
        assert!(ui.shows("quit-prompt"));
        ui.press_now("escape");
        ui.wait().press("secondary-q");
        assert!(ui.cx.update(|cx| cx.windows().is_empty()));
    }

    /// Test windows report a system frame, and on Linux spud then draws no bar of its own.
    #[gpui_kit::test]
    fn the_window_draws_its_own_title_bar_unless_linux_gives_a_frame(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "title-bar");
        assert_eq!(ui.shows("title-bar"), !cfg!(target_os = "linux"));
    }

    #[gpui_kit::test]
    fn the_status_line_sums_up_the_folder_or_the_marks_and_says_where_the_cursor_is(
        cx: &mut TestAppContext,
    ) {
        let dir = sample_dir("status");
        fs::write(dir.join("a.txt"), vec![0; 2048]).unwrap();
        fs::write(dir.join("b.txt"), vec![0; 1024]).unwrap();
        let mut ui = Ui::open_in(cx, dir);
        assert_eq!(ui.left("pane-summary"), "6 items · 3.0k");
        assert_eq!(ui.left("pane-position"), "1 / 6");
        ui.press("down");
        assert_eq!(ui.left("pane-position"), "2 / 6");
        ui.press("insert");
        assert_eq!(ui.left("pane-summary"), "1 marked · 2.0k");
        assert_eq!(ui.left("pane-position"), "3 / 6");
    }

    #[gpui_kit::test]
    fn the_status_line_shows_the_free_space_of_the_folders_drive(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "free-space");
        // Other programs change the free space meanwhile, so either side of the render will do.
        let read = |ui: &Ui| {
            let space = spud_core::drives::space(&ui.dir).unwrap();
            format!("{} free", format_size(space.free))
        };
        let before = read(&ui);
        let shown = ui.left("pane-free");
        let after = read(&ui);
        assert!(
            shown == before || shown == after,
            "{shown:?}, read as {before:?} and {after:?}"
        );
    }

    #[gpui_kit::test]
    fn a_row_shows_its_size_and_when_it_was_modified_and_a_folder_shows_no_size(
        cx: &mut TestAppContext,
    ) {
        let dir = sample_dir("modified");
        let then = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
        fs::write(dir.join("a.txt"), "12345").unwrap();
        let file = fs::File::options().write(true).open(dir.join("a.txt"));
        file.unwrap().set_modified(then).unwrap();
        let mut ui = Ui::open_in(cx, dir);
        assert_eq!(ui.left(("size", 0usize)), "");
        assert_eq!(ui.left(("size", 1usize)), "5");
        assert_eq!(ui.left(("modified", 1usize)), format_modified(then));
    }

    #[gpui_kit::test]
    fn a_file_another_app_adds_shows_up(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "watch-add");
        ui.watching();
        fs::write(ui.dir.join("f.txt"), "").unwrap();
        assert!(ui.until(|ui| ui.left("pane-summary").starts_with("7 items")));
    }

    #[gpui_kit::test]
    fn a_file_another_app_adds_shows_up_within_two_seconds(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "watch-soon");
        ui.watching();
        fs::write(ui.dir.join("f.txt"), "").unwrap();
        let soon = Duration::from_secs(2);
        assert!(ui.until_within(soon, |ui| ui.left("pane-summary").starts_with("7 items")));
    }

    #[gpui_kit::test]
    fn a_file_another_app_writes_to_shows_its_new_size_within_a_second(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "watch-grow");
        ui.watching();
        fs::write(ui.dir.join("a.txt"), "12345").unwrap();
        let soon = Duration::from_secs(1);
        assert!(ui.until_within(soon, |ui| ui.left(("size", 1usize)) == "5"));
    }

    #[cfg(windows)]
    #[gpui_kit::test]
    fn a_file_another_app_adds_to_a_share_shows_up_within_two_seconds(cx: &mut TestAppContext) {
        let mut ui = Ui::open_in(cx, without_bin("share-soon"));
        ui.watching();
        fs::write(ui.dir.join("f.txt"), "").unwrap();
        let soon = Duration::from_secs(2);
        assert!(ui.until_within(soon, |ui| ui.left("pane-summary").starts_with("7 items")));
    }

    #[cfg(windows)]
    #[gpui_kit::test]
    fn a_file_another_app_writes_to_on_a_share_shows_its_new_size(cx: &mut TestAppContext) {
        let mut ui = Ui::open_in(cx, without_bin("share-grow"));
        ui.watching();
        fs::write(ui.dir.join("a.txt"), "12345").unwrap();
        assert!(ui.until(|ui| ui.left(("size", 1usize)) == "5"));
    }

    #[gpui_kit::test]
    fn when_another_app_removes_an_item_the_cursor_and_marks_stay_on_theirs(
        cx: &mut TestAppContext,
    ) {
        let mut ui = Ui::open(cx, "watch-remove");
        ui.press("down insert");
        assert_eq!(ui.left("pane-position"), "3 / 6");
        ui.watching();
        fs::remove_dir_all(ui.dir.join("dir")).unwrap();
        assert!(ui.until(|ui| ui.left("pane-position") == "2 / 5"));
        assert_eq!(ui.targets(), ["a.txt"]);
        assert_eq!(ui.press("escape").targets(), ["b.txt"]);
    }

    #[gpui_kit::test]
    fn a_change_keeps_the_name_being_typed(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "watch-find");
        ui.watching().press("c");
        fs::write(ui.dir.join("f.txt"), "").unwrap();
        assert!(ui.until(|ui| ui.left("pane-summary").starts_with("7 items")));
        assert_eq!(ui.left("pane-find"), "find: c");
    }

    #[gpui_kit::test]
    fn a_removed_folder_sends_the_pane_up_to_its_parent(cx: &mut TestAppContext) {
        let root = sample_dir("watch-gone");
        // Empty, so nothing inside it goes first and gives the change away.
        fs::remove_file(root.join("dir").join("inner.txt")).unwrap();
        let mut ui = Ui::open_in(cx, root.join("dir"));
        ui.watching();
        fs::remove_dir(root.join("dir")).unwrap();
        assert!(ui.until(|ui| ui.left("pane-path") == root.display().to_string()));
        assert_eq!(ui.note(), "dir was removed");
        drop(ui);
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(windows)]
    #[gpui_kit::test]
    fn a_drive_that_vanishes_sends_the_pane_home_within_two_seconds(cx: &mut TestAppContext) {
        let root = sample_dir("watch-vanish");
        let drives = spud_core::drives::list();
        let free = ('G'..='X').find(|&l| drives.iter().all(|v| v.letter != Some(l)));
        let drive = format!("{}:", free.expect("a free drive letter"));
        let subst = |args: &[&str]| {
            let done = std::process::Command::new("subst").args(args).status();
            assert!(done.unwrap().success(), "subst {args:?}");
        };
        subst(&[&drive, root.to_str().unwrap()]);
        let mut ui = Ui::open_in(cx, PathBuf::from(format!("{drive}/dir")));
        ui.watching();
        // The folder behind the letter stays, so its watch hears nothing, as
        // when a stick is pulled out.
        subst(&[&drive, "/D"]);
        let home = std::env::home_dir().unwrap();
        let dir = |ui: &mut Ui| ui.cx.read(|cx| ui.pane.read(cx).dir().to_path_buf());
        assert!(ui.until_within(Duration::from_secs(2), |ui| dir(ui) == home));
        assert_eq!(ui.left("pane-note"), "dir was removed");
        drop(ui);
        fs::remove_dir_all(root).unwrap();
    }

    #[gpui_kit::test]
    fn a_folder_moved_away_sends_the_pane_up_to_its_parent(cx: &mut TestAppContext) {
        let root = sample_dir("watch-moved");
        let mut ui = Ui::open_in(cx, root.join("dir"));
        ui.watching();
        fs::rename(root.join("dir"), root.join("moved")).unwrap();
        assert!(ui.until(|ui| ui.left("pane-path") == root.display().to_string()));
        assert_eq!(ui.note(), "dir was removed");
        drop(ui);
        fs::remove_dir_all(root).unwrap();
    }

    #[gpui_kit::test]
    fn a_folder_the_other_pane_is_inside_can_be_renamed(cx: &mut TestAppContext) {
        let root = sample_dir("inside-renamed");
        fs::create_dir(root.join("dir").join("sub")).unwrap();
        let mut ui = Ui::open_pair(cx, root.clone(), root.join("dir").join("sub"));
        ui.watching()
            .press("f2")
            .type_text("renamed")
            .press("enter");
        assert!(ui.exists("renamed"));
        assert!(!ui.exists("dir"));
    }

    #[gpui_kit::test]
    fn a_folder_the_other_pane_is_inside_can_be_deleted(cx: &mut TestAppContext) {
        let root = sample_dir("inside-binned");
        fs::create_dir(root.join("dir").join("sub")).unwrap();
        let mut ui = Ui::open_pair(cx, root.clone(), root.join("dir").join("sub"));
        let _bin = BinCleanup(root);
        ui.watching().press("delete");
        assert_eq!(ui.binned(), ["dir"]);
    }

    #[gpui_kit::test]
    fn ctrl_r_lists_the_folder_again(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "refresh");
        fs::write(ui.dir.join("f.txt"), "").unwrap();
        // Without the clock moving on, a change notice can't list the folder.
        ui.press("secondary-r");
        assert!(ui.left("pane-summary").starts_with("7 items"));
    }

    #[gpui_kit::test]
    fn f5_lists_the_folder_again(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "refresh-f5");
        fs::write(ui.dir.join("f.txt"), "").unwrap();
        ui.press("f5");
        assert!(ui.left("pane-summary").starts_with("7 items"));
    }

    #[cfg(not(target_os = "macos"))]
    #[gpui_kit::test]
    fn alt_up_goes_to_the_parent_folder(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "alt-up");
        ui.press("enter").press("alt-up");
        assert_eq!(ui.left("pane-path"), ui.dir.display().to_string());
    }

    #[gpui_kit::test]
    fn the_status_line_shows_the_name_being_typed(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "find-shown");
        assert_eq!(ui.left("pane-find"), "");
        ui.press("c");
        assert_eq!(ui.left("pane-find"), "find: c");
    }

    #[gpui_kit::test]
    fn ctrl_l_goes_to_the_folder_typed(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "goto-typed");
        // Not `dir`, which Enter on the first row would open without the field.
        let to = ui.other.display().to_string();
        ui.press("secondary-l").type_text(&to).press("enter");
        assert_eq!(ui.left("pane-path"), to);
    }

    #[cfg(target_os = "macos")]
    #[gpui_kit::test]
    fn cmd_shift_g_goes_to_a_folder_as_in_finder(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "goto-finder");
        // Not `dir`, which Enter on the first row would open without the field.
        let to = ui.other.display().to_string();
        ui.press("cmd-shift-g").type_text(&to).press("enter");
        assert_eq!(ui.left("pane-path"), to);
    }

    #[gpui_kit::test]
    fn a_typed_path_starts_from_the_folder_shown_and_going_up_lands_on_where_it_came_from(
        cx: &mut TestAppContext,
    ) {
        let mut ui = Ui::open(cx, "goto-relative");
        let dir = ui.dir.clone();
        // Ahead of `dir`, so landing on the first row isn't landing on `dir`.
        fs::create_dir(dir.join("aaa")).unwrap();
        ui.press("secondary-l").type_text("dir").press("enter");
        assert_eq!(ui.left("pane-path"), dir.join("dir").display().to_string());
        ui.press("secondary-l").type_text("..").press("enter");
        assert_eq!(ui.left("pane-path"), dir.display().to_string());
        assert_eq!(ui.targets(), ["dir"]);
    }

    #[gpui_kit::test]
    fn a_typed_path_to_a_file_opens_its_folder_with_the_cursor_on_it(cx: &mut TestAppContext) {
        let root = sample_dir("goto-file");
        let mut ui = Ui::open_in(cx, root.join("dir"));
        let file = root.join("c.txt").display().to_string();
        ui.press("secondary-l").type_text(&file).press("enter");
        assert_eq!(ui.left("pane-path"), root.display().to_string());
        assert_eq!(ui.targets(), ["c.txt"]);
        drop(ui);
        fs::remove_dir_all(root).unwrap();
    }

    #[gpui_kit::test]
    fn a_typed_path_that_leads_nowhere_is_named_and_enter_stays(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "goto-nowhere");
        ui.press("secondary-l").type_text("d");
        assert!(!ui.shows_problem());
        ui.type_text("x");
        assert!(ui.shows_problem());
        ui.press("enter");
        assert_eq!(ui.left("pane-path"), ui.dir.display().to_string());
        assert!(ui.shows_problem());
    }

    #[gpui_kit::test]
    fn escape_closes_the_path_field_and_the_list_has_the_keys_again(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "goto-escape");
        ui.press("secondary-l")
            .type_text("dir")
            .press("escape down");
        assert_eq!(ui.left("pane-path"), ui.dir.display().to_string());
        assert!(ui.left_bounds(("path-part", 0usize)).is_some());
        assert_eq!(ui.targets(), ["a.txt"]);
    }

    #[gpui_kit::test]
    fn folders_matching_the_typed_part_are_suggested_and_down_picks_one(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "goto-suggest");
        fs::create_dir(ui.dir.join("docs")).unwrap();
        ui.press("secondary-l").type_text("d");
        assert_eq!(ui.left(("suggestion", 0usize)), "dir");
        assert_eq!(ui.left(("suggestion", 1usize)), "docs");
        ui.press("down down enter");
        assert_eq!(
            ui.left("pane-path"),
            ui.dir.join("docs").display().to_string()
        );
    }

    #[gpui_kit::test]
    fn tab_fills_in_the_first_suggestion(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "goto-tab");
        fs::create_dir_all(ui.dir.join("docs").join("api")).unwrap();
        ui.press("secondary-l")
            .type_text("do")
            .press("tab")
            .type_text("a");
        assert_eq!(ui.left(("suggestion", 0usize)), "api");
        ui.press("tab enter");
        let to = ui.dir.join("docs").join("api");
        assert_eq!(ui.left("pane-path"), to.display().to_string());
    }

    #[gpui_kit::test]
    fn clicking_a_folder_in_the_path_bar_goes_there(cx: &mut TestAppContext) {
        let root = sample_dir("goto-click");
        // Ahead of `dir`, so landing on the first row isn't landing on `dir`.
        fs::create_dir(root.join("aaa")).unwrap();
        let mut ui = Ui::open_in(cx, root.join("dir"));
        let parts = (0usize..)
            .take_while(|&ix| ui.left_bounds(("path-part", ix)).is_some())
            .count();
        let parent = ui.left_bounds(("path-part", parts - 2)).unwrap();
        ui.click_at(parent.center());
        assert_eq!(ui.left("pane-path"), root.display().to_string());
        assert_eq!(ui.targets(), ["dir"]);
        assert!(
            ui.left_bounds(("path-part", 0usize)).is_some(),
            "the field opened"
        );
        drop(ui);
        fs::remove_dir_all(root).unwrap();
    }

    #[gpui_kit::test]
    fn clicking_the_path_bar_after_the_path_opens_the_field(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "goto-bar-click");
        let bar = ui.left_bounds("pane-path").unwrap();
        // The far end of the line the path is on, which the status's line below reaches too.
        let end = ui.left_bounds("pane-status").unwrap().right();
        assert!(bar.right() < end - px(20.), "{bar:?} reaches {end:?}");
        ui.click_at(point(end - px(10.), bar.center().y));
        // Not `dir`, which Enter on the first row would open without the field.
        let to = ui.other.display().to_string();
        ui.type_text(&to).press("enter");
        assert_eq!(ui.left("pane-path"), to);
    }

    #[gpui_kit::test]
    fn a_long_path_keeps_the_folder_shown_in_the_path_bar(cx: &mut TestAppContext) {
        let deep = [
            "a-folder-with-a-rather-long-name-here",
            "WWWWWWWWWWWWWWWWWWWWWWWWWWW",
        ];
        long_path_fits(cx, "long-path", deep, "");
    }

    #[gpui_kit::test]
    fn a_long_path_keeps_the_folder_shown_at_a_bigger_text_size(cx: &mut TestAppContext) {
        // Measured at the default size, both would fit; drawn at 20, only the last one does.
        let deep = ["x".repeat(20), "y".repeat(20)];
        long_path_fits(cx, "long-path-big", deep, "[look]\ntext_size = 20\n");
    }

    /// Opens a pane on `deep`, two folders down a sample folder, with the
    /// settings file holding `settings`, and checks that the folder shown
    /// fits in the path bar.
    fn long_path_fits(
        cx: &mut TestAppContext,
        name: &str,
        deep: [impl AsRef<Path>; 2],
        settings: &str,
    ) {
        let root = sample_dir(name);
        let deep = root.join(&deep[0]).join(&deep[1]);
        fs::create_dir_all(&deep).unwrap();
        let mut ui = Ui::open_in_set(cx, deep, settings);
        let bar = ui.left_bounds("pane-path").unwrap();
        let parts = (0usize..)
            .take_while(|&ix| ui.left_bounds(("path-part", ix)).is_some())
            .count();
        let shown = ui.left_bounds(("path-part", parts - 1)).unwrap();
        assert!(
            shown.right() <= bar.right(),
            "{shown:?} spills out of {bar:?}"
        );
        drop(ui);
        fs::remove_dir_all(root).unwrap();
    }

    #[gpui_kit::test]
    fn the_path_bar_is_labelled_with_the_whole_path(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "path-bar");
        assert_eq!(ui.left("pane-path"), ui.dir.display().to_string());
    }

    /// The bar's text isn't readable from a test window, so its parts are checked here.
    #[test]
    fn the_path_bar_shortens_the_home_folder_and_keeps_a_drive_as_one_part() {
        let path_parts = |dir: &Path| -> Vec<String> {
            super::path_parts(dir)
                .into_iter()
                .map(|(part, _)| part)
                .collect()
        };
        let home = std::env::home_dir().unwrap();
        assert_eq!(path_parts(&home), ["~"]);
        assert_eq!(path_parts(&home.join("a").join("b")), ["~", "a", "b"]);
        #[cfg(windows)]
        {
            assert_eq!(path_parts(Path::new(r"C:\")), ["C:"]);
            assert_eq!(path_parts(Path::new(r"Q:\x")), ["Q:", "x"]);
            assert_eq!(
                path_parts(Path::new(r"\\nas\share\x")),
                [r"\\nas\share", "x"]
            );
        }
        #[cfg(not(windows))]
        {
            assert_eq!(path_parts(Path::new("/")), ["/"]);
            assert_eq!(path_parts(Path::new("/srv/x")), ["", "srv", "x"]);
        }
    }

    #[gpui_kit::test]
    fn the_footer_hints_at_five_commands_with_their_keys(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "hints");
        let (alt, palette) = if cfg!(target_os = "macos") {
            ("⌥", "⇧⌘P")
        } else {
            ("Alt+", "Ctrl+Shift+P")
        };
        let hints: Vec<String> = (0..6usize).map(|ix| ui.left(("hint", ix))).collect();
        assert_eq!(
            hints,
            [
                "preview Space".to_string(),
                format!("copy {alt}C"),
                format!("move {alt}M"),
                format!("commands {palette}"),
                format!("keys {}", shown_key("?")),
                String::new(),
            ]
        );
    }

    #[gpui_kit::test]
    fn the_hints_stay_while_the_jobs_drawer_has_the_focus(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "hints-drawer");
        ui.press("secondary-j");
        assert!(ui.shows("jobs-drawer"));
        assert_eq!(ui.left(("hint", 0usize)), "preview Space");
    }

    /// The key that copies full paths here.
    const COPY_PATHS: &str = if cfg!(target_os = "macos") {
        "cmd-alt-c"
    } else {
        "ctrl-shift-c"
    };

    #[gpui_kit::test]
    fn copy_then_paste_in_the_other_pane_copies(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "clip-copy");
        ui.press("down secondary-c");
        assert_eq!(ui.note(), "Copied a.txt");
        ui.press("tab secondary-v");
        assert!(ui.exists("a.txt"));
        assert!(ui.other.join("a.txt").is_file());
    }

    #[cfg(unix)]
    #[gpui_kit::test]
    fn a_cut_link_is_moved_as_a_link(cx: &mut TestAppContext) {
        let dir = sample_dir("clip-link");
        std::os::unix::fs::symlink(dir.join("a.txt"), dir.join("link")).unwrap();
        let mut ui = Ui::open_in(cx, dir);
        ui.press("l secondary-x tab secondary-v");
        assert!(ui.other.join("link").is_symlink());
        assert!(ui.exists("a.txt"));
    }

    #[gpui_kit::test]
    fn cut_dims_the_rows_and_pasting_elsewhere_moves_them(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "clip-cut");
        ui.press("down insert insert secondary-x");
        assert_eq!(ui.cut_rows(), ["a.txt", "b.txt"]);
        let key = if cfg!(target_os = "macos") {
            "⌘V"
        } else {
            "Ctrl+V"
        };
        assert_eq!(
            ui.note(),
            format!("Cut 2 items · {key} in another folder moves them")
        );
        ui.press("tab secondary-v");
        assert!(!ui.exists("a.txt") && !ui.exists("b.txt"));
        assert!(ui.other.join("a.txt").is_file() && ui.other.join("b.txt").is_file());
        assert!(ui.cut_rows().is_empty());
        assert_eq!(ui.clipboard(), Held::Nothing);
    }

    #[gpui_kit::test]
    fn pasting_a_copy_in_its_own_folder_numbers_it(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "clip-dup");
        ui.press("down secondary-c secondary-v");
        assert!(ui.exists("a (2).txt"));
        ui.press("secondary-v");
        assert!(ui.exists("a (3).txt"));
    }

    #[gpui_kit::test]
    fn pasting_a_cut_in_its_own_folder_leaves_it(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "clip-cut-here");
        ui.press("down secondary-x secondary-v");
        assert!(ui.exists("a.txt"));
        assert!(!ui.exists("a (2).txt"));
        assert!(ui.cut_rows().is_empty());
    }

    #[gpui_kit::test]
    fn a_copy_pasted_into_its_folder_spelled_differently_gets_a_number(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "clip-spelling");
        let roundabout = ui.dir.join("dir").join("..").join("a.txt");
        ui.set_clipboard(Held::Files(vec![roundabout], false));
        ui.press("secondary-v");
        assert!(ui.exists("a (2).txt"));
    }

    #[gpui_kit::test]
    fn files_another_app_cut_are_moved(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "clip-their-cut");
        ui.set_clipboard(Held::Files(vec![ui.dir.join("a.txt")], true));
        ui.press("tab secondary-v");
        assert!(!ui.exists("a.txt"));
        assert!(ui.other.join("a.txt").is_file());
    }

    #[gpui_kit::test]
    fn files_copied_from_two_folders_are_pasted_folder_by_folder(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "clip-their-copy");
        // Pasted where one of them is: that one gets a number, the other its own name.
        let files = vec![ui.dir.join("dir").join("inner.txt"), ui.dir.join("a.txt")];
        ui.set_clipboard(Held::Files(files, false));
        ui.press("secondary-v");
        assert!(ui.exists("inner.txt") && ui.exists("a (2).txt"));
        assert!(ui.dir.join("dir").join("inner.txt").is_file());
    }

    #[gpui_kit::test]
    fn a_pasted_clash_waits_in_the_conflict_list(cx: &mut TestAppContext) {
        let mut ui = clash(cx, "clip-clash");
        ui.press("down secondary-c tab secondary-v")
            .press("secondary-j");
        assert!(ui.conflict(0).is_some());
        assert_eq!(ui.other_says("a.txt"), "old file");
    }

    #[gpui_kit::test]
    fn pasting_without_files_on_the_clipboard_says_so(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "clip-none");
        ui.set_clipboard(Held::Text("hello".into()));
        ui.press("secondary-v");
        assert_eq!(ui.note(), "Nothing to paste: the clipboard holds no files");
        assert_eq!(ui.names_on_disk().len(), 6);
    }

    #[gpui_kit::test]
    fn cut_rows_brighten_once_the_clipboard_holds_something_else(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "clip-changed");
        ui.press("down secondary-x");
        ui.set_clipboard(Held::Text("copied in another app".into()));
        ui.switch_away_and_back();
        assert!(ui.cut_rows().is_empty());
        ui.press("tab secondary-v");
        assert!(ui.exists("a.txt"), "nothing moved");
    }

    #[gpui_kit::test]
    fn cut_rows_stay_dim_after_switching_apps_when_the_clipboard_is_unchanged(
        cx: &mut TestAppContext,
    ) {
        let mut ui = Ui::open(cx, "clip-unchanged");
        ui.press("down secondary-x").switch_away_and_back();
        assert_eq!(ui.cut_rows(), ["a.txt"]);
    }

    #[gpui_kit::test]
    fn copying_paths_puts_full_paths_one_per_line(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "clip-paths");
        ui.press(&format!("down insert insert {COPY_PATHS}"));
        let line = if cfg!(windows) { "\r\n" } else { "\n" };
        let paths = [ui.dir.join("a.txt"), ui.dir.join("b.txt")].map(|p| p.display().to_string());
        assert_eq!(ui.clipboard(), Held::Text(paths.join(line)));
        assert_eq!(ui.note(), "Copied 2 paths");
    }

    #[gpui_kit::test]
    fn clipboard_keys_in_a_name_field_stay_in_the_field(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "clip-field");
        let held = Held::Files(vec![ui.dir.join("b.txt")], false);
        ui.set_clipboard(held.clone());
        let move_here = if cfg!(target_os = "macos") {
            "cmd-alt-v"
        } else {
            ""
        };
        ui.press(&format!(
            "down f2 {COPY_PATHS} secondary-v {move_here} escape"
        ));
        assert_eq!(ui.clipboard(), held);
        assert!(!ui.exists("b (2).txt"));
    }

    #[cfg(target_os = "macos")]
    #[gpui_kit::test]
    fn cmd_option_v_moves_what_was_copied(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "clip-move-here");
        ui.press("down secondary-c tab cmd-alt-v");
        assert!(!ui.exists("a.txt"));
        assert!(ui.other.join("a.txt").is_file());
    }

    #[gpui_kit::test]
    fn a_file_of_one_line_says_so(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "view-one-line");
        fs::write(ui.dir.join("a.txt"), "hello").unwrap();
        ui.press("down space");
        assert_eq!(ui.viewer_title(), "a.txt · 5 B · 1 line");
    }

    #[gpui_kit::test]
    fn space_shows_a_text_file_and_escape_goes_back_to_it(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "view-text");
        fs::write(ui.dir.join("a.txt"), "hello\nworld").unwrap();
        ui.press("down space");
        assert_eq!(ui.viewer_title(), "a.txt · 11 B · 2 lines");
        assert_eq!(ui.viewer_text("a.txt").as_deref(), Some("hello\nworld"));
        ui.press("escape");
        assert!(!ui.shows("viewer"));
        assert_eq!(ui.targets(), ["a.txt"]);
    }

    #[gpui_kit::test]
    fn left_and_right_step_through_the_folder_and_the_cursor_follows(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "view-step");
        ui.press("down space right right");
        assert!(ui.viewer_title().starts_with("c.txt"));
        ui.press("left");
        assert!(ui.viewer_title().starts_with("b.txt"));
        ui.press("space");
        assert!(!ui.shows("viewer"));
        assert_eq!(ui.targets(), ["b.txt"]);
    }

    #[gpui_kit::test]
    fn space_while_typing_a_name_is_part_of_the_name(cx: &mut TestAppContext) {
        let dir = sample_dir("view-find");
        // Without the space, "bc" would find bc.txt.
        fs::write(dir.join("b c.txt"), "").unwrap();
        fs::write(dir.join("bc.txt"), "").unwrap();
        let mut ui = Ui::open_in(cx, dir);
        ui.press("b space c");
        assert!(!ui.shows("viewer"));
        assert_eq!(ui.targets(), ["b c.txt"]);
    }

    #[gpui_kit::test]
    fn markdown_shows_rendered_and_tab_switches_to_the_source(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "view-md");
        fs::write(ui.dir.join("a.md"), "# Title\n\nSome text.").unwrap();
        ui.pane.update(ui.cx, Pane::reload);
        ui.wait().press("down space");
        assert!(ui.shows("viewer-markdown"));
        assert!(ui.viewer_title().ends_with("rendered · Tab source"));
        assert!(ui.painted().iter().any(|t| t == "Title"));
        ui.press("tab");
        assert!(ui.viewer_title().ends_with("source · Tab rendered"));
        assert_eq!(
            ui.viewer_text("a.md").as_deref(),
            Some("# Title\n\nSome text.")
        );
    }

    #[gpui_kit::test]
    fn a_folder_shows_a_card_with_what_is_inside(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "view-folder");
        fs::write(ui.dir.join("dir").join("inner.txt"), "12345").unwrap();
        ui.press("space");
        let card = ui.card();
        assert!(card.contains(&"Name: dir".to_string()), "{card:?}");
        assert!(card.contains(&"Kind: Folder".to_string()), "{card:?}");
        assert_eq!(card.last().map(String::as_str), Some("1 item, 5 B"));
    }

    #[gpui_kit::test]
    fn a_binary_file_shows_a_card(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "view-binary");
        fs::write(ui.dir.join("a.txt"), [0u8, 1, 2]).unwrap();
        ui.press("down space");
        let card = ui.card();
        assert!(card.contains(&"Size: 3 B".to_string()), "{card:?}");
        assert_eq!(
            card.last().map(String::as_str),
            Some("No preview for this kind of file")
        );
    }

    #[gpui_kit::test]
    fn a_picture_is_shown_as_a_picture(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "view-picture");
        fs::write(ui.dir.join("a.png"), "").unwrap();
        ui.pane.update(ui.cx, Pane::reload);
        ui.wait().press("down space");
        assert!(ui.shows("viewer-picture"));
        assert!(ui.viewer_title().ends_with("picture"));
    }

    #[gpui_kit::test]
    fn a_tall_picture_fits_the_viewer(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "view-tall-picture");
        image::RgbImage::new(60, 1000)
            .save(ui.dir.join("a.png"))
            .unwrap();
        ui.pane.update(ui.cx, Pane::reload);
        ui.wait().press("down space").wait();
        let area = ui.bounds_of("viewer-picture").unwrap();
        let picture = ui.bounds_of("viewer-image").unwrap();
        assert!(picture.bottom() <= area.bottom(), "{picture:?} in {area:?}");
    }

    #[gpui_kit::test]
    fn a_long_text_file_shows_its_first_lines(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "view-long");
        fs::write(ui.dir.join("a.txt"), "x\n".repeat(60_000)).unwrap();
        ui.press("down space");
        assert!(ui.viewer_title().ends_with("first 50000 lines"));
    }

    #[gpui_kit::test]
    fn end_and_home_scroll_to_the_end_and_back(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "view-scroll");
        let text: Vec<String> = (1..=300).map(|n| format!("Paragraph {n}.")).collect();
        fs::write(
            ui.dir.join("a.md"),
            text.join(
                "

",
            ),
        )
        .unwrap();
        ui.pane.update(ui.cx, Pane::reload);
        ui.wait().press("down space").press("end");
        let painted = ui.painted();
        assert!(painted.iter().any(|t| t == "Paragraph 300."), "{painted:?}");
        assert!(!painted.iter().any(|t| t == "Paragraph 1."));
        ui.press("home");
        assert!(ui.painted().iter().any(|t| t == "Paragraph 1."));
    }

    #[gpui_kit::test]
    fn file_keys_do_nothing_while_the_viewer_is_open(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "view-keys");
        ui.press("down space delete f2 alt-c");
        assert!(ui.shows("viewer"));
        assert!(ui.exists("a.txt"));
        assert!(ui.binned().is_empty());
    }

    #[gpui_kit::test]
    fn the_viewer_numbers_lines_as_the_settings_say(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "viewer-line-numbers");
        fs::write(ui.dir.join("a.txt"), "one\ntwo\n").unwrap();
        ui.press("down space");
        let numbered = ui.text_start().expect("a.txt shows as text");
        ui.cx
            .update(|cx| Store::set(&LINE_NUMBERS, Value::Switch(false), cx));
        let plain = ui.text_start().expect("a.txt shows as text");
        assert!(
            plain < numbered,
            "{plain:?} with no numbers, {numbered:?} with"
        );
        ui.press("escape").press("space");
        assert_eq!(ui.text_start(), Some(plain), "opened with the setting off");
    }

    #[gpui_kit::test]
    fn the_jobs_key_leaves_the_viewer_the_keyboard(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "view-jobs");
        ui.press("down space").press("secondary-j").press("right");
        assert!(
            ui.viewer_title().starts_with("b.txt"),
            "{}",
            ui.viewer_title()
        );
        ui.press("escape");
        assert!(!ui.shows("viewer"));
    }

    #[gpui_kit::test]
    fn two_marked_files_are_compared_and_escape_goes_back(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "compare-marks");
        fs::write(
            ui.dir.join("a.txt"),
            "one
two
three
",
        )
        .unwrap();
        fs::write(
            ui.dir.join("b.txt"),
            "one
2
three
",
        )
        .unwrap();
        ui.press("down insert insert").compare();
        assert_eq!(
            ui.label_of("compare-title"),
            "a.txt ↔ b.txt · 14 B ↔ 12 B · +1 −1"
        );
        ui.press("escape");
        assert!(!ui.shows("compare"));
        ui.press("insert");
        assert_eq!(ui.targets(), ["a.txt", "b.txt", "c.txt"]);
    }

    #[gpui_kit::test]
    fn without_two_marks_the_files_under_both_cursors_are_compared(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "compare-cursors");
        fs::write(
            ui.dir.join("b.txt"),
            "same
",
        )
        .unwrap();
        fs::write(
            ui.other.join("x.txt"),
            "same
",
        )
        .unwrap();
        ui.other_pane.update(ui.cx, Pane::reload);
        ui.wait().press("down down tab").compare();
        assert_eq!(ui.label_of("compare-title"), "b.txt ↔ x.txt · 5 B ↔ 5 B");
        assert_eq!(ui.label_of("compare-said"), "The files are identical");
    }

    #[gpui_kit::test]
    fn a_folder_under_a_cursor_is_not_compared(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "compare-folder");
        fs::write(ui.other.join("x.txt"), "").unwrap();
        ui.other_pane.update(ui.cx, Pane::reload);
        ui.wait().compare();
        assert!(!ui.shows("compare"));
        assert_eq!(
            ui.note(),
            "Mark two files to compare, or put each pane's cursor on one"
        );
    }

    #[gpui_kit::test]
    fn f7_and_shift_f7_go_to_the_next_and_previous_change(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "compare-changes");
        let old: String = (1..=1000)
            .map(|n| {
                format!(
                    "line {n}
"
                )
            })
            .collect();
        let new = (1..=9).fold(old.clone(), |text, n| {
            text.replace(
                &format!(
                    "line {}
",
                    n * 100
                ),
                "changed
",
            )
        });
        fs::write(ui.dir.join("a.txt"), old).unwrap();
        fs::write(ui.dir.join("b.txt"), new).unwrap();
        ui.press("down insert insert").compare().press("f7");
        assert_eq!(ui.top_compared_line(), Some(100));
        ui.press("f7");
        assert_eq!(ui.top_compared_line(), Some(200));
        ui.press("shift-f7");
        assert_eq!(ui.top_compared_line(), Some(100));
    }

    #[gpui_kit::test]
    fn the_jobs_key_leaves_the_settings_screen_the_keyboard(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "set-jobs");
        ui.press("secondary-,").press("secondary-j").press("escape");
        assert!(!ui.shows("settings"));
    }

    /// A pane whose `a.txt` says "new", with an `a.txt` saying "old file" in the right pane.
    fn clash<'a>(cx: &'a mut TestAppContext, name: &str) -> Ui<'a> {
        let ui = Ui::open(cx, name);
        fs::write(ui.dir.join("a.txt"), "new").unwrap();
        fs::write(ui.other.join("a.txt"), "old file").unwrap();
        ui
    }

    fn set_modified(path: &Path, time: std::time::SystemTime) {
        let file = fs::File::options().write(true).open(path).unwrap();
        file.set_modified(time).unwrap();
    }

    #[gpui_kit::test]
    fn a_clash_is_listed_once_everything_else_is_copied(cx: &mut TestAppContext) {
        let mut ui = clash(cx, "conflict-list");
        ui.press("down insert insert alt-c enter secondary-j");
        assert!(ui.other.join("b.txt").is_file(), "the rest was copied");
        let row = ui.conflict(0).unwrap_or_default();
        assert!(row.starts_with("a.txt: new 3 B "), "{row}");
        assert!(row.contains(", existing 8 B "), "{row}");
        assert_eq!(ui.other_says("a.txt"), "old file");
    }

    #[gpui_kit::test]
    fn o_overwrites_a_conflict_and_bins_the_old_file(cx: &mut TestAppContext) {
        let mut ui = clash(cx, "conflict-overwrite");
        let _cleanup = BinCleanup(ui.other.clone());
        ui.press("down alt-c enter").press("secondary-j o");
        assert_eq!(ui.other_says("a.txt"), "new");
        assert_eq!(binned_names(&ui.other), ["a.txt"]);
        assert_eq!(
            fs::read_dir(&ui.other).unwrap().count(),
            1,
            "no temp file left"
        );
        assert!(!ui.shows("jobs-strip"), "nothing left to decide");
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[gpui_kit::test]
    fn an_old_file_that_cant_go_to_the_bin_is_replaced_for_good_after_a_second_o(
        cx: &mut TestAppContext,
    ) {
        let mut ui = Ui::open_in(cx, without_bin("conflict-no-bin"));
        fs::write(ui.dir.join("a.txt"), "new").unwrap();
        fs::write(ui.other.join("a.txt"), "old file").unwrap();
        ui.press("down alt-c enter").press("secondary-j o");
        assert_eq!(ui.other_says("a.txt"), "old file");
        let row = ui.conflict(0).unwrap_or_default();
        assert!(
            row.ends_with(&format!("(no {BIN}: o deletes the old one for good)")),
            "{row}"
        );
        ui.press("o");
        assert_eq!(ui.other_says("a.txt"), "new");
        assert_eq!(
            fs::read_dir(&ui.other).unwrap().count(),
            1,
            "no temp file left"
        );
        assert!(!ui.shows("jobs-strip"), "nothing left to decide");
    }

    #[gpui_kit::test]
    fn k_keeps_both_with_a_numbered_name(cx: &mut TestAppContext) {
        let mut ui = clash(cx, "conflict-keep");
        // The drawer opens while the job runs; the cursor drops into the list when it appears.
        ui.press_now("down alt-c enter secondary-j")
            .wait()
            .press("k");
        assert_eq!(ui.other_says("a.txt"), "old file");
        assert_eq!(ui.other_says("a (2).txt"), "new");
    }

    #[gpui_kit::test]
    fn s_skips_a_conflict_and_the_job_goes_away(cx: &mut TestAppContext) {
        let mut ui = clash(cx, "conflict-skip");
        ui.press("down alt-c enter").press("secondary-j s");
        assert_eq!(ui.other_says("a.txt"), "old file");
        assert!(!ui.shows("jobs-strip"));
    }

    #[gpui_kit::test]
    fn down_moves_to_the_next_conflict(cx: &mut TestAppContext) {
        let mut ui = clash(cx, "conflict-down");
        fs::write(ui.other.join("b.txt"), "old file").unwrap();
        let _cleanup = BinCleanup(ui.other.clone());
        ui.press("down insert insert alt-c enter")
            .press("secondary-j down o");
        assert_eq!(ui.other_says("b.txt"), "", "b.txt was overwritten");
        assert_eq!(ui.other_says("a.txt"), "old file");
        let row = ui.conflict(0).unwrap_or_default();
        assert!(row.starts_with("a.txt"), "a.txt is still listed: {row}");
        assert_eq!(ui.conflict(1), None);
    }

    #[gpui_kit::test]
    fn shift_o_overwrites_every_conflict(cx: &mut TestAppContext) {
        let mut ui = clash(cx, "conflict-all");
        fs::write(ui.other.join("b.txt"), "old file").unwrap();
        let _cleanup = BinCleanup(ui.other.clone());
        ui.press("down insert insert alt-c enter")
            .press("secondary-j shift-o");
        assert_eq!(ui.other_says("a.txt"), "new");
        assert_eq!(ui.other_says("b.txt"), "");
        assert!(!ui.shows("jobs-strip"));
    }

    #[gpui_kit::test]
    fn shift_u_overwrites_only_files_older_than_the_incoming_ones(cx: &mut TestAppContext) {
        let mut ui = clash(cx, "conflict-older");
        fs::write(ui.other.join("b.txt"), "old file").unwrap();
        let year_2000 = std::time::UNIX_EPOCH + Duration::from_secs(946_684_800);
        let tomorrow = std::time::SystemTime::now() + Duration::from_secs(86_400);
        set_modified(&ui.other.join("a.txt"), year_2000);
        set_modified(&ui.other.join("b.txt"), tomorrow);
        let _cleanup = BinCleanup(ui.other.clone());
        ui.press("down insert insert alt-c enter")
            .press("secondary-j shift-u");
        assert_eq!(ui.other_says("a.txt"), "new");
        assert_eq!(ui.other_says("b.txt"), "old file");
        assert!(!ui.shows("jobs-strip"), "what's left alone isn't a problem");
    }

    #[gpui_kit::test]
    fn settling_a_conflict_in_a_moved_folder_removes_the_emptied_folder(cx: &mut TestAppContext) {
        // A name of its own, as the Recycle Bin cleanup goes by the folder's name.
        let name = format!("spud-{}-moved", std::process::id());
        let dir = sample_dir("conflict-move-folder");
        fs::create_dir(dir.join(&name)).unwrap();
        fs::write(dir.join(&name).join("x.txt"), "new").unwrap();
        let mut ui = Ui::open_in(cx, dir);
        let to = ui.other.join(&name);
        fs::create_dir(&to).unwrap();
        fs::write(to.join("x.txt"), "old file").unwrap();
        let _cleanup = BinCleanup(to.clone());
        ui.press("down alt-m enter").press("secondary-j o");
        assert_eq!(fs::read_to_string(to.join("x.txt")).unwrap(), "new");
        assert!(!ui.exists(&name), "the emptied folder is gone");
        assert!(ui.dir.is_dir(), "the pane's own folder stays");
    }

    #[gpui_kit::test]
    fn tab_in_the_copy_bar_picks_what_happens_on_a_clash(cx: &mut TestAppContext) {
        let mut ui = clash(cx, "policy-overwrite");
        let _cleanup = BinCleanup(ui.other.clone());
        ui.press("down alt-c tab tab enter");
        assert_eq!(ui.other_says("a.txt"), "new", "ask, skip, then overwrite");
        assert!(!ui.shows("jobs-strip"), "no conflict list");
    }

    #[gpui_kit::test]
    fn shift_tab_steps_the_clash_policy_back(cx: &mut TestAppContext) {
        let mut ui = clash(cx, "policy-back");
        ui.press("down alt-c shift-tab enter");
        assert_eq!(ui.other_says("a.txt"), "old file");
        assert_eq!(
            ui.other_says("a (2).txt"),
            "new",
            "ask wraps back to keep both"
        );
    }

    #[gpui_kit::test]
    fn the_skip_policy_leaves_clashes_without_a_list(cx: &mut TestAppContext) {
        let mut ui = clash(cx, "policy-skip");
        ui.press("down alt-c tab enter");
        assert_eq!(ui.other_says("a.txt"), "old file");
        assert!(!ui.shows("jobs-strip"));
    }

    #[gpui_kit::test]
    fn ctrl_z_brings_back_a_file_deleted_to_the_bin(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "undo-delete");
        let _cleanup = BinCleanup(ui.dir.clone());
        ui.press("down delete");
        assert!(!ui.exists("a.txt"));
        ui.press("secondary-z");
        assert!(ui.exists("a.txt"));
        assert!(ui.binned().is_empty(), "it left the Recycle Bin");
        assert_eq!(ui.note(), "Undid delete of a.txt");
    }

    #[cfg(unix)]
    #[gpui_kit::test]
    fn ctrl_z_brings_back_a_file_deleted_in_a_folder_opened_through_a_link(
        cx: &mut TestAppContext,
    ) {
        let real = sample_dir("undo-delete-linked");
        let link = real.with_file_name(format!("spud-pane-{}-link", std::process::id()));
        let _ = fs::remove_file(&link);
        std::os::unix::fs::symlink(&real, &link).unwrap();
        // The right pane shows the real folder, so both get removed afterwards.
        let mut ui = Ui::open_pair(cx, link, real.clone());
        let _cleanup = BinCleanup(real.clone());
        ui.press("down delete");
        assert!(!real.join("a.txt").exists());
        ui.press("secondary-z");
        assert!(real.join("a.txt").exists());
        assert_eq!(ui.note(), "Undid delete of a.txt");
    }

    #[gpui_kit::test]
    fn ctrl_z_renames_back(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "undo-rename");
        ui.press("down f2").type_text("x").press("enter");
        assert!(ui.exists("x.txt"));
        ui.press("secondary-z");
        assert!(ui.exists("a.txt"));
        assert!(!ui.exists("x.txt"));
    }

    #[gpui_kit::test]
    fn ctrl_z_removes_a_new_folder_with_the_folders_made_for_it(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "undo-mkdir");
        ui.press("secondary-shift-n")
            .type_text("n1/n2")
            .press("enter");
        assert!(ui.dir.join("n1").join("n2").is_dir());
        ui.press("secondary-z");
        assert!(!ui.exists("n1"));
    }

    #[gpui_kit::test]
    fn ctrl_z_leaves_a_new_folder_that_got_something_in_it(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "undo-mkdir-used");
        ui.press("secondary-shift-n").type_text("n1").press("enter");
        fs::write(ui.dir.join("n1").join("mine.txt"), "").unwrap();
        ui.press("secondary-z");
        assert!(ui.dir.join("n1").join("mine.txt").is_file());
        assert!(ui.note().contains("left alone: n1"), "{}", ui.note());
    }

    #[gpui_kit::test]
    fn ctrl_z_bins_the_copies_and_nothing_else(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "undo-copy");
        fs::write(ui.other.join("z.txt"), "theirs").unwrap();
        let _cleanup = BinCleanup(ui.other.clone());
        ui.press("insert insert alt-c enter").press("secondary-z");
        assert!(!ui.other.join("a.txt").exists());
        assert!(!ui.other.join("dir").exists());
        assert_eq!(ui.other_says("z.txt"), "theirs");
        assert!(ui.exists("a.txt"), "the original stays");
        assert_eq!(
            binned_names(&ui.other),
            ["a.txt", "dir"],
            "a copied folder goes as one item"
        );
    }

    #[gpui_kit::test]
    fn ctrl_z_leaves_a_copy_changed_since(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "undo-copy-changed");
        let _cleanup = BinCleanup(ui.other.clone());
        ui.press("down insert insert alt-c enter");
        let tomorrow = std::time::SystemTime::now() + Duration::from_secs(86_400);
        set_modified(&ui.other.join("a.txt"), tomorrow);
        ui.press("secondary-z");
        assert!(ui.other.join("a.txt").exists(), "edited since, so kept");
        assert!(!ui.other.join("b.txt").exists());
        let note = ui.note();
        assert!(
            note.ends_with("1 changed since, left alone: a.txt"),
            "{note}"
        );
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[gpui_kit::test]
    fn ctrl_z_deletes_for_good_a_copy_that_cant_go_to_the_bin(cx: &mut TestAppContext) {
        let mut ui = Ui::open_in(cx, without_bin("undo-copy-no-bin"));
        ui.press("down alt-c enter").press("secondary-z");
        assert!(!ui.other.join("a.txt").exists());
        assert!(ui.exists("a.txt"), "the original stays");
        assert!(ui.note().starts_with("Undid copy of a.txt"));
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[gpui_kit::test]
    fn ctrl_z_keeps_a_copy_that_cant_go_to_the_bin_once_its_original_is_gone(
        cx: &mut TestAppContext,
    ) {
        let mut ui = Ui::open_in(cx, without_bin("undo-copy-no-bin-orphan"));
        ui.press("down alt-c enter");
        fs::remove_file(ui.dir.join("a.txt")).unwrap();
        ui.press("secondary-z");
        assert!(ui.other.join("a.txt").exists(), "it's the only one left");
        let note = ui.note();
        assert!(note.ends_with("left alone: a.txt"), "{note}");
    }

    #[gpui_kit::test]
    fn ctrl_z_moves_a_merged_folder_back(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "undo-move-merge");
        fs::create_dir(ui.other.join("dir")).unwrap();
        fs::write(ui.other.join("dir").join("theirs.txt"), "").unwrap();
        ui.press("alt-m enter");
        assert!(!ui.exists("dir"));
        ui.press("secondary-z");
        assert!(ui.dir.join("dir").join("inner.txt").is_file());
        assert!(!ui.other.join("dir").join("inner.txt").exists());
        assert!(ui.other.join("dir").join("theirs.txt").is_file());
    }

    #[gpui_kit::test]
    fn ctrl_z_after_an_overwrite_brings_the_old_file_back(cx: &mut TestAppContext) {
        let mut ui = clash(cx, "undo-overwrite");
        let _cleanup = BinCleanup(ui.other.clone());
        ui.press("down alt-c tab tab enter");
        assert_eq!(ui.other_says("a.txt"), "new");
        ui.press("secondary-z");
        assert_eq!(ui.other_says("a.txt"), "old file");
    }

    #[gpui_kit::test]
    fn ctrl_z_removes_the_folders_a_copy_made(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "undo-copy-mkdir");
        // A name of its own, as the Recycle Bin cleanup goes by the folder's name.
        let deep = format!("spud-{}-deep", std::process::id());
        let _cleanup = BinCleanup(ui.other.join("new").join(&deep));
        let to = ui.other_folder(&["new", &deep]);
        ui.press("down alt-c secondary-a")
            .type_text(&to)
            .press("enter");
        assert!(ui.other.join("new").join(&deep).join("a.txt").is_file());
        ui.press("secondary-z");
        assert!(!ui.other.join("new").exists());
    }

    #[gpui_kit::test]
    fn a_second_ctrl_z_has_nothing_to_undo(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "undo-twice");
        ui.press("down f2").type_text("x").press("enter");
        ui.press("secondary-z").press("secondary-z");
        assert_eq!(ui.note(), "Nothing to undo");
        assert!(ui.exists("a.txt"));
    }

    #[gpui_kit::test]
    fn ctrl_z_cant_undo_a_permanent_delete(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "undo-perm");
        let _cleanup = BinCleanup(ui.dir.clone());
        ui.press("down delete")
            .press("shift-delete enter")
            .press("secondary-z");
        assert_eq!(ui.note(), "Can't undo a permanent delete");
        assert!(!ui.exists("a.txt"), "the delete before it stays done");
    }

    #[gpui_kit::test]
    fn ctrl_z_waits_for_a_running_copy(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "undo-running");
        ui.press_now("down alt-c enter secondary-z");
        assert_eq!(ui.note(), "The last operation is still running");
        ui.wait();
        assert!(ui.other.join("a.txt").is_file(), "the copy wasn't undone");
    }

    #[gpui_kit::test]
    fn ctrl_z_in_a_text_field_undoes_typing_not_files(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "undo-in-field");
        let _cleanup = BinCleanup(ui.dir.clone());
        ui.press("down delete");
        ui.press("f2").type_text("x").press("secondary-z escape");
        assert!(!ui.exists("a.txt"), "the delete wasn't undone");
    }

    #[gpui_kit::test]
    fn the_palette_runs_the_command_typed_where_focus_was(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "palette-run");
        ui.press("secondary-shift-p").type_text("nf");
        let first = ui.command(0).unwrap_or_default();
        assert!(first.starts_with("New folder"), "{first}");
        ui.press("enter").type_text("made").press("enter");
        assert!(ui.dir.join("made").is_dir());
    }

    #[gpui_kit::test]
    fn the_palette_shows_each_command_with_its_key(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "palette-keys");
        ui.press("secondary-shift-p").type_text("delete perm");
        assert_eq!(
            ui.command(0).as_deref(),
            Some(if cfg!(target_os = "macos") {
                "Delete permanently ⌥⌘⌫"
            } else {
                "Delete permanently Shift+Delete"
            })
        );
    }

    #[gpui_kit::test]
    fn the_palette_lists_the_last_command_run_first(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "palette-recent");
        ui.press("secondary-shift-p")
            .type_text("mark all")
            .press("enter");
        assert_eq!(ui.targets().len(), 6, "Mark all ran");
        ui.press("secondary-shift-p");
        let first = ui.command(0).unwrap_or_default();
        assert!(first.starts_with("Mark all"), "{first}");
    }

    #[gpui_kit::test]
    fn the_palette_offers_the_conflict_keys_only_in_the_jobs_drawer(cx: &mut TestAppContext) {
        let mut ui = clash(cx, "palette-jobs");
        ui.press("secondary-shift-p").type_text("keep both");
        assert_eq!(ui.command(0), None, "not from the file list");
        ui.press("escape escape down alt-c enter")
            .press("secondary-j secondary-shift-p")
            .type_text("keep both");
        let first = ui.command(0).unwrap_or_default();
        assert!(first.starts_with("Keep both"), "{first}");
        ui.press("enter");
        assert_eq!(ui.other_says("a (2).txt"), "new");
    }

    #[gpui_kit::test]
    fn escape_closes_the_palette_and_keys_reach_the_list_again(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "palette-escape");
        let targets = ui.press("secondary-shift-p escape down").targets();
        assert_eq!(ui.command(0), None);
        assert_eq!(targets, ["a.txt"]);
    }

    /// A [`sample_dir`] whose files differ in size: `b.txt` 3 bytes, `c.txt` 2,
    /// `a.txt` 1, `d.txt` and `e.txt` empty.
    fn sized_dir(name: &str) -> PathBuf {
        let dir = sample_dir(name);
        for (file, size) in [("a.txt", 1), ("b.txt", 3), ("c.txt", 2)] {
            fs::write(dir.join(file), "x".repeat(size)).unwrap();
        }
        dir
    }

    #[gpui_kit::test]
    fn clicking_a_header_sorts_by_its_column_and_again_reverses(cx: &mut TestAppContext) {
        let mut ui = Ui::open_in(cx, sized_dir("sort-click"));
        assert_eq!(
            ui.listed(),
            ["dir", "a.txt", "b.txt", "c.txt", "d.txt", "e.txt"]
        );
        ui.click_header(1);
        assert_eq!(
            ui.listed(),
            ["dir", "b.txt", "c.txt", "a.txt", "d.txt", "e.txt"]
        );
        ui.click_header(1);
        assert_eq!(
            ui.listed(),
            ["dir", "d.txt", "e.txt", "a.txt", "c.txt", "b.txt"]
        );
    }

    #[gpui_kit::test]
    fn the_headers_say_how_the_pane_is_sorted(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "sort-labels");
        assert_eq!(ui.header(0), "Name, A to Z");
        assert_eq!(ui.header(1), "Size");
        ui.click_header(0);
        assert_eq!(ui.header(0), "Name, Z to A");
        ui.click_header(1);
        assert_eq!(ui.header(0), "Name");
        assert_eq!(ui.header(1), "Size, largest first");
        ui.click_header(1);
        assert_eq!(ui.header(1), "Size, smallest first");
        ui.click_header(2);
        assert_eq!(ui.header(2), "Modified, newest first");
        ui.click_header(2);
        assert_eq!(ui.header(2), "Modified, oldest first");
    }

    #[gpui_kit::test]
    fn sorting_keeps_the_cursor_and_the_marks_on_their_items(cx: &mut TestAppContext) {
        let mut ui = Ui::open_in(cx, sized_dir("sort-keep"));
        ui.press("down insert down");
        assert_eq!(ui.left("pane-position"), "4 / 6");
        ui.click_header(1);
        assert_eq!(ui.targets(), ["a.txt"]);
        assert_eq!(ui.left("pane-position"), "3 / 6");
        assert_eq!(ui.press("escape").targets(), ["c.txt"]);
    }

    #[gpui_kit::test]
    fn a_pane_keeps_its_sort_in_other_folders(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "sort-browse");
        ui.click_header(0).press("home enter backspace");
        assert_eq!(
            ui.listed(),
            ["dir", "e.txt", "d.txt", "c.txt", "b.txt", "a.txt"]
        );
    }

    #[gpui_kit::test]
    fn an_item_another_app_adds_takes_its_place_in_the_sort(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "sort-watch");
        ui.click_header(0).watching();
        fs::write(ui.dir.join("f.txt"), "").unwrap();
        assert!(ui.until(|ui| ui.listed().len() == 7));
        assert_eq!(
            ui.listed(),
            ["dir", "f.txt", "e.txt", "d.txt", "c.txt", "b.txt", "a.txt"]
        );
    }

    #[gpui_kit::test]
    fn the_palette_sorts_by_each_column_and_reverses(cx: &mut TestAppContext) {
        let dir = sized_dir("sort-palette");
        let base = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
        for (ix, file) in ["c.txt", "a.txt", "e.txt", "b.txt", "d.txt"]
            .iter()
            .enumerate()
        {
            set_modified(&dir.join(file), base + Duration::from_secs(100 * ix as u64));
        }
        let mut ui = Ui::open_in(cx, dir);
        let run = |ui: &mut Ui, command: &str| {
            ui.press("secondary-shift-p")
                .type_text(command)
                .press("enter");
            ui.listed()
        };
        assert_eq!(
            run(&mut ui, "sort by modified"),
            ["dir", "d.txt", "b.txt", "e.txt", "a.txt", "c.txt"]
        );
        assert_eq!(
            run(&mut ui, "reverse sort"),
            ["dir", "c.txt", "a.txt", "e.txt", "b.txt", "d.txt"]
        );
        assert_eq!(
            run(&mut ui, "sort by size"),
            ["dir", "b.txt", "c.txt", "a.txt", "d.txt", "e.txt"]
        );
        assert_eq!(
            run(&mut ui, "sort by name"),
            ["dir", "a.txt", "b.txt", "c.txt", "d.txt", "e.txt"]
        );
    }

    #[gpui_kit::test]
    fn sorting_a_folder_that_could_not_be_listed_keeps_saying_why(cx: &mut TestAppContext) {
        let missing =
            std::env::temp_dir().join(format!("spud-pane-{}-sort-missing", std::process::id()));
        let why = error_text(&fs::read_dir(&missing).unwrap_err());
        let mut ui = Ui::open_in(cx, missing);
        assert_eq!(ui.left("pane-error"), why, "shows why to begin with");
        ui.click_header(1);
        assert_eq!(ui.left("pane-error"), why);
    }

    #[gpui_kit::test]
    fn clicking_the_other_panes_header_moves_the_focus_there(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "sort-focus");
        let pane = ui.other_pane.entity_id();
        let header = ui
            .bounds_in(pane, ("sort-by", 1usize))
            .expect("header shown");
        ui.click_at(header.center());
        ui.press("secondary-shift-n")
            .type_text("made")
            .press("enter");
        assert!(ui.other.join("made").is_dir());
    }

    #[gpui_kit::test]
    fn the_settings_key_opens_the_screen_and_esc_goes_back_to_the_pane(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "settings-open");
        ui.press("secondary-,");
        assert!(ui.shows("settings"));
        assert_eq!(
            ui.settings_rows(),
            general([
                "Reopen where I left off: on",
                "Keys: Default",
                "Check for updates: on"
            ])
        );
        ui.press("escape");
        assert!(!ui.shows("settings"));
        assert_eq!(
            ui.press("down").targets(),
            ["a.txt"],
            "keys reach the list again"
        );
    }

    #[gpui_kit::test]
    fn the_palette_opens_the_settings(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "settings-palette");
        ui.press("secondary-shift-p")
            .type_text("settings")
            .press("enter");
        assert!(ui.shows("settings"));
    }

    #[gpui_kit::test]
    fn space_flips_a_switch_and_the_file_holds_it(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "settings-flip");
        ui.press("secondary-, down space");
        assert_eq!(
            ui.settings_rows(),
            general([
                "Reopen where I left off: off",
                "Keys: Default",
                "Check for updates: on"
            ])
        );
        assert!(
            ui.settings_file().contains("[general]\nreopen = false\n"),
            "{}",
            ui.settings_file()
        );
    }

    #[gpui_kit::test]
    fn left_and_right_step_through_a_choice(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "settings-step");
        ui.press("secondary-, down secondary-down down down right");
        assert_eq!(ui.settings_rows()[2], "Default sort: Name Z→A");
        assert!(
            ui.settings_file()
                .contains("default_sort = \"name-reversed\"")
        );
        ui.press("left left");
        assert_eq!(ui.settings_rows()[2], "Default sort: Modified oldest first");
    }

    #[gpui_kit::test]
    fn delete_puts_a_setting_back_and_takes_its_line_out(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "settings-reset");
        ui.press("secondary-, down space delete");
        assert_eq!(
            ui.settings_rows(),
            general([
                "Reopen where I left off: on",
                "Keys: Default",
                "Check for updates: on"
            ])
        );
        assert!(
            !ui.settings_file().contains("reopen"),
            "{}",
            ui.settings_file()
        );
    }

    #[gpui_kit::test]
    fn clicking_a_value_changes_it(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "settings-click");
        ui.press("secondary-,");
        ui.cx
            .update_window(ui.window, |_, window, cx| {
                window.render_frame(cx);
                window.click_with_modifiers(("setting", 0usize), NONE, cx);
            })
            .unwrap();
        assert_eq!(
            ui.settings_rows(),
            general([
                "Reopen where I left off: off",
                "Keys: Default",
                "Check for updates: on"
            ])
        );
    }

    #[gpui_kit::test]
    fn the_search_finds_settings_on_every_page_and_esc_clears_it_then_closes(
        cx: &mut TestAppContext,
    ) {
        let mut ui = Ui::open(cx, "settings-search");
        ui.press("secondary-,").type_text("on top");
        assert_eq!(ui.settings_rows(), ["Folders on top: on"]);
        ui.press("escape");
        assert_eq!(
            ui.settings_rows(),
            general([
                "Reopen where I left off: on",
                "Keys: Default",
                "Check for updates: on"
            ])
        );
        assert!(!ui.press("escape").shows("settings"));
    }

    #[gpui_kit::test]
    fn the_search_finds_settings_by_the_start_of_a_word(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "settings-start");
        ui.press("secondary-,").type_text("font");
        assert_eq!(
            ui.settings_rows(),
            [
                "Font: JetBrains Mono NL",
                "Monospaced font: JetBrains Mono NL",
                "Text size: 12"
            ],
            "not Folders on top, which has f, o, n, t only here and there"
        );
        ui.press("escape").type_text("look siz");
        assert_eq!(
            ui.settings_rows(),
            ["Monospaced font: JetBrains Mono NL", "Text size: 12"],
            "each word typed, by the page or the setting's own words"
        );
    }

    #[gpui_kit::test]
    fn a_letter_typed_in_the_list_goes_to_the_search(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "settings-letter");
        ui.press("secondary-, down d o t f");
        assert_eq!(ui.settings_rows(), ["Show hidden files: off"]);
    }

    #[gpui_kit::test]
    fn up_from_the_first_setting_goes_back_to_the_search(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "settings-up");
        // Space in the search types a space; in the list it would flip the setting.
        ui.press("secondary-, down up space");
        assert_eq!(
            ui.settings_rows(),
            general([
                "Reopen where I left off: on",
                "Keys: Default",
                "Check for updates: on"
            ])
        );
        ui.type_text("default");
        assert_eq!(ui.settings_rows(), ["Default sort: Name A→Z"]);
    }

    #[gpui_kit::test]
    fn turning_folders_on_top_off_sorts_them_in_at_once(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "settings-folders");
        ui.press("secondary-, down secondary-down down space escape");
        assert_eq!(
            ui.listed(),
            ["a.txt", "b.txt", "c.txt", "d.txt", "dir", "e.txt"]
        );
    }

    #[gpui_kit::test]
    fn a_hand_edit_to_the_settings_file_applies_at_once(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "settings-edit");
        ui.edit_settings("[files]\nfolders_on_top = false\n");
        assert!(ui.until(|ui| ui.listed()[4] == "dir"), "{:?}", ui.listed());
    }

    #[gpui_kit::test]
    fn a_broken_settings_file_is_told_of_and_left_alone(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "settings-broken");
        ui.edit_settings("[files\n");
        assert!(
            ui.until(|ui| ui.note().starts_with("settings.toml line 1")),
            "{}",
            ui.note()
        );
        ui.press("secondary-, down space");
        assert_eq!(
            ui.settings_rows(),
            general([
                "Reopen where I left off: off",
                "Keys: Default",
                "Check for updates: on"
            ]),
            "applies unsaved"
        );
        assert!(ui.label_of("settings-warning").contains("aren't saved"));
        assert_eq!(ui.settings_file(), "[files\n");
    }

    #[gpui_kit::test]
    fn an_unknown_setting_in_the_file_is_named(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "settings-unknown");
        ui.edit_settings("[files]\nwhatever = 1\n");
        assert!(
            ui.until(|ui| ui.note() == "settings.toml line 2: unknown setting `files.whatever`")
        );
        ui.press("secondary-,");
        assert_eq!(
            ui.label_of("settings-warning"),
            "settings.toml line 2: unknown setting `files.whatever`"
        );
    }

    #[gpui_kit::test]
    fn the_note_about_a_settings_problem_goes_once_it_is_fixed(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "settings-fixed");
        ui.edit_settings("[files]\nwhatever = 1\n");
        assert!(ui.until(|ui| ui.note().starts_with("settings.toml line 2")));
        ui.edit_settings("[files]\nfolders_on_top = false\n");
        assert!(ui.until(|ui| ui.note().is_empty()), "{}", ui.note());
    }

    #[gpui_kit::test]
    fn a_note_told_since_a_settings_problem_stays_when_it_is_fixed(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "settings-fixed-later");
        ui.edit_settings("[files]\nwhatever = 1\n");
        assert!(ui.until(|ui| ui.note().starts_with("settings.toml line 2")));
        ui.press("secondary-z");
        let newer = ui.note();
        assert_eq!(newer, "Nothing to undo");
        ui.edit_settings("[files]\nfolders_on_top = false\n");
        assert!(ui.until(|ui| ui.listed()[4] == "dir"), "{:?}", ui.listed());
        assert_eq!(ui.note(), newer);
    }

    #[gpui_kit::test]
    fn the_settings_file_is_made_with_its_header_when_asked_for(cx: &mut TestAppContext) {
        let ui = Ui::open(cx, "settings-made");
        let made = ui.cx.update(|cx| Store::file_made(cx)).unwrap();
        assert_eq!(
            fs::read_to_string(made).unwrap(),
            spud_core::settings::HEADER
        );
    }

    /// A [`sample_dir`] with a hidden file and a hidden folder in it as well.
    fn with_hidden(name: &str) -> PathBuf {
        let dir = sample_dir(name);
        fs::write(dir.join(".profile"), "").unwrap();
        fs::create_dir(dir.join(".git")).unwrap();
        dir
    }

    #[gpui_kit::test]
    fn hidden_items_stay_hidden_until_ctrl_h_shows_them(cx: &mut TestAppContext) {
        let mut ui = Ui::open_in(cx, with_hidden("hidden-key"));
        assert_eq!(
            ui.listed(),
            ["dir", "a.txt", "b.txt", "c.txt", "d.txt", "e.txt"]
        );
        ui.press("ctrl-h");
        assert_eq!(
            ui.listed(),
            [
                ".git", "dir", ".profile", "a.txt", "b.txt", "c.txt", "d.txt", "e.txt"
            ]
        );
        assert!(
            ui.settings_file().contains("[files]\nshow_hidden = true\n"),
            "{}",
            ui.settings_file()
        );
        ui.press("ctrl-h");
        assert_eq!(ui.listed()[0], "dir");
        assert!(!ui.settings_file().contains("show_hidden"));
    }

    #[cfg(target_os = "macos")]
    #[gpui_kit::test]
    fn cmd_shift_period_shows_hidden_items_as_in_finder(cx: &mut TestAppContext) {
        let mut ui = Ui::open_in(cx, with_hidden("hidden-mac-key"));
        // macOS reports Cmd+Shift+. as Cmd+>.
        ui.press("cmd->");
        assert_eq!(ui.listed()[0], ".git");
    }

    #[gpui_kit::test]
    fn panes_start_showing_hidden_items_when_the_settings_say_so(cx: &mut TestAppContext) {
        let mut ui = Ui::open_in_set(
            cx,
            with_hidden("hidden-start"),
            "[files]\nshow_hidden = true\n",
        );
        assert_eq!(ui.listed()[0], ".git");
    }

    #[gpui_kit::test]
    fn both_panes_follow_the_hidden_files_setting(cx: &mut TestAppContext) {
        let mut ui = Ui::open_in(cx, with_hidden("hidden-both"));
        fs::write(ui.other.join(".hidden-there"), "").unwrap();
        ui.press("ctrl-h");
        assert!(
            ui.until(|ui| ui.other_listed() == [".hidden-there"]),
            "{:?}",
            ui.other_listed()
        );
    }

    #[gpui_kit::test]
    fn hidden_items_shown_are_labelled_hidden(cx: &mut TestAppContext) {
        let mut ui = Ui::open_in(cx, with_hidden("hidden-look"));
        ui.press("ctrl-h");
        assert_eq!(ui.hidden_rows(), [".git", ".profile"]);
    }

    #[gpui_kit::test]
    fn showing_and_hiding_keep_the_cursor_and_the_marks_on_their_items(cx: &mut TestAppContext) {
        let mut ui = Ui::open_in(cx, with_hidden("hidden-keep"));
        ui.press("down insert ctrl-h");
        assert_eq!(ui.targets(), ["a.txt"], "a.txt stays marked");
        assert_eq!(
            ui.press("escape").targets(),
            ["b.txt"],
            "the cursor stays on b.txt"
        );
        assert_eq!(ui.press("ctrl-h").targets(), ["b.txt"]);
    }

    #[gpui_kit::test]
    fn hiding_the_cursors_item_leaves_the_cursor_on_its_row(cx: &mut TestAppContext) {
        let mut ui = Ui::open_in(cx, with_hidden("hidden-row"));
        // Shown: .git dir .profile a.txt b.txt ...
        assert_eq!(ui.press("ctrl-h").press("down").targets(), [".profile"]);
        // Hidden: dir a.txt b.txt ...
        assert_eq!(ui.press("ctrl-h").targets(), ["b.txt"]);
    }

    #[gpui_kit::test]
    fn a_hidden_file_another_app_adds_stays_hidden(cx: &mut TestAppContext) {
        let mut ui = Ui::open_in(cx, with_hidden("hidden-added"));
        ui.watching();
        fs::write(ui.dir.join(".new"), "").unwrap();
        fs::write(ui.dir.join("new.txt"), "").unwrap();
        assert!(ui.until(|ui| ui.listed().contains(&"new.txt".to_owned())));
        assert!(!ui.listed().contains(&".new".to_owned()));
    }

    #[gpui_kit::test]
    fn show_hidden_files_comes_first_on_the_files_page(cx: &mut TestAppContext) {
        let mut ui = Ui::open_in(cx, with_hidden("hidden-screen"));
        ui.press("secondary-, down secondary-down");
        assert_eq!(ui.settings_rows()[0], "Show hidden files: off");
        ui.press("space escape");
        assert_eq!(ui.listed()[0], ".git");
    }

    #[gpui_kit::test]
    fn the_find_page_has_the_gitignore_switch_and_names_the_skip_list(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "find-page");
        ui.press("secondary-, down secondary-down secondary-down secondary-down");
        assert_eq!(ui.settings_rows(), ["Skip what .gitignore skips: on"]);
        assert_eq!(
            ui.label_of("find-skip-note"),
            "More to skip: skip under [find] in the settings file"
        );
        ui.press("space");
        assert!(
            ui.settings_file()
                .contains("[find]\nuse_gitignore = false\n"),
            "{}",
            ui.settings_file()
        );
    }

    #[gpui_kit::test]
    fn the_settings_search_finds_hidden_files_as_dotfiles(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "hidden-search");
        ui.press("secondary-,").type_text("dotfiles");
        assert_eq!(ui.settings_rows(), ["Show hidden files: off"]);
    }

    #[gpui_kit::test]
    fn the_palette_shows_and_hides_hidden_files(cx: &mut TestAppContext) {
        let mut ui = Ui::open_in(cx, with_hidden("hidden-palette"));
        ui.press("secondary-shift-p").type_text("hidden");
        let command = ui.command(0).unwrap_or_default();
        assert!(
            command.starts_with("Show or hide hidden files"),
            "{command}"
        );
        ui.press("enter");
        assert_eq!(ui.listed()[0], ".git");
    }

    #[gpui_kit::test]
    fn a_new_folder_with_a_hidden_name_says_it_is_hidden(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "hidden-new");
        ui.press("secondary-shift-n")
            .type_text(".config")
            .press("enter");
        assert!(ui.dir.join(".config").is_dir());
        assert!(!ui.listed().contains(&".config".to_owned()));
        assert_eq!(ui.note(), ".config is hidden");
    }

    #[gpui_kit::test]
    fn a_new_folder_with_a_plain_name_needs_no_note(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "hidden-new-plain");
        ui.press("secondary-shift-n")
            .type_text("plain")
            .press("enter");
        assert_eq!(ui.targets(), ["plain"]);
        assert_eq!(ui.note(), "");
    }

    #[gpui_kit::test]
    fn renaming_to_a_hidden_name_says_it_is_hidden(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "hidden-rename");
        ui.press("down f2").type_text(".a").press("enter");
        assert!(ui.exists(".a.txt"));
        assert_eq!(ui.note(), ".a.txt is hidden");
    }

    #[gpui_kit::test]
    fn a_hidden_name_needs_no_note_while_hidden_items_are_shown(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "hidden-new-shown");
        ui.press("ctrl-h secondary-shift-n")
            .type_text(".config")
            .press("enter");
        assert_eq!(ui.targets(), [".config"]);
        assert_eq!(ui.note(), "");
    }

    #[gpui_kit::test]
    fn the_hidden_files_key_in_a_name_field_stays_in_it(cx: &mut TestAppContext) {
        let mut ui = Ui::open_in(cx, with_hidden("hidden-field"));
        let keys = if cfg!(target_os = "macos") {
            "f2 ctrl-h cmd-> escape"
        } else {
            "f2 ctrl-h escape"
        };
        ui.press(keys);
        assert_eq!(ui.listed()[0], "dir");
        assert_eq!(ui.settings_file(), "");
    }

    #[gpui_kit::test]
    fn closing_the_window_remembers_each_pane_its_order_cursor_and_focus(cx: &mut TestAppContext) {
        let dir = sized_dir("remember");
        let mut other = dir.clone().into_os_string();
        other.push("-to");
        let other = PathBuf::from(other);
        fs::create_dir_all(&other).unwrap();
        let start = Start {
            panes: [dir.clone(), other.clone()].map(|dir| one(tab_state(&dir))),
            focused: 0,
            window: None,
            hidden_update: None,
        };
        let mut ui = Ui::open_started(cx, dir.clone(), other.clone(), start, true, "");
        ui.click_header(1).press("down down tab");
        assert!(ui.close_window());
        let state =
            State::read(&fs::read_to_string(ui.config.join("state.toml")).unwrap()).unwrap();
        let left = state.panes[0].clone().unwrap().tabs.remove(0);
        assert_eq!(left.dir, dir);
        assert_eq!(left.sort.name(), "size");
        assert_eq!(
            left.cursor.map(|c| (c.name, c.row)),
            Some(("c.txt".into(), 2))
        );
        assert_eq!(state.panes[1].clone().unwrap().tabs[0].dir, other);
        assert_eq!(state.focused, 1);
        assert!(state.window.is_some());
    }

    #[gpui_kit::test]
    fn a_pane_starts_in_its_remembered_order_on_its_cursor_item(cx: &mut TestAppContext) {
        let dir = sized_dir("start");
        let mut other = dir.clone().into_os_string();
        other.push("-to");
        let other = PathBuf::from(other);
        fs::create_dir_all(&other).unwrap();
        let start = Start {
            panes: [
                one(PaneState {
                    dir: dir.clone(),
                    sort: Sort::by(SortBy::Size),
                    cursor: Some(Cursor {
                        name: "a.txt".into(),
                        row: 0,
                    }),
                }),
                one(tab_state(&other)),
            ],
            focused: 1,
            window: None,
            hidden_update: None,
        };
        let mut ui = Ui::open_started(cx, dir, other, start, false, "");
        assert_eq!(
            ui.listed(),
            ["dir", "b.txt", "c.txt", "a.txt", "d.txt", "e.txt"]
        );
        assert_eq!(ui.targets(), ["a.txt"]);
        ui.press("secondary-shift-n")
            .type_text("made")
            .press("enter");
        assert!(
            ui.other.join("made").is_dir(),
            "the right pane has the focus"
        );
    }

    #[gpui_kit::test]
    fn a_cursor_item_thats_gone_leaves_the_cursor_on_its_row(cx: &mut TestAppContext) {
        let dir = sample_dir("start-gone");
        let mut other = dir.clone().into_os_string();
        other.push("-to");
        let other = PathBuf::from(other);
        fs::create_dir_all(&other).unwrap();
        let start = Start {
            panes: [
                one(PaneState {
                    dir: dir.clone(),
                    sort: Sort::default(),
                    cursor: Some(Cursor {
                        name: "gone.txt".into(),
                        row: 3,
                    }),
                }),
                one(tab_state(&other)),
            ],
            focused: 0,
            window: None,
            hidden_update: None,
        };
        let mut ui = Ui::open_started(cx, dir, other, start, false, "");
        assert_eq!(ui.targets(), ["c.txt"]);
    }

    #[gpui_kit::test]
    fn every_tab_is_remembered_between_launches(cx: &mut TestAppContext) {
        let dir = sample_dir("tabs-remember");
        let mut other = dir.clone().into_os_string();
        other.push("-to");
        let other = PathBuf::from(other);
        fs::create_dir_all(&other).unwrap();
        let start = Start {
            panes: [
                PaneTabs {
                    tabs: vec![tab_state(&dir), tab_state(&dir.join("dir"))],
                    shown: 1,
                },
                one(tab_state(&other)),
            ],
            focused: 0,
            window: None,
            hidden_update: None,
        };
        let mut ui = Ui::open_started(cx, dir.clone(), other, start, true, "");
        assert_eq!(ui.left("pane-path"), dir.join("dir").display().to_string());
        assert!(ui.close_window());
        let state =
            State::read(&fs::read_to_string(ui.config.join("state.toml")).unwrap()).unwrap();
        let left = state.panes[0].clone().unwrap();
        let dirs: Vec<PathBuf> = left.tabs.iter().map(|t| t.dir.clone()).collect();
        assert_eq!(dirs, [dir.clone(), dir.join("dir")]);
        assert_eq!(left.shown, 1);
    }

    #[gpui_kit::test]
    fn one_tab_in_each_pane_shows_no_tab_row(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "tabs-none");
        assert!(ui.tabs().is_empty());
        assert!(ui.other_tabs().is_empty());
    }

    #[gpui_kit::test]
    fn ctrl_t_opens_a_tab_on_the_same_folder_after_the_shown_one(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "tabs-new");
        let name = ui.name();
        ui.press("down down secondary-t");
        assert_eq!(ui.tabs(), [name.clone(), format!("{name} (shown)")]);
        assert_eq!(ui.left("pane-path"), ui.dir.display().to_string());
        assert_eq!(ui.targets(), ["b.txt"], "the cursor stays on its item");
        ui.press("home enter secondary-1 secondary-t");
        assert_eq!(
            ui.tabs(),
            [name.clone(), format!("{name} (shown)"), "dir".into()]
        );
    }

    #[gpui_kit::test]
    fn both_panes_draw_their_tab_row_once_either_has_tabs(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "tabs-both-rows");
        ui.press("secondary-t");
        let other = file_name(&ui.other);
        assert_eq!(ui.other_tabs(), [format!("{other} (shown)")]);
        let left = ui.pane.entity_id();
        let right = ui.other_pane.entity_id();
        let left_header = ui.bounds_in(left, ("sort-by", 0usize)).unwrap();
        let right_header = ui.bounds_in(right, ("sort-by", 0usize)).unwrap();
        assert_eq!(left_header.origin.y, right_header.origin.y);
        ui.press("secondary-w");
        assert!(ui.other_tabs().is_empty());
    }

    #[gpui_kit::test]
    fn each_tab_comes_back_as_it_was_left(cx: &mut TestAppContext) {
        let mut ui = Ui::open_in(cx, sized_dir("tabs-back"));
        let by_size = ["dir", "b.txt", "c.txt", "a.txt", "d.txt", "e.txt"];
        ui.click_header(1);
        assert_eq!(ui.listed(), by_size);
        // Marks a.txt, leaves the cursor on c.txt.
        ui.press("down down down insert up up");
        ui.press("secondary-t home enter").press("insert");
        assert_eq!(ui.targets(), ["inner.txt"]);
        ui.press("ctrl-shift-tab");
        assert_eq!(ui.left("pane-path"), ui.dir.display().to_string());
        assert_eq!(ui.listed(), by_size);
        assert_eq!(ui.targets(), ["a.txt"]);
        assert_eq!(ui.press("escape").targets(), ["c.txt"]);
        ui.press("ctrl-tab");
        assert_eq!(
            ui.left("pane-path"),
            ui.dir.join("dir").display().to_string()
        );
        assert_eq!(ui.targets(), ["inner.txt"]);
    }

    #[gpui_kit::test]
    fn next_and_previous_tab_wrap_around(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "tabs-wrap");
        let name = ui.name();
        ui.press("secondary-t home enter secondary-t");
        assert_eq!(ui.tabs(), [name.as_str(), "dir", "dir (shown)"]);
        ui.press("ctrl-tab");
        assert_eq!(
            ui.tabs(),
            [format!("{name} (shown)").as_str(), "dir", "dir"]
        );
        ui.press("ctrl-shift-tab");
        assert_eq!(ui.tabs(), [name.as_str(), "dir", "dir (shown)"]);
    }

    #[cfg(not(target_os = "macos"))]
    #[gpui_kit::test]
    fn ctrl_page_up_and_down_step_through_the_tabs(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "tab-page-keys");
        ui.press("secondary-t home enter").press("ctrl-pageup");
        assert_eq!(ui.left("pane-path"), ui.dir.display().to_string());
        ui.press("ctrl-pagedown");
        assert_eq!(
            ui.left("pane-path"),
            ui.dir.join("dir").display().to_string()
        );
    }

    #[gpui_kit::test]
    fn numbered_keys_go_to_that_tab_and_9_to_the_last(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "tabs-numbers");
        let name = ui.name();
        ui.press("secondary-t home enter secondary-t");
        ui.press("secondary-1");
        assert_eq!(
            ui.tabs(),
            [format!("{name} (shown)").as_str(), "dir", "dir"]
        );
        ui.press("secondary-2");
        assert_eq!(ui.tabs(), [name.as_str(), "dir (shown)", "dir"]);
        ui.press("secondary-9");
        assert_eq!(ui.tabs(), [name.as_str(), "dir", "dir (shown)"]);
        ui.press("secondary-1 secondary-5");
        assert_eq!(
            ui.tabs(),
            [format!("{name} (shown)").as_str(), "dir", "dir"],
            "there's no tab 5"
        );
    }

    #[gpui_kit::test]
    fn ctrl_enter_opens_the_folder_under_the_cursor_in_a_new_tab(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "tabs-ctrl-enter");
        let name = ui.name();
        ui.press("down secondary-enter");
        assert!(ui.tabs().is_empty(), "a file opens no tab");
        ui.press("home secondary-enter");
        assert_eq!(ui.tabs(), [name, "dir (shown)".into()]);
        assert_eq!(
            ui.left("pane-path"),
            ui.dir.join("dir").display().to_string()
        );
    }

    #[gpui_kit::test]
    fn middle_click_on_a_folder_opens_it_in_a_new_tab(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "tabs-middle-row");
        let name = ui.name();
        let file = ui.left_bounds(("row", 1usize)).unwrap();
        ui.middle_click_at(file.center());
        assert!(ui.tabs().is_empty(), "a file opens no tab");
        let folder = ui.left_bounds(("row", 0usize)).unwrap();
        ui.middle_click_at(folder.center());
        assert_eq!(ui.tabs(), [name, "dir (shown)".into()]);
    }

    #[gpui_kit::test]
    fn ctrl_w_closes_the_tab_and_shows_its_right_neighbour(cx: &mut TestAppContext) {
        let root = sample_dir("tabs-close");
        fs::create_dir(root.join("dir").join("deep")).unwrap();
        let mut ui = Ui::open_in(cx, root);
        let name = ui.name();
        // Each folder is listed before the keys that pick a row in it.
        ui.press("secondary-t home enter")
            .press("secondary-t home enter")
            .press("secondary-2");
        assert_eq!(ui.tabs(), [name.as_str(), "dir (shown)", "deep"]);
        ui.press("secondary-w");
        assert_eq!(ui.tabs(), [name.as_str(), "deep (shown)"]);
        ui.press("secondary-w");
        assert!(ui.tabs().is_empty(), "one tab left draws no row");
        assert_eq!(ui.left("pane-path"), ui.dir.display().to_string());
        ui.press("secondary-w");
        assert_eq!(
            ui.left("pane-path"),
            ui.dir.display().to_string(),
            "the only tab stays"
        );
    }

    #[gpui_kit::test]
    fn clicking_a_tab_shows_it_and_focuses_its_pane(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "tabs-click");
        let other = file_name(&ui.other);
        ui.press("tab secondary-t tab");
        assert_eq!(ui.other_tabs(), [other.clone(), format!("{other} (shown)")]);
        let right = ui.other_pane.entity_id();
        ui.click_tab(right, 0);
        assert_eq!(ui.other_tabs(), [format!("{other} (shown)"), other.clone()]);
        ui.press("secondary-shift-n")
            .type_text("made")
            .press("enter");
        assert!(
            ui.other.join("made").is_dir(),
            "the right pane has the focus"
        );
    }

    #[gpui_kit::test]
    fn tab_keys_do_nothing_in_a_field_or_prompt(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "tabs-fields");
        for opens in ["f2", "secondary-l", "alt-c", "shift-delete"] {
            ui.press(opens)
                .press("secondary-t secondary-enter ctrl-tab secondary-1 secondary-w");
            assert!(ui.tabs().is_empty(), "{opens}");
            ui.press("escape");
        }
        assert!(ui.exists("dir"));
    }

    #[gpui_kit::test]
    fn copy_to_the_other_pane_goes_to_its_shown_tab(cx: &mut TestAppContext) {
        let root = sample_dir("tabs-copy");
        let mut other = root.clone().into_os_string();
        other.push("-to");
        let other = PathBuf::from(other);
        let _ = fs::remove_dir_all(&other);
        fs::create_dir_all(other.join("sub")).unwrap();
        let mut ui = Ui::open_pair(cx, root, other);
        ui.press("tab secondary-t home enter tab");
        assert_eq!(ui.other_tabs().len(), 2);
        ui.press("down alt-c enter");
        assert!(ui.other.join("sub").join("a.txt").is_file());
    }

    #[gpui_kit::test]
    fn a_tab_whose_folder_went_while_hidden_goes_to_its_parent_when_shown(cx: &mut TestAppContext) {
        let root = sample_dir("tabs-gone");
        fs::create_dir(root.join("dir").join("deep")).unwrap();
        let mut ui = Ui::open_in(cx, root);
        ui.press("secondary-t home enter")
            .press("home enter")
            .press("ctrl-shift-tab");
        fs::remove_dir_all(ui.dir.join("dir")).unwrap();
        ui.press("ctrl-tab");
        assert_eq!(ui.left("pane-path"), ui.dir.display().to_string());
        assert_eq!(ui.note(), "deep was removed");
    }

    #[gpui_kit::test]
    fn switching_tabs_quickly_keeps_each_tabs_cursor_and_marks(cx: &mut TestAppContext) {
        let root = sample_dir("tabs-quick");
        fs::write(root.join("dir").join("zz.txt"), "").unwrap();
        let mut ui = Ui::open_in(cx, root);
        // Tab 1 marks a.txt with the cursor on c.txt; tab 2 marks inner.txt
        // with the cursor on zz.txt.
        ui.press("down insert down secondary-t home enter")
            .press("insert ctrl-shift-tab");
        // No listing finishes between these.
        ui.press_now("ctrl-tab ctrl-tab ctrl-tab").wait();
        assert_eq!(
            ui.left("pane-path"),
            ui.dir.join("dir").display().to_string()
        );
        assert_eq!(ui.targets(), ["inner.txt"]);
        assert_eq!(ui.press("escape").targets(), ["zz.txt"]);
        ui.press("ctrl-tab");
        assert_eq!(ui.targets(), ["a.txt"]);
        assert_eq!(ui.press("escape").targets(), ["c.txt"]);
    }

    #[gpui_kit::test]
    fn cut_items_show_dimmed_in_every_tab(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "tabs-cut");
        ui.press("down secondary-x secondary-t");
        assert_eq!(ui.tabs().len(), 2);
        assert_eq!(ui.cut_rows(), ["a.txt"]);
    }

    #[gpui_kit::test]
    fn an_operation_finished_after_switching_tabs_leaves_the_new_tabs_cursor_alone(
        cx: &mut TestAppContext,
    ) {
        let mut ui = Ui::open(cx, "tabs-op-switch");
        // A second tab on the same folder, with the cursor on c.txt.
        ui.press("secondary-t")
            .press("down down down")
            .press("ctrl-shift-tab");
        ui.press("secondary-shift-n").type_text("made");
        ui.press_now("enter ctrl-tab").wait();
        assert!(ui.listed().contains(&"made".to_string()));
        assert_eq!(ui.targets(), ["c.txt"]);
        ui.press("ctrl-shift-tab");
        assert_eq!(ui.targets(), ["made"], "its own tab lands on what it made");
    }

    #[gpui_kit::test]
    fn an_operation_whose_tab_was_closed_changes_nothing_shown(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "tabs-op-close");
        ui.press("secondary-t")
            .press("down down down")
            .press("ctrl-shift-tab");
        ui.press("secondary-shift-n").type_text("made");
        ui.press_now("enter secondary-w").wait();
        assert!(ui.tabs().is_empty());
        assert!(ui.listed().contains(&"made".to_string()));
        assert_eq!(ui.targets(), ["c.txt"]);
    }

    #[gpui_kit::test]
    fn copied_items_are_unmarked_in_the_tab_they_came_from(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "tabs-copy-marks");
        // Tab 2 marks a.txt; tab 1 marks a.txt and b.txt and copies them.
        ui.press("secondary-t")
            .press("down insert")
            .press("ctrl-shift-tab");
        ui.press("down insert insert");
        ui.press_now("alt-c enter ctrl-tab").wait();
        assert!(ui.other.join("b.txt").is_file());
        assert_eq!(ui.targets(), ["a.txt"], "the other tab's own mark stays");
        ui.press("ctrl-shift-tab");
        assert_eq!(ui.targets(), ["c.txt"], "nothing is marked");
    }

    #[gpui_kit::test]
    fn switching_tabs_off_keeps_the_shown_tab_only(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "tabs-off");
        ui.press("secondary-t")
            .press("home enter")
            .press("secondary-t secondary-2");
        assert_eq!(ui.tabs().len(), 3);
        ui.cx
            .update(|cx| Store::set(&TABS, Value::Switch(false), cx));
        ui.cx.run_until_parked();
        assert!(ui.tabs().is_empty());
        assert_eq!(
            ui.left("pane-path"),
            ui.dir.join("dir").display().to_string()
        );
        ui.press("secondary-t");
        assert!(
            ui.tabs().is_empty(),
            "tab keys do nothing while tabs are off"
        );
        ui.press("backspace");
        let folder = ui.left_bounds(("row", 0usize)).unwrap();
        ui.middle_click_at(folder.center());
        assert!(
            ui.tabs().is_empty(),
            "a middle-click on a folder opens no tab while tabs are off"
        );
        ui.press("home enter");
        ui.cx
            .update(|cx| Store::set(&TABS, Value::Switch(true), cx));
        ui.press("secondary-t");
        assert_eq!(ui.tabs(), ["dir", "dir (shown)"]);
    }

    #[gpui_kit::test]
    fn the_palette_lists_tab_commands_only_while_tabs_are_on(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "tabs-palette");
        ui.press("secondary-shift-p").type_text("new tab");
        assert!(ui.command(0).unwrap().starts_with("New tab"));
        // The first Esc clears what was typed, the second closes the palette.
        ui.press("escape escape");
        ui.cx
            .update(|cx| Store::set(&TABS, Value::Switch(false), cx));
        ui.press("secondary-shift-p").type_text("new tab");
        let rows: Vec<String> = (0..20).filter_map(|ix| ui.command(ix)).collect();
        assert!(
            rows.iter().all(|row| !row.starts_with("New tab")),
            "{rows:?}"
        );
    }

    #[gpui_kit::test]
    fn a_tab_command_takes_the_key_the_settings_file_gives_it(cx: &mut TestAppContext) {
        let dir = sample_dir("tabs-own-key");
        let mut ui = Ui::open_in_set(cx, dir, "[keys]\nnew_tab = \"F7\"\n");
        ui.press("secondary-t");
        assert!(ui.tabs().is_empty(), "the file's key replaces the default");
        ui.press("f7");
        assert_eq!(ui.tabs().len(), 2);
    }

    #[gpui_kit::test]
    fn the_close_mark_closes_its_tab(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "tabs-close-mark");
        let name = ui.name();
        ui.press("secondary-t")
            .press("home enter")
            .press("secondary-t secondary-1");
        let close = ui.left_bounds(("tab-close", 2usize)).expect("a close mark");
        ui.click_at(close.center());
        assert_eq!(ui.tabs(), [format!("{name} (shown)").as_str(), "dir"]);
    }

    #[gpui_kit::test]
    fn a_panes_only_tab_has_no_close_mark(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "tabs-only-mark");
        ui.press("secondary-t");
        let right = ui.other_pane.entity_id();
        assert!(ui.left_bounds(("tab-close", 0usize)).is_some());
        assert_eq!(ui.other_tabs().len(), 1);
        assert!(ui.bounds_in(right, ("tab-close", 0usize)).is_none());
    }

    #[gpui_kit::test]
    fn middle_click_on_a_tab_closes_it(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "tabs-middle-tab");
        ui.press("secondary-t");
        let first = ui.left_bounds(("tab", 0usize)).unwrap();
        ui.middle_click_at(first.center());
        assert!(ui.tabs().is_empty());
    }

    #[gpui_kit::test]
    fn tab_names_shrink_before_the_row_scrolls(cx: &mut TestAppContext) {
        let mut ui = open_long_tabs(cx, "tabs-shrink", 3);
        let row = ui.left_bounds("tabs").unwrap();
        for ix in 0..3usize {
            let tab = ui.left_bounds(("tab", ix)).unwrap();
            assert!(
                tab.left() >= row.left() && tab.right() <= row.right(),
                "tab {ix} at {tab:?} runs past the row at {row:?}"
            );
        }
        assert!(ui.left_bounds("tabs-more-left").is_none());
        assert!(ui.left_bounds("tabs-more-right").is_none());
    }

    #[gpui_kit::test]
    fn the_shown_tab_stays_in_view_when_the_row_scrolls(cx: &mut TestAppContext) {
        let mut ui = open_long_tabs(cx, "tabs-scroll", 12);
        ui.resize(450.);
        let inside = |ui: &mut Ui<'_>, ix: usize| {
            let row = ui.left_bounds("tabs").unwrap();
            let tab = ui.left_bounds(("tab", ix)).unwrap();
            tab.left() >= row.left() && tab.right() <= row.right()
        };
        ui.press("secondary-9");
        assert!(inside(&mut ui, 11));
        // A cut name keeps its first few letters.
        let least = ui
            .cx
            .update_window(ui.window, |_, window, _| {
                let font = window.text_style().font();
                text_width(window, "nnnn\u{2026}", font, px(PATH_TEXT))
            })
            .unwrap();
        for ix in 0..12usize {
            let tab = ui.left_bounds(("tab", ix)).unwrap();
            assert!(
                tab.size.width >= least,
                "tab {ix} is {:?} wide",
                tab.size.width
            );
        }
        assert!(ui.left_bounds("tabs-more-left").is_some());
        assert!(ui.left_bounds("tabs-more-right").is_none());
        ui.press("secondary-1");
        assert!(inside(&mut ui, 0));
        assert!(ui.left_bounds("tabs-more-right").is_some());
        assert!(ui.left_bounds("tabs-more-left").is_none());
    }

    #[gpui_kit::test]
    fn the_shown_tab_stays_in_view_when_its_name_grows(cx: &mut TestAppContext) {
        let mut ui = open_long_tabs(cx, "tabs-grow", 12);
        let last = ui.dir.join("11-a-folder-name-forty-letters-long-xxxxx");
        fs::create_dir(last.join("x")).unwrap();
        ui.resize(450.);
        ui.press("secondary-9");
        // Into a folder with a short name and back out to the long one; a frame is drawn
        // between, as the row would be on screen.
        ui.press("home enter");
        ui.left_bounds("tabs");
        ui.press("backspace");
        let row = ui.left_bounds("tabs").unwrap();
        let tab = ui.left_bounds(("tab", 11usize)).unwrap();
        assert!(
            tab.left() >= row.left() && tab.right() <= row.right(),
            "the shown tab at {tab:?} is out of {row:?}"
        );
    }

    #[gpui_kit::test]
    fn no_tab_runs_past_the_pane_at_any_text_size(cx: &mut TestAppContext) {
        let mut ui = open_long_tabs(cx, "tabs-sizes", 8);
        ui.press("secondary-9 secondary-- secondary-- secondary--");
        for size in 10..=20 {
            for width in [1000., 700., 450.] {
                ui.resize(width);
                let edge = px(width / 2.);
                let row = ui.left_bounds("tabs").unwrap();
                let shown = ui.left_bounds(("tab", 7usize)).unwrap();
                assert!(
                    row.right() <= edge,
                    "text size {size}, window {width}: the row ends at {:?}",
                    row.right()
                );
                assert!(
                    shown.left() >= row.left() && shown.right() <= row.right(),
                    "text size {size}, window {width}: the shown tab at {shown:?} is out of {row:?}"
                );
                assert!(
                    ui.left_bounds("tabs-more-right").is_none(),
                    "text size {size}, window {width}: a mark after the last tab"
                );
            }
            ui.press("secondary-=");
        }
    }

    #[cfg(target_os = "macos")]
    #[gpui_kit::test]
    fn cmd_shift_brackets_switch_tabs_on_a_mac(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "tabs-mac-brackets");
        let name = ui.name();
        ui.press("cmd-t").press("home enter");
        ui.press("cmd-{");
        assert_eq!(ui.tabs(), [format!("{name} (shown)"), "dir".into()]);
        ui.press("cmd-}");
        assert_eq!(ui.tabs(), [name, "dir (shown)".into()]);
    }

    #[cfg(target_os = "macos")]
    #[gpui_kit::test]
    fn cmd_keys_open_and_close_tabs_on_a_mac(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "tabs-mac-keys");
        let name = ui.name();
        ui.press("cmd-enter");
        assert_eq!(ui.tabs(), [name, "dir (shown)".into()]);
        ui.press("cmd-w");
        assert!(ui.tabs().is_empty());
        ui.press("cmd-t");
        assert_eq!(ui.tabs().len(), 2);
    }

    #[gpui_kit::test]
    fn an_operation_finished_after_moving_on_in_its_tab_leaves_the_pane_where_it_went(
        cx: &mut TestAppContext,
    ) {
        let mut ui = Ui::open(cx, "tabs-op-moved");
        ui.press("secondary-shift-n").type_text("made");
        ui.press_now("enter home enter").wait();
        assert_eq!(
            ui.left("pane-path"),
            ui.dir.join("dir").display().to_string()
        );
    }

    #[gpui_kit::test]
    fn a_tab_left_while_its_folder_relists_keeps_its_marks(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "tabs-reload-marks");
        ui.press("secondary-t").press("ctrl-shift-tab");
        ui.press("down insert");
        // Showing hidden files relists the folder; the tab is left before that's done. Each
        // press_now ends its update, so the settings change reaches the pane before Ctrl+Tab.
        ui.press_now("ctrl-h").press_now("ctrl-tab").wait();
        ui.press("ctrl-shift-tab");
        assert_eq!(ui.targets(), ["a.txt"]);
    }

    #[gpui_kit::test]
    fn hidden_tabs_follow_the_folders_on_top_setting(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "tabs-on-top");
        ui.press("secondary-t");
        ui.cx
            .update(|cx| Store::set(&FOLDERS_ON_TOP, Value::Switch(false), cx));
        ui.press("ctrl-tab");
        assert_eq!(
            ui.listed(),
            ["a.txt", "b.txt", "c.txt", "d.txt", "dir", "e.txt"]
        );
    }

    #[gpui_kit::test]
    fn a_listing_started_before_the_order_changed_arrives_in_the_new_order(
        cx: &mut TestAppContext,
    ) {
        let mut ui = Ui::open(cx, "sort-while-listing");
        // Showing hidden files relists the folder; the order changes before the listing is back.
        ui.press_now("ctrl-h");
        let pane = ui.pane.clone();
        ui.cx.update(|cx| {
            pane.update(cx, |pane, cx| pane.set_sort(Sort::default().reversed(), cx));
        });
        ui.wait();
        assert_eq!(
            ui.listed(),
            ["dir", "e.txt", "d.txt", "c.txt", "b.txt", "a.txt"]
        );
    }

    #[gpui_kit::test]
    fn a_tab_closed_twice_before_the_row_is_drawn_again_closes_once(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "tabs-double-close");
        let name = ui.name();
        ui.press("secondary-t secondary-t");
        assert_eq!(ui.tabs().len(), 3);
        let last = ui.left_bounds(("tab", 2usize)).unwrap().center();
        // Both clicks reach the row as it was drawn with three tabs.
        ui.cx
            .update_window(ui.window, |_, window, cx| {
                for _ in 0..2 {
                    let none = Modifiers::default();
                    window.dispatch_event(
                        PlatformInput::MouseDown(MouseDownEvent {
                            button: MouseButton::Middle,
                            position: last,
                            modifiers: none,
                            click_count: 1,
                            first_mouse: false,
                        }),
                        cx,
                    );
                    window.dispatch_event(
                        PlatformInput::MouseUp(MouseUpEvent {
                            button: MouseButton::Middle,
                            position: last,
                            modifiers: none,
                            click_count: 1,
                        }),
                        cx,
                    );
                }
            })
            .unwrap();
        ui.cx.run_until_parked();
        assert_eq!(ui.tabs(), [name.clone(), format!("{name} (shown)")]);
    }

    #[gpui_kit::test]
    fn without_reopening_panes_start_in_the_default_sort_from_the_settings(
        cx: &mut TestAppContext,
    ) {
        let mut ui = Ui::open(cx, "settings-start");
        ui.edit_settings(
            "[general]\nreopen = false\n\n[files]\ndefault_sort = \"size\"\nfolders_on_top = false\n",
        );
        assert!(ui.until(|ui| {
            ui.cx
                .read(|cx| !Store::get(cx).switch(&spud_core::settings::REOPEN))
        }));
        let state = ui.config.join("state.toml");
        fs::write(&state, "focused = 1\n").unwrap();
        let dir = ui.dir.clone();
        let start = ui
            .cx
            .read(|cx| crate::settings::start(&[], &dir, Some(&state), cx));
        assert_eq!(start.focused, 0, "nothing remembered");
        assert_eq!(
            start.panes[0].tabs[0].sort,
            Sort::by(SortBy::Size).with_folders_first(false)
        );
    }

    #[gpui_kit::test]
    fn with_reopening_spud_starts_from_what_it_remembered(cx: &mut TestAppContext) {
        let ui = Ui::open(cx, "settings-reopen");
        let state = ui.config.join("state.toml");
        fs::write(&state, "focused = 1\n").unwrap();
        let dir = ui.dir.clone();
        let start = ui
            .cx
            .read(|cx| crate::settings::start(&[], &dir, Some(&state), cx));
        assert_eq!(start.focused, 1);
    }

    #[gpui_kit::test]
    fn the_zoom_keys_step_the_text_size_and_the_zero_key_puts_it_back(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "zoom-keys");
        ui.press("secondary-= secondary-+");
        assert!(
            ui.settings_file().contains("[look]\ntext_size = 14\n"),
            "{}",
            ui.settings_file()
        );
        ui.press("secondary-- secondary-- secondary--");
        assert!(ui.settings_file().contains("text_size = 11\n"));
        ui.press("secondary-0");
        assert!(!ui.settings_file().contains("text_size"));
    }

    #[gpui_kit::test]
    fn the_settings_screen_steps_the_text_size(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "zoom-screen");
        ui.press("secondary-,").type_text("text size");
        assert_eq!(ui.settings_rows(), ["Text size: 12"]);
        ui.press("down right right");
        assert_eq!(ui.settings_rows(), ["Text size: 14"]);
        ui.press("secondary-0");
        assert_eq!(
            ui.settings_rows(),
            ["Text size: 12"],
            "the keys work here too"
        );
    }

    /// The elements drawn now whose height doesn't grow by 20/12 when the
    /// text size goes from 12 to 20 with the zoom keys, with their heights.
    fn unscaled(ui: &mut Ui) -> Vec<String> {
        let before = ui.press("secondary-0").drawn();
        ui.press(
            "secondary-= secondary-= secondary-= secondary-= secondary-= secondary-= secondary-= \
             secondary-=",
        );
        assert!(ui.settings_file().contains("text_size = 20"));
        let after = ui.drawn();
        assert!(
            after.len() >= before.len() * 2 / 3,
            "{} drawn of {}",
            after.len(),
            before.len()
        );
        let mut unscaled: Vec<String> = before
            .iter()
            // The title bar stays the height of the window's own buttons, and what fills the
            // window's height (the lists, the viewer) is as tall as the window, not the text.
            .filter(|(path, b)| {
                b.size.height > px(0.) && b.size.height < px(120.) && !path.contains("title-bar")
            })
            .filter_map(|(path, b)| {
                let a = after.get(path)?;
                let wanted = b.size.height * (20. / 12.);
                let tail = path.rsplit('/').take(3).collect::<Vec<_>>();
                // Layout snaps to whole pixels, so a row far down can be a pixel and a bit off.
                ((a.size.height - wanted).abs() > px(2.)).then(|| {
                    format!(
                        "{}: {} -> {}",
                        tail.join(" < "),
                        b.size.height,
                        a.size.height
                    )
                })
            })
            .collect();
        unscaled.sort();
        unscaled
    }

    #[gpui_kit::test]
    fn the_panes_grow_with_the_text_size(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "zoom-panes");
        ui.press("down insert");
        ui.pane
            .update(ui.cx, |pane, cx| pane.set_note("a note".into(), cx));
        assert_eq!(unscaled(&mut ui), Vec::<String>::new());
    }

    #[gpui_kit::test]
    fn the_settings_screen_grows_with_the_text_size(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "zoom-settings");
        ui.press("secondary-, down");
        assert_eq!(unscaled(&mut ui), Vec::<String>::new());
        ui.type_text("o");
        assert!(
            ui.drawn()
                .keys()
                .any(|path| path.contains("settings-heading"))
        );
        assert_eq!(unscaled(&mut ui), Vec::<String>::new(), "searching");
    }

    #[gpui_kit::test]
    fn the_palette_grows_with_the_text_size(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "zoom-palette");
        ui.press("secondary-shift-p");
        assert_eq!(unscaled(&mut ui), Vec::<String>::new());
    }

    #[gpui_kit::test]
    fn the_viewer_grows_with_the_text_size(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "zoom-viewer");
        fs::write(ui.dir.join("a.txt"), "one\ntwo\n").unwrap();
        ui.press("down space");
        assert_eq!(unscaled(&mut ui), Vec::<String>::new());
    }

    #[gpui_kit::test]
    fn the_jobs_drawer_grows_with_the_text_size(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "zoom-jobs");
        fs::write(ui.other.join("a.txt"), "x").unwrap();
        ui.press("down alt-c enter").press("secondary-j");
        assert_eq!(unscaled(&mut ui), Vec::<String>::new());
    }

    #[gpui_kit::test]
    fn the_bars_and_fields_grow_with_the_text_size(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "zoom-bars");
        ui.press("down f2");
        assert_eq!(unscaled(&mut ui), Vec::<String>::new(), "rename");
        ui.press("escape alt-c");
        assert_eq!(unscaled(&mut ui), Vec::<String>::new(), "copy bar");
        ui.press("escape secondary-l").type_text("d");
        assert_eq!(unscaled(&mut ui), Vec::<String>::new(), "path field");
        // Wide enough for the question to take one line at both sizes.
        ui.press("escape shift-delete").resize(2400.);
        assert_eq!(unscaled(&mut ui), Vec::<String>::new(), "prompt");
    }

    #[gpui_kit::test]
    fn a_window_opens_at_the_text_size_the_settings_say(cx: &mut TestAppContext) {
        let mut ui = Ui::open_in_set(cx, sample_dir("zoom-start"), "[look]\ntext_size = 20\n");
        let bar = ui.left_bounds("pane-path").unwrap();
        assert!(
            (bar.size.height - px(ink::LEGEND * 20. / 12.)).abs() < px(1.),
            "{bar:?}"
        );
    }

    #[gpui_kit::test]
    fn the_columns_widen_with_the_text_size(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "zoom-columns");
        let before = ui.left_bounds(("sort-by", 1usize)).unwrap().size.width;
        ui.press(
            "secondary-= secondary-= secondary-= secondary-= secondary-= secondary-= secondary-= \
             secondary-=",
        );
        let after = ui.left_bounds(("sort-by", 1usize)).unwrap().size.width;
        assert!(
            (after - before * (20. / 12.)).abs() < px(2.),
            "{before} -> {after}"
        );
    }

    #[gpui_kit::test]
    fn the_palette_steps_the_text_size(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "zoom-palette-commands");
        ui.press("secondary-shift-p")
            .type_text("bigger text")
            .press("enter");
        assert!(ui.settings_file().contains("text_size = 13\n"));
        ui.press("secondary-shift-p")
            .type_text("smaller text")
            .press("enter")
            .press("secondary-shift-p")
            .type_text("smaller text")
            .press("enter");
        assert!(ui.settings_file().contains("text_size = 11\n"));
        ui.press("secondary-shift-p")
            .type_text("default text size")
            .press("enter");
        assert!(!ui.settings_file().contains("text_size"));
    }

    #[gpui_kit::test]
    fn files_dropped_on_empty_space_are_copied_into_the_panes_folder(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "drop-here");
        let files = ui.files_elsewhere(&["x.txt", "y.txt"]);
        let at = ui.below_rows();
        ui.drop_files(&files, at);
        assert_eq!(fs::read_to_string(ui.dir.join("x.txt")).unwrap(), "x.txt");
        assert!(ui.dir.join("y.txt").is_file());
        assert!(files.iter().all(|f| f.is_file()), "the originals stay");
    }

    #[gpui_kit::test]
    fn files_dropped_on_a_folder_row_go_into_that_folder(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "drop-folder");
        let files = ui.files_elsewhere(&["x.txt"]);
        let at = ui.on_row(0);
        ui.drop_files(&files, at);
        assert!(ui.dir.join("dir").join("x.txt").is_file());
        assert!(!ui.exists("x.txt"));
    }

    #[gpui_kit::test]
    fn files_dropped_on_a_file_row_go_into_the_panes_folder(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "drop-file-row");
        let files = ui.files_elsewhere(&["x.txt"]);
        let at = ui.on_row(1);
        ui.drop_files(&files, at);
        assert!(ui.exists("x.txt"));
        assert!(ui.exists("a.txt"));
    }

    #[gpui_kit::test]
    fn files_dropped_on_the_other_pane_go_into_its_folder(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "drop-right");
        let from = ui.dir.join("a.txt");
        let right = ui.other_pane.entity_id();
        let status = ui.bounds_in(right, "pane-status").unwrap();
        let at = point(status.center().x, status.top() - px(20.));
        ui.drop_files(&[from], at);
        assert!(ui.other.join("a.txt").is_file());
        assert!(ui.exists("a.txt"));
    }

    #[gpui_kit::test]
    fn files_over_a_folder_row_light_it_and_say_where_they_go(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "drop-hover-row");
        let files = ui.files_elsewhere(&["x.txt", "y.txt", "z.txt"]);
        let at = ui.on_row(0);
        ui.hover_files(&files, at);
        assert_eq!(ui.lit_for_drop(), [0]);
        assert!(!ui.outlined());
        assert_eq!(ui.drop_hint(), "Copy 3 items to dir");
    }

    #[gpui_kit::test]
    fn files_over_empty_space_outline_the_pane_and_say_where_they_go(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "drop-hover-pane");
        let files = ui.files_elsewhere(&["x.txt"]);
        let at = ui.below_rows();
        ui.hover_files(&files, at);
        assert!(ui.outlined());
        assert!(ui.lit_for_drop().is_empty());
        let folder = ui.dir.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(ui.drop_hint(), format!("Copy x.txt to {folder}"));
    }

    #[gpui_kit::test]
    fn files_over_a_file_row_outline_the_pane(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "drop-hover-file");
        let files = ui.files_elsewhere(&["x.txt"]);
        let at = ui.on_row(2);
        ui.hover_files(&files, at);
        assert!(ui.outlined());
        assert!(ui.lit_for_drop().is_empty());
    }

    #[gpui_kit::test]
    fn moving_the_files_off_a_folder_row_moves_the_light(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "drop-hover-move");
        let files = ui.files_elsewhere(&["x.txt"]);
        let (folder, empty) = (ui.on_row(0), ui.below_rows());
        ui.hover_files(&files, folder)
            .file_drag(FileDropEvent::Pending { position: empty });
        assert!(ui.lit_for_drop().is_empty());
        assert!(ui.outlined());
        let folder = ui.dir.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(ui.drop_hint(), format!("Copy x.txt to {folder}"));
    }

    #[gpui_kit::test]
    fn files_over_the_other_pane_leave_this_one_alone(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "drop-hover-other");
        let files = ui.files_elsewhere(&["x.txt"]);
        let here = ui.below_rows();
        let right = ui.other_pane.entity_id();
        let status = ui.bounds_in(right, "pane-status").unwrap();
        let there = point(status.center().x, status.top() - px(20.));
        ui.hover_files(&files, here)
            .file_drag(FileDropEvent::Pending { position: there });
        assert!(!ui.outlined());
        assert_eq!(ui.drop_hint(), "");
        assert!(ui.bounds_in(right, "drop-outline").is_some());
    }

    #[gpui_kit::test]
    fn files_taken_back_out_of_the_window_leave_no_trace(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "drop-hover-exit");
        let files = ui.files_elsewhere(&["x.txt"]);
        let at = ui.on_row(0);
        ui.hover_files(&files, at).file_drag(FileDropEvent::Exited);
        assert!(ui.lit_for_drop().is_empty());
        assert!(!ui.outlined());
        assert_eq!(ui.drop_hint(), "");
        ui.click_at(at);
        assert!(!ui.dir.join("dir").join("x.txt").exists());
    }

    #[gpui_kit::test]
    fn files_let_go_outside_the_panes_go_nowhere(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "drop-outside");
        let files = ui.files_elsewhere(&["x.txt"]);
        let at = ui.below_rows();
        let status = ui.left_bounds("pane-status").unwrap();
        let outside = point(status.center().x, status.bottom() + px(6.));
        ui.hover_files(&files, at)
            .file_drag(FileDropEvent::Submit { position: outside });
        assert!(!ui.exists("x.txt"));
    }

    #[gpui_kit::test]
    fn a_drop_leaves_no_trace(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "drop-after");
        let files = ui.files_elsewhere(&["x.txt"]);
        let at = ui.on_row(0);
        ui.drop_files(&files, at);
        assert!(ui.lit_for_drop().is_empty());
        assert!(!ui.outlined());
        assert_eq!(ui.drop_hint(), "");
    }

    #[gpui_kit::test]
    fn files_already_in_the_folder_are_left_alone(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "drop-same");
        let files = [ui.dir.join("a.txt"), ui.dir.join("b.txt")];
        let at = ui.below_rows();
        ui.hover_files(&files, at);
        let folder = ui.dir.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(ui.drop_hint(), format!("Already in {folder}"));
        let before = ui.listed();
        ui.file_drag(FileDropEvent::Submit { position: at });
        assert_eq!(ui.listed(), before);
        assert!(!ui.shows("jobs-strip"));
    }

    #[gpui_kit::test]
    fn only_the_items_not_there_yet_count(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "drop-some");
        let mut files = ui.files_elsewhere(&["x.txt"]);
        files.push(ui.dir.join("a.txt"));
        let at = ui.below_rows();
        ui.hover_files(&files, at);
        assert!(ui.drop_hint().starts_with("Copy x.txt to "));
    }

    #[gpui_kit::test]
    fn a_folder_over_its_own_row_goes_to_the_folder_shown(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "drop-own-row");
        let files = [ui.dir.join("dir")];
        let at = ui.on_row(0);
        ui.hover_files(&files, at);
        assert!(ui.lit_for_drop().is_empty());
        assert!(ui.outlined());
        assert!(ui.drop_hint().starts_with("Already in "));
    }

    #[gpui_kit::test]
    fn a_folder_dropped_inside_itself_says_it_cant_go(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "drop-inside");
        fs::create_dir(ui.dir.join("dir").join("sub")).unwrap();
        ui.press("enter");
        let sub = ui.listed().iter().position(|n| n == "sub").unwrap();
        let (files, at) = ([ui.dir.join("dir")], ui.on_row(sub));
        ui.drop_files(&files, at);
        assert_eq!(ui.note(), "Can't put a folder inside itself");
        assert!(!ui.dir.join("dir").join("sub").join("dir").exists());
    }

    #[gpui_kit::test]
    fn a_drag_without_files_is_ignored(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "drop-text");
        let at = ui.on_row(0);
        ui.hover_files(&[], at);
        assert!(ui.lit_for_drop().is_empty());
        assert!(!ui.outlined());
        assert_eq!(ui.drop_hint(), "");
    }

    #[gpui_kit::test]
    fn a_finished_drop_says_what_it_copied(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "drop-note");
        let files = ui.files_elsewhere(&["x.txt", "y.txt"]);
        let at = ui.on_row(0);
        ui.drop_files(&files, at);
        let undo = if cfg!(target_os = "macos") {
            "⌘Z"
        } else {
            "Ctrl+Z"
        };
        assert_eq!(
            ui.note(),
            format!("Copied 2 items to dir \u{b7} {undo} undoes")
        );
    }

    #[gpui_kit::test]
    fn undo_removes_what_a_drop_copied(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "drop-undo");
        let files = ui.files_elsewhere(&["x.txt"]);
        let at = ui.below_rows();
        ui.drop_files(&files, at);
        assert!(ui.exists("x.txt"));
        ui.press("secondary-z");
        assert!(!ui.exists("x.txt"));
        assert!(files[0].is_file());
    }

    #[gpui_kit::test]
    fn only_the_drop_undo_would_undo_says_so(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "drop-two");
        let (first, second) = (ui.files_elsewhere(&["x.txt"]), [ui.dir.join("a.txt")]);
        let (left, right) = (ui.below_rows(), ui.below_other_rows());
        // Both are dropped before either job runs; Ctrl+Z undoes the later one.
        let events = dropping(&first, left)
            .into_iter()
            .chain(dropping(&second, right));
        ui.file_drags(events);
        assert!(ui.exists("x.txt") && ui.other.join("a.txt").is_file());
        let (left, right) = (ui.pane.entity_id(), ui.other_pane.entity_id());
        assert!(
            ui.label_in(left, "pane-note")
                .starts_with("Copied x.txt to ")
        );
        assert!(!ui.label_in(left, "pane-note").contains("undoes"));
        assert!(ui.label_in(right, "pane-note").ends_with("undoes"));
    }

    #[gpui_kit::test]
    fn a_drop_onto_names_already_there_leaves_them_to_decide_on(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "drop-clash");
        fs::write(ui.dir.join("x.txt"), "keep me").unwrap();
        let files = ui.files_elsewhere(&["x.txt"]);
        let at = ui.below_rows();
        ui.drop_files(&files, at);
        assert_eq!(fs::read_to_string(ui.dir.join("x.txt")).unwrap(), "keep me");
        assert!(ui.shows("jobs-strip"));
        assert_eq!(ui.note(), "");
    }

    #[gpui_kit::test]
    fn a_drop_keeps_the_cursor_and_the_marks(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "drop-cursor");
        ui.press("down insert insert");
        let files = ui.files_elsewhere(&["x.txt"]);
        let at = ui.on_row(0);
        ui.drop_files(&files, at);
        assert_eq!(ui.targets(), ["a.txt", "b.txt"]);
        assert_eq!(ui.cursor_row(), Some(3));
    }

    #[cfg(not(windows))]
    #[gpui_kit::test]
    fn rows_dragged_to_the_other_pane_are_copied_there(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "drag-across");
        ui.press("down insert insert");
        let (from, to) = (ui.on_row(1), ui.below_other_rows());
        ui.drag_mouse(from, to);
        let right = ui.other_pane.entity_id();
        let folder = ui.other.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(
            ui.label_in(right, "pane-drop"),
            format!("Copy 2 items to {folder}")
        );
        assert!(ui.bounds_in(right, "drop-outline").is_some());
        assert_eq!(
            ui.drop_hint(),
            "",
            "the pane they come from isn't where they go"
        );
        ui.release_mouse(to);
        assert!(ui.other.join("a.txt").is_file() && ui.other.join("b.txt").is_file());
        assert!(ui.exists("a.txt"), "the originals stay");
    }

    #[cfg(not(windows))]
    #[gpui_kit::test]
    fn a_row_dragged_onto_a_folder_in_its_pane_is_copied_into_it(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "drag-into");
        let (from, to) = (ui.on_row(1), ui.on_row(0));
        ui.drag_mouse(from, to);
        assert_eq!(ui.lit_for_drop(), [0]);
        assert_eq!(ui.drop_hint(), "Copy a.txt to dir");
        ui.release_mouse(to);
        assert!(ui.dir.join("dir").join("a.txt").is_file());
        assert!(ui.exists("a.txt"));
    }

    #[cfg(not(windows))]
    #[gpui_kit::test]
    fn a_row_dragged_within_its_folder_goes_nowhere(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "drag-stay");
        let (from, to) = (ui.on_row(1), ui.on_row(3));
        ui.drag_mouse(from, to);
        assert!(ui.drop_hint().starts_with("Already in "));
        let before = ui.listed();
        ui.release_mouse(to);
        assert_eq!(ui.listed(), before);
    }

    #[gpui_kit::test]
    fn files_dropped_right_after_a_key_press_still_land(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "drop-after-key");
        ui.press("down");
        let files = ui.files_elsewhere(&["x.txt"]);
        let at = ui.below_rows();
        ui.drop_files(&files, at);
        assert!(ui.exists("x.txt"));
    }
    /// The left pane on a fresh sample folder, with `keys` as the settings file's [keys] table.
    fn with_keys<'a>(cx: &'a mut TestAppContext, name: &str, keys: &str) -> Ui<'a> {
        Ui::open_in_set(cx, sample_dir(name), &format!("[keys]\n{keys}\n"))
    }

    #[gpui_kit::test]
    fn a_key_from_the_settings_file_runs_its_command(cx: &mut TestAppContext) {
        let mut ui = with_keys(cx, "keys-own", r#"rename = "F6""#);
        let targets = ui.press("down f6").type_text("z").press("enter").targets();
        assert_eq!(targets, ["z.txt"]);
    }

    #[gpui_kit::test]
    fn a_command_given_keys_loses_its_default_ones(cx: &mut TestAppContext) {
        let mut ui = with_keys(cx, "keys-replace", r#"rename = "F6""#);
        // With no name field open, typing finds an item.
        let targets = ui.press("down f2").type_text("e").targets();
        assert_eq!(targets, ["e.txt"]);
    }

    #[gpui_kit::test]
    fn listing_the_default_key_keeps_it(cx: &mut TestAppContext) {
        let mut ui = with_keys(cx, "keys-both", r#"rename = ["F2", "F6"]"#);
        let targets = ui.press("down f2").type_text("y").press("enter").targets();
        assert_eq!(targets, ["y.txt"]);
        let targets = ui.press("f6").type_text("z").press("enter").targets();
        assert_eq!(targets, ["z.txt"]);
    }

    #[gpui_kit::test]
    fn an_empty_list_leaves_a_command_without_a_key(cx: &mut TestAppContext) {
        let mut ui = with_keys(cx, "keys-none", "rename = []");
        let targets = ui.press("down f2").type_text("e").targets();
        assert_eq!(targets, ["e.txt"]);
    }

    #[gpui_kit::test]
    fn a_key_another_command_had_moves_to_this_one(cx: &mut TestAppContext) {
        let mut ui = with_keys(cx, "keys-taken", r#"rename = "Alt+C""#);
        let targets = ui
            .press("down alt-c")
            .type_text("z")
            .press("enter")
            .targets();
        assert_eq!(targets, ["z.txt"]);
        assert!(!ui.other.join("a.txt").exists(), "nothing copied");
        ui.press("secondary-shift-p")
            .type_text("copy to the other pane");
        assert_eq!(ui.command(0).unwrap(), "Copy to the other pane ");
    }

    #[gpui_kit::test]
    fn mod_is_cmd_on_a_mac_and_ctrl_elsewhere(cx: &mut TestAppContext) {
        let mut ui = with_keys(cx, "keys-mod", r#"new_folder = "Mod+Shift+K""#);
        ui.press("secondary-shift-k")
            .type_text("made")
            .press("enter");
        assert!(ui.exists("made"));
    }

    #[gpui_kit::test]
    fn the_palette_shows_a_commands_first_own_key(cx: &mut TestAppContext) {
        let mut ui = with_keys(cx, "keys-palette", r#"rename = ["F6", "F7"]"#);
        ui.press("secondary-shift-p").type_text("rename");
        assert_eq!(ui.command(0).unwrap(), "Rename F6");
    }

    #[gpui_kit::test]
    fn the_footer_shows_a_commands_own_key(cx: &mut TestAppContext) {
        let mut ui = with_keys(cx, "keys-footer", r#"copy_to_the_other_pane = "F5""#);
        assert_eq!(ui.left(("hint", 1usize)), "copy F5");
    }

    #[gpui_kit::test]
    fn a_command_spud_doesnt_have_is_a_problem(cx: &mut TestAppContext) {
        let mut ui = with_keys(cx, "keys-unknown", r#"renam = "F6""#);
        assert_eq!(
            ui.note(),
            "settings.toml line 2: `keys.renam` isn't a command"
        );
    }

    #[gpui_kit::test]
    fn keys_follow_a_hand_edit(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "keys-edit");
        ui.edit_settings("[keys]\nrename = \"F6\"\n");
        assert!(ui.until(|ui| ui.own_keys() == 1));
        let targets = ui.press("down f6").type_text("z").press("enter").targets();
        assert_eq!(targets, ["z.txt"]);
    }

    #[gpui_kit::test]
    fn taking_a_line_out_brings_the_default_back(cx: &mut TestAppContext) {
        let mut ui = with_keys(cx, "keys-back", r#"rename = "F6""#);
        ui.edit_settings("");
        assert!(ui.until(|ui| ui.own_keys() == 0));
        let targets = ui.press("down f2").type_text("z").press("enter").targets();
        assert_eq!(targets, ["z.txt"]);
    }

    #[gpui_kit::test]
    fn a_plain_key_still_types_in_a_name_field(cx: &mut TestAppContext) {
        // Text fields bind A with a modifier, not on its own.
        let mut ui = with_keys(cx, "keys-typing", r#"mark_all = "A""#);
        let targets = ui
            .press("down f2")
            .type_text("data")
            .press("enter")
            .targets();
        assert_eq!(targets, ["data.txt"]);
    }

    #[gpui_kit::test]
    fn a_plain_key_still_types_in_the_palette(cx: &mut TestAppContext) {
        let mut ui = with_keys(cx, "keys-palette-typing", r#"show_jobs = "J""#);
        ui.press("secondary-shift-p").type_text("jobs");
        assert!(ui.command(0).is_some());
        assert!(!ui.shows("jobs-drawer"));
    }

    #[gpui_kit::test]
    fn a_text_fields_own_keys_stay_its_own(cx: &mut TestAppContext) {
        let mut ui = with_keys(cx, "keys-field-own", r#"invert_marks = "Mod+A""#);
        ui.press("down f2 secondary-a")
            .type_text("whole")
            .press("enter");
        assert!(ui.exists("whole"), "Mod+A selected the whole name");
        ui.press("insert secondary-a");
        assert_eq!(
            ui.targets().len(),
            ui.listed().len() - 1,
            "and inverts marks in the list"
        );
    }

    #[gpui_kit::test]
    fn jobs_drawer_commands_take_keys_too(cx: &mut TestAppContext) {
        let mut ui = Ui::open_in_set(cx, sample_dir("keys-jobs"), "[keys]\nskip = \"x\"\n");
        fs::write(ui.other.join("a.txt"), "old file").unwrap();
        ui.press("down alt-c enter").press("secondary-j x");
        assert_eq!(ui.other_says("a.txt"), "old file");
        assert!(!ui.shows("jobs-strip"));
    }

    #[gpui_kit::test]
    fn commands_that_work_everywhere_take_keys_too(cx: &mut TestAppContext) {
        let mut ui = with_keys(cx, "keys-global", r#"bigger_text = "F7""#);
        ui.press("secondary-j f7");
        assert!(
            ui.settings_file().contains("text_size = 13\n"),
            "{}",
            ui.settings_file()
        );
        assert!(
            ui.settings_file().contains("bigger_text = \"F7\""),
            "the keys stay"
        );
    }

    #[gpui_kit::test]
    fn the_undo_note_names_the_undo_key(cx: &mut TestAppContext) {
        let mut ui = with_keys(cx, "keys-undo-note", r#"undo = "F9""#);
        let files = ui.files_elsewhere(&["x.txt"]);
        let at = ui.below_rows();
        ui.drop_files(&files, at);
        assert!(ui.note().ends_with("\u{b7} F9 undoes"), "{}", ui.note());
    }

    #[gpui_kit::test]
    fn without_an_undo_key_the_note_doesnt_name_one(cx: &mut TestAppContext) {
        let mut ui = with_keys(cx, "keys-undo-none", "undo = []");
        let files = ui.files_elsewhere(&["x.txt"]);
        let at = ui.below_rows();
        ui.drop_files(&files, at);
        let folder = ui.dir.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(ui.note(), format!("Copied x.txt to {folder}"));
    }

    #[gpui_kit::test]
    fn the_cut_note_names_the_paste_key(cx: &mut TestAppContext) {
        let mut ui = with_keys(cx, "keys-paste-note", r#"paste = "F10""#);
        ui.press("down secondary-x");
        assert_eq!(ui.note(), "Cut a.txt \u{b7} F10 in another folder moves it");
    }

    #[gpui_kit::test]
    fn a_key_taken_from_paste_leaves_the_cut_note_without_it(cx: &mut TestAppContext) {
        let mut ui = with_keys(cx, "keys-taken-note", r#"rename = "Mod+V""#);
        ui.press("down secondary-x");
        assert_eq!(ui.note(), "Cut a.txt");
    }

    /// Rename's default keys as the Keys page lists them.
    const RENAME_KEYS: &str = if cfg!(target_os = "macos") {
        "F2, \u{21e7}\u{23ce}"
    } else {
        "F2"
    };

    /// `key`, in GPUI's spelling, as spud shows it.
    fn shown_key(key: &'static str) -> String {
        gpui_kit::component::kbd::Kbd::format(&Keystroke::parse(key).unwrap())
    }

    #[gpui_kit::test]
    fn f1_opens_the_keys_page(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "help-f1");
        ui.press("f1");
        let rows = ui.key_rows();
        assert!(rows[0].starts_with("Open: "), "{rows:?}");
        assert!(rows.contains(&format!("Rename: {RENAME_KEYS}")), "{rows:?}");
    }

    #[gpui_kit::test]
    fn a_question_mark_in_the_file_list_opens_the_keys_page(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "help-question");
        ui.press("?");
        assert!(ui.key_rows().contains(&format!("Rename: {RENAME_KEYS}")));
    }

    #[gpui_kit::test]
    fn f1_in_the_settings_screen_goes_to_the_keys_page(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "help-from-settings");
        ui.press("secondary-,").type_text("sort").press("f1");
        assert!(ui.key_rows()[0].starts_with("Open: "));
    }

    #[gpui_kit::test]
    fn keys_is_the_last_settings_page(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "help-page");
        ui.press("secondary-, down secondary-down secondary-down secondary-down secondary-down");
        assert!(ui.key_rows()[0].starts_with("Open: "));
        ui.press("secondary-down");
        assert_eq!(
            ui.settings_rows()[0],
            "Reopen where I left off: on",
            "round to General"
        );
    }

    #[gpui_kit::test]
    fn the_keys_page_shows_the_keys_from_the_file(cx: &mut TestAppContext) {
        let mut ui = with_keys(cx, "help-own", r#"rename = ["F6", "F7"]"#);
        ui.press("f1");
        let rows = ui.key_rows();
        assert!(rows.contains(&"Rename: F6, F7".to_string()), "{rows:?}");
        assert!(
            rows.contains(&"Sort by name: no key".to_string()),
            "{rows:?}"
        );
    }

    #[gpui_kit::test]
    fn the_keys_page_lists_the_jobs_drawers_commands_too(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "help-jobs");
        ui.press("f1");
        let rows = ui.key_rows();
        assert!(rows.contains(&"Skip: s".to_string()), "{rows:?}");
        assert_eq!(rows.iter().filter(|r| r.starts_with("Undo: ")).count(), 1);
    }

    #[gpui_kit::test]
    fn the_keys_page_ends_with_the_keys_that_cant_be_changed(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "help-fixed");
        ui.press("f1");
        let fixed = ui.fixed_rows();
        let close = format!(
            "Close the preview: {}, {}",
            shown_key("space"),
            shown_key("escape")
        );
        assert!(fixed.contains(&close), "{fixed:?}");
        let clash = format!(
            "Clash rule in the copy bar: {}, {}",
            shown_key("tab"),
            shown_key("shift-tab")
        );
        assert!(fixed.contains(&clash), "{fixed:?}");
    }

    #[gpui_kit::test]
    fn the_settings_search_finds_commands_by_name(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "help-search-name");
        ui.press("secondary-,").type_text("rename");
        assert!(ui.key_rows().contains(&format!("Rename: {RENAME_KEYS}")));
    }

    #[gpui_kit::test]
    fn the_settings_search_finds_commands_by_key(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "help-search-key");
        ui.press("secondary-,").type_text("F2");
        assert_eq!(ui.key_rows(), [format!("Rename: {RENAME_KEYS}")]);
        assert_eq!(ui.settings_rows(), Vec::<String>::new());
    }

    #[gpui_kit::test]
    fn the_settings_search_finds_commands_by_the_start_of_a_word(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "help-search-word");
        ui.press("secondary-,").type_text("name");
        assert_eq!(ui.key_rows(), ["Sort by name: no key"], "not Rename");
    }

    #[gpui_kit::test]
    fn the_settings_search_finds_keys_that_cant_be_changed(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "help-search-fixed");
        ui.press("secondary-,").type_text("close the preview");
        assert!(ui.fixed_rows()[0].starts_with("Close the preview: "));
    }

    #[gpui_kit::test]
    fn the_palette_shows_keys_with_the_question_mark(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "help-palette");
        ui.press("secondary-shift-p").type_text("show keys");
        assert_eq!(
            ui.command(0).unwrap(),
            format!("Show keys {}", shown_key("?"))
        );
    }

    #[gpui_kit::test]
    fn showing_keys_can_be_given_other_keys(cx: &mut TestAppContext) {
        let mut ui = with_keys(cx, "help-own-key", r#"show_keys = "F12""#);
        ui.press("f12");
        assert!(ui.key_rows().contains(&"Show keys: F12".to_string()));
    }

    #[gpui_kit::test]
    fn the_keys_page_grows_with_the_text_size(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "zoom-keys");
        ui.press("f1");
        assert_eq!(unscaled(&mut ui), Vec::<String>::new());
    }

    #[gpui_kit::test]
    fn the_keys_page_scrolls_to_the_selected_command(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "help-scroll");
        ui.press("f1 down");
        let last = ui.key_rows().len() - 1;
        for _ in 0..last {
            ui.press("down");
        }
        let footer = ui.label_bounds("settings-footer");
        let row = ui.label_bounds(("key", last));
        assert!(
            row.bottom() <= footer.top() + px(1.),
            "{row:?} under {footer:?}"
        );
    }

    #[gpui_kit::test]
    fn down_reaches_the_keys_that_cant_be_changed(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "help-scroll-fixed");
        ui.press("f1 down");
        let rows = ui.key_rows().len() + ui.fixed_rows().len();
        for _ in 0..rows {
            ui.press("down");
        }
        let footer = ui.label_bounds("settings-footer");
        let last = ui.label_bounds(("fixed", rows - 1));
        assert!(
            last.bottom() <= footer.top() + px(1.),
            "{last:?} under {footer:?}"
        );
    }

    /// Opens the Keys page with the command labelled `label` selected in the list.
    fn on_command<'a, 'b>(ui: &'a mut Ui<'b>, label: &str) -> &'a mut Ui<'b> {
        ui.press("f1")
            .type_text(&label.to_lowercase())
            .press("down");
        // Settings the search finds too are listed before the commands.
        for _ in 0..ui.settings_rows().len() {
            ui.press("down");
        }
        ui
    }

    #[gpui_kit::test]
    fn enter_on_a_command_waits_for_its_new_key(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "set-key-wait");
        on_command(&mut ui, "Rename").press("enter");
        assert_eq!(
            ui.key_row("Rename"),
            "Rename: press the new key \u{b7} Esc cancels"
        );
    }

    #[gpui_kit::test]
    fn the_key_pressed_replaces_the_commands_keys(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "set-key-replace");
        on_command(&mut ui, "Rename").press("enter f6");
        assert_eq!(ui.key_row("Rename"), "Rename: F6");
        assert!(
            ui.settings_file().ends_with("[keys]\nrename = \"F6\"\n"),
            "{}",
            ui.settings_file()
        );
    }

    #[gpui_kit::test]
    fn a_key_set_on_the_keys_page_runs_its_command(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "set-key-runs");
        on_command(&mut ui, "Rename").press("enter f6 escape escape");
        let targets = ui.press("down f6").type_text("z").press("enter").targets();
        assert_eq!(targets, ["z.txt"]);
    }

    #[gpui_kit::test]
    fn a_key_is_written_with_mod_for_the_main_modifier(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "set-key-mod");
        on_command(&mut ui, "Rename").press("enter secondary-shift-f6");
        assert!(
            ui.settings_file().contains("rename = \"Mod+Shift+F6\""),
            "{}",
            ui.settings_file()
        );
    }

    #[gpui_kit::test]
    fn shift_enter_adds_the_key_pressed(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "set-key-add");
        on_command(&mut ui, "Rename").press("shift-enter");
        assert_eq!(
            ui.key_row("Rename"),
            "Rename: press a key to add \u{b7} Esc cancels"
        );
        ui.press("f6");
        assert_eq!(ui.key_row("Rename"), format!("Rename: {RENAME_KEYS}, F6"));
        let written = if cfg!(target_os = "macos") {
            r#"rename = ["F2", "Shift+Enter", "F6"]"#
        } else {
            r#"rename = ["F2", "F6"]"#
        };
        assert!(
            ui.settings_file().contains(written),
            "{}",
            ui.settings_file()
        );
    }

    #[gpui_kit::test]
    fn an_added_key_keeps_the_others_as_the_file_writes_them(cx: &mut TestAppContext) {
        let mut ui = with_keys(cx, "set-key-add-kept", r#"rename = "mod+r""#);
        on_command(&mut ui, "Rename").press("shift-enter f6");
        assert!(
            ui.settings_file().contains("rename = [\"mod+r\", \"F6\"]"),
            "{}",
            ui.settings_file()
        );
    }

    #[gpui_kit::test]
    fn adding_a_key_the_command_has_changes_nothing(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "set-key-add-same");
        on_command(&mut ui, "Rename").press("shift-enter f2");
        assert_eq!(ui.key_row("Rename"), format!("Rename: {RENAME_KEYS}"));
        assert_eq!(ui.settings_file(), "");
    }

    #[gpui_kit::test]
    fn esc_while_waiting_leaves_the_keys_and_the_screen(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "set-key-esc");
        on_command(&mut ui, "Rename").press("enter escape");
        assert_eq!(
            ui.key_rows(),
            [format!("Rename: {RENAME_KEYS}")],
            "the search kept"
        );
        assert_eq!(ui.settings_file(), "");
    }

    #[gpui_kit::test]
    fn a_modifier_alone_is_not_a_key(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "set-key-modifier");
        on_command(&mut ui, "Rename").press("enter shift");
        assert_eq!(
            ui.key_row("Rename"),
            "Rename: press the new key \u{b7} Esc cancels"
        );
        ui.press("f6");
        assert_eq!(ui.key_row("Rename"), "Rename: F6");
    }

    #[gpui_kit::test]
    fn delete_on_a_command_puts_its_default_keys_back(cx: &mut TestAppContext) {
        let mut ui = with_keys(cx, "set-key-default", r#"rename = "F6""#);
        on_command(&mut ui, "Rename").press("delete");
        assert_eq!(ui.key_row("Rename"), format!("Rename: {RENAME_KEYS}"));
        assert!(
            !ui.settings_file().contains("rename"),
            "{}",
            ui.settings_file()
        );
    }

    #[gpui_kit::test]
    fn a_key_another_command_has_asks_first(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "set-key-clash");
        on_command(&mut ui, "Rename").press("enter alt-c");
        let alt_c = shown_key("alt-c");
        assert_eq!(
            ui.key_row("Rename"),
            format!("Rename: {alt_c} is Copy to the other pane's. Enter take it \u{b7} Esc keep")
        );
        assert_eq!(ui.settings_file(), "");
    }

    #[gpui_kit::test]
    fn enter_takes_the_key_from_the_other_command(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "set-key-take");
        on_command(&mut ui, "Rename").press("enter alt-c enter");
        assert_eq!(
            ui.key_row("Rename"),
            format!("Rename: {}", shown_key("alt-c"))
        );
        let file = ui.settings_file();
        assert!(file.contains("copy_to_the_other_pane = []"), "{file}");
        assert!(file.contains("rename = \"Alt+C\""), "{file}");
        ui.press("escape").type_text("copy to");
        assert_eq!(
            ui.key_row("Copy to the other pane"),
            "Copy to the other pane: no key"
        );
    }

    #[gpui_kit::test]
    fn a_key_taken_from_a_command_in_the_file_leaves_its_other_keys(cx: &mut TestAppContext) {
        let mut ui = with_keys(
            cx,
            "set-key-take-kept",
            r#"copy_to_the_other_pane = ["Alt+C", "f9"]"#,
        );
        on_command(&mut ui, "Rename").press("enter alt-c enter");
        let file = ui.settings_file();
        assert!(file.contains("copy_to_the_other_pane = \"f9\""), "{file}");
    }

    #[gpui_kit::test]
    fn esc_keeps_the_key_with_the_other_command(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "set-key-keep");
        on_command(&mut ui, "Rename").press("enter alt-c escape");
        assert_eq!(ui.key_row("Rename"), format!("Rename: {RENAME_KEYS}"));
        assert_eq!(ui.settings_file(), "");
    }

    #[gpui_kit::test]
    fn a_key_that_cant_be_changed_is_refused(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "set-key-fixed");
        on_command(&mut ui, "Rename").press("enter up");
        assert_eq!(
            ui.key_row("Rename"),
            format!(
                "Rename: {} can't be changed here \u{b7} press another",
                shown_key("up")
            )
        );
        ui.press("f6");
        assert_eq!(ui.key_row("Rename"), "Rename: F6");
    }

    #[gpui_kit::test]
    fn clicking_another_row_stops_waiting(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "set-key-click");
        ui.press("f1 down enter");
        ui.cx
            .update_window(ui.window, |_, window, cx| {
                window.click(("key", 1usize), cx);
            })
            .unwrap();
        ui.press("f6");
        let rows = ui.key_rows();
        assert!(rows[0].starts_with("Open: "), "{rows:?}");
        assert!(!rows.iter().any(|r| r.ends_with(": F6")), "{rows:?}");
    }

    #[gpui_kit::test]
    fn a_clash_written_by_hand_shows_on_the_losing_row(cx: &mut TestAppContext) {
        let mut ui = with_keys(cx, "set-key-lost", "rename = \"F6\"\nnew_folder = \"F6\"");
        ui.press("f1");
        assert_eq!(ui.key_row("Rename"), "Rename: F6 (now New folder's)");
        assert_eq!(ui.key_row("New folder"), "New folder: F6");
    }

    #[gpui_kit::test]
    fn the_footer_says_how_to_change_a_commands_keys(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "set-key-hint");
        ui.press("f1");
        assert_eq!(ui.settings_hint(), "");
        ui.press("down");
        assert_eq!(
            ui.settings_hint(),
            format!(
                "{} replace \u{b7} {} add \u{b7} {} default",
                shown_key("enter"),
                shown_key("shift-enter"),
                shown_key(if cfg!(target_os = "macos") {
                    "backspace"
                } else {
                    "delete"
                })
            )
        );
        ui.press("enter");
        assert_eq!(ui.settings_hint(), "", "the waiting row says");
        ui.press("escape secondary-up");
        assert_eq!(ui.settings_hint(), "", "not on a setting");
    }

    #[gpui_kit::test]
    fn a_question_mark_types_in_a_name_field(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "help-question-field");
        ui.press("down f2").type_text("?");
        assert_eq!(ui.key_rows(), Vec::<String>::new());
    }

    #[gpui_kit::test]
    fn a_key_used_only_in_the_jobs_drawer_is_free_in_the_file_list(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "set-key-jobs-only");
        on_command(&mut ui, "Rename").press("enter o");
        assert_eq!(ui.key_row("Rename"), "Rename: o");
    }

    #[gpui_kit::test]
    fn a_key_another_jobs_command_has_asks_first(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "set-key-jobs-clash");
        on_command(&mut ui, "Skip").press("enter o");
        assert_eq!(
            ui.key_row("Skip"),
            "Skip: o is Overwrite's. Enter take it \u{b7} Esc keep"
        );
    }

    #[gpui_kit::test]
    fn a_window_wide_command_asks_for_a_key_the_file_list_uses(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "set-key-window");
        on_command(&mut ui, "Undo").press("enter f2");
        assert_eq!(
            ui.key_row("Undo"),
            "Undo: F2 is Rename's. Enter take it \u{b7} Esc keep"
        );
    }

    #[gpui_kit::test]
    fn a_key_lost_in_one_place_but_working_in_another_isnt_struck(cx: &mut TestAppContext) {
        // Settings works in the file list and the jobs drawer; Rename takes F6 in the list only.
        let mut ui = with_keys(
            cx,
            "set-key-half-lost",
            "settings = \"F6\"\nrename = \"F6\"",
        );
        ui.press("f1");
        assert_eq!(ui.key_row("Settings"), "Settings: F6");
    }

    #[gpui_kit::test]
    fn a_key_another_command_has_in_one_place_asks_even_where_this_one_has_it(
        cx: &mut TestAppContext,
    ) {
        // Settings keeps F6 in the jobs drawer; in the file list Rename has it.
        let mut ui = with_keys(cx, "set-key-half-own", "settings = \"F6\"\nrename = \"F6\"");
        on_command(&mut ui, "Settings").press("shift-enter f6");
        assert_eq!(
            ui.key_row("Settings"),
            "Settings: F6 is Rename's. Enter take it \u{b7} Esc keep"
        );
    }

    #[gpui_kit::test]
    fn a_key_added_to_a_command_bound_in_two_places_writes_its_key_once(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "set-key-two-places");
        on_command(&mut ui, "Command palette").press("shift-enter f6");
        let file = ui.settings_file();
        assert!(
            file.contains("command_palette = [\"Mod+Shift+P\", \"F6\"]"),
            "{file}"
        );
    }

    #[gpui_kit::test]
    fn turning_the_page_stops_waiting(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "set-key-page");
        ui.press("f1 down enter");
        ui.cx
            .update_window(ui.window, |_, window, cx| {
                window.click(("settings-page", 0usize), cx);
            })
            .unwrap();
        ui.press("f6");
        assert_eq!(ui.settings_file(), "");
    }

    #[gpui_kit::test]
    fn typing_in_the_search_stops_waiting(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "set-key-search");
        ui.press("f1 down enter");
        let search = ui.label_bounds("settings-search");
        ui.click_at(search.center());
        ui.type_text("ren");
        assert_eq!(ui.key_rows(), [format!("Rename: {RENAME_KEYS}")]);
        assert_eq!(ui.settings_file(), "");
    }

    #[gpui_kit::test]
    fn a_narrow_pane_drops_the_modified_column_then_the_size_column(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "narrow");
        assert_eq!(ui.columns(), [0, 1, 2]);
        assert_eq!(ui.resize(500.).columns(), [0, 1]);
        assert_eq!(ui.resize(300.).columns(), [0]);
        assert_eq!(ui.resize(1000.).columns(), [0, 1, 2]);
    }

    #[gpui_kit::test]
    fn bigger_text_drops_columns_sooner(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "narrow-zoom");
        assert_eq!(ui.resize(800.).columns(), [0, 1, 2]);
        ui.press(
            "secondary-= secondary-= secondary-= secondary-= secondary-= secondary-= secondary-=",
        );
        assert_eq!(ui.columns(), [0, 1]);
    }

    #[gpui_kit::test]
    fn the_size_and_date_columns_grow_with_the_text(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "columns-grow");
        let widths = |ui: &mut Ui| {
            let mut width = |n: usize| ui.left_bounds(("sort-by", n)).unwrap().size.width;
            (width(1), width(2))
        };
        let (size, date) = widths(&mut ui);
        ui.press(
            "secondary-= secondary-= secondary-= secondary-= secondary-= secondary-= secondary-=",
        )
        .resize(2000.);
        let (bigger_size, bigger_date) = widths(&mut ui);
        assert!(bigger_size > size * 1.4, "{size:?} -> {bigger_size:?}");
        assert!(bigger_date > date * 1.4, "{date:?} -> {bigger_date:?}");
    }

    #[gpui_kit::test]
    fn no_column_runs_past_the_pane_at_any_text_size(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "narrow-sizes");
        ui.press("secondary-- secondary-- secondary--");
        for size in 10..=20 {
            assert!(ui.settings_file().contains(&format!("text_size = {size}")) || size == 12);
            for width in [1000., 800., 600., 500., 400., 300.] {
                let last = *ui.resize(width).columns().last().unwrap();
                let header = ui.left_bounds(("sort-by", last)).unwrap();
                assert!(
                    header.right() <= px(width / 2.),
                    "text size {size}, window {width}: column {last} ends at {:?}",
                    header.right()
                );
            }
            ui.press("secondary-=");
        }
    }

    #[gpui_kit::test]
    fn a_pane_sorted_by_a_dropped_column_keeps_its_order(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "narrow-sort");
        for (name, size) in [("a.txt", 3), ("b.txt", 1), ("c.txt", 2)] {
            fs::write(ui.dir.join(name), "x".repeat(size)).unwrap();
        }
        ui.press("secondary-r").click_header(1);
        let by_size = ui.listed();
        ui.resize(300.).press("secondary-r");
        assert_eq!(ui.columns(), [0]);
        assert_eq!(ui.listed(), by_size);
    }

    #[gpui_kit::test]
    fn the_footer_gives_up_hints_from_the_first_keeping_keys_and_commands_last(
        cx: &mut TestAppContext,
    ) {
        let mut ui = Ui::open(cx, "footer-narrow");
        let mut shown = Vec::new();
        for width in (60..=1000).rev().step_by(20) {
            shown.push(ui.resize(width as f32).hints());
        }
        assert_eq!(shown.first().unwrap(), &[0, 1, 2, 3, 4]);
        assert!(shown.last().unwrap().is_empty());
        for (wider, narrower) in shown.iter().zip(&shown[1..]) {
            assert!(
                narrower.len() <= wider.len() && wider.ends_with(narrower),
                "{wider:?} -> {narrower:?}"
            );
        }
    }

    #[gpui_kit::test]
    fn no_hint_runs_past_the_window_at_any_text_size(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "footer-sizes");
        ui.press("secondary-- secondary-- secondary--");
        for size in 10..=20 {
            for width in [1000., 800., 600., 450., 300.] {
                let shown = ui.resize(width).hints();
                assert!(shown.iter().copied().eq(5 - shown.len()..5), "{shown:?}");
                for hint in shown {
                    let right = ui.bounds_of(("hint", hint)).unwrap().right();
                    assert!(
                        right <= px(width),
                        "text size {size}, window {width}: hint {hint} ends at {right:?}"
                    );
                }
            }
            ui.press("secondary-=");
        }
    }

    #[gpui_kit::test]
    fn no_name_or_position_runs_past_the_pane_at_any_text_size(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "names-sizes");
        let long = "a-long-file-name-that-no-narrow-pane-has-room-for-at-all.txt";
        fs::write(ui.dir.join(long), "x").unwrap();
        ui.press("secondary-r secondary-- secondary-- secondary--");
        let row = ui.listed().iter().position(|name| name == long).unwrap();
        for size in 10..=20 {
            for width in [1000., 600., 450., 350.] {
                ui.resize(width);
                let edge = px(width / 2.);
                let name = ui.left_bounds(("name", row)).unwrap().right();
                let position = ui.left_bounds("pane-position").unwrap().right();
                assert!(
                    name <= edge,
                    "text size {size}, window {width}: the name ends at {name:?}"
                );
                assert!(
                    position <= edge,
                    "text size {size}, window {width}: the position ends at {position:?}"
                );
            }
            ui.press("secondary-=");
        }
    }

    #[gpui_kit::test]
    fn a_note_is_cut_only_once_the_summary_and_the_free_space_are_gone(cx: &mut TestAppContext) {
        let dir = sample_dir("note-narrow");
        let drives = drives_in(&dir, &["alpha"]);
        crate::drives::source::set_volumes(drives.clone());
        crate::drives::source::hold_eject(&drives[0].root);
        let mut ui = Ui::open_in(cx, dir);
        ui.press("secondary-shift-d").press("secondary-e");
        crate::drives::source::finish_eject(
            &drives[0].root,
            Err("a program has a file open on it".into()),
        );
        ui.wait();
        let whole = ui
            .resize(2000.)
            .left_bounds("pane-note")
            .unwrap()
            .size
            .width;
        let mut cut = false;
        for width in (200..=2000).rev().step_by(50) {
            ui.resize(width as f32);
            let note = ui.left_bounds("pane-note").unwrap().size.width;
            let rest = ["pane-summary", "pane-free"]
                .map(|id| ui.left_bounds(id).map_or(px(0.), |b| b.size.width));
            let position = ui.left_bounds("pane-position").unwrap();
            assert!(position.right() <= px(width as f32 / 2.), "window {width}");
            if note < whole - px(1.) {
                cut = true;
                assert!(
                    rest.iter().all(|&w| w < px(1.)),
                    "window {width}: the note is cut to {note:?} of {whole:?} beside {rest:?}"
                );
            }
        }
        assert!(cut, "the narrowest window cuts it");
    }

    /// The keys that go back and forward through a tab's history here.
    const BACK: &str = if cfg!(target_os = "macos") {
        "cmd-["
    } else {
        "alt-left"
    };
    const FORWARD: &str = if cfg!(target_os = "macos") {
        "cmd-]"
    } else {
        "alt-right"
    };

    #[gpui_kit::test]
    fn back_returns_to_the_folder_left_with_the_cursor_on_its_item_and_forward_comes_again(
        cx: &mut TestAppContext,
    ) {
        let mut ui = Ui::open(cx, "history-back");
        let (dir, other) = (ui.dir.display().to_string(), ui.other.display().to_string());
        ui.press("down down down");
        assert_eq!(ui.targets(), ["c.txt"]);
        ui.press("secondary-l").type_text(&other).press("enter");
        assert_eq!(ui.left("pane-path"), other);
        ui.press(BACK);
        assert_eq!(ui.left("pane-path"), dir);
        assert_eq!(ui.targets(), ["c.txt"]);
        ui.press(FORWARD);
        assert_eq!(ui.left("pane-path"), other);
    }

    #[gpui_kit::test]
    fn going_somewhere_new_after_going_back_leaves_nothing_ahead(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "history-fork");
        let (dir, other) = (ui.dir.display().to_string(), ui.other.display().to_string());
        ui.press("enter").press(BACK);
        assert_eq!(ui.left("pane-path"), dir);
        ui.press("secondary-l").type_text(&other).press("enter");
        ui.press(FORWARD);
        assert_eq!(ui.left("pane-path"), other);
        ui.press(BACK);
        assert_eq!(ui.left("pane-path"), dir);
    }

    #[gpui_kit::test]
    fn going_up_is_a_step_back_goes_down_again(cx: &mut TestAppContext) {
        let root = sample_dir("history-up");
        let mut ui = Ui::open_in(cx, root.join("dir"));
        ui.press("backspace");
        assert_eq!(ui.left("pane-path"), root.display().to_string());
        ui.press(BACK);
        assert_eq!(ui.left("pane-path"), root.join("dir").display().to_string());
        drop(ui);
        fs::remove_dir_all(root).unwrap();
    }

    #[gpui_kit::test]
    fn listing_the_folder_shown_again_is_not_a_step(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "history-same");
        let dir = ui.dir.display().to_string();
        let inner = ui.dir.join("dir").display().to_string();
        ui.press("enter");
        // A refresh, an operation's listing, and going to the folder shown.
        ui.press("secondary-r");
        ui.press("secondary-shift-n")
            .type_text("new")
            .press("enter");
        ui.press("secondary-l").type_text(&inner).press("enter");
        assert_eq!(ui.left("pane-path"), inner);
        ui.press(BACK);
        assert_eq!(ui.left("pane-path"), dir);
    }

    #[gpui_kit::test]
    fn each_tab_goes_back_through_its_own_folders_and_a_new_tab_has_none(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "history-tabs");
        let dir = ui.dir.display().to_string();
        let inner = ui.dir.join("dir").display().to_string();
        ui.press("enter").press("secondary-t");
        ui.press(BACK);
        assert_eq!(ui.left("pane-path"), inner);
        ui.press("ctrl-tab").press(BACK);
        assert_eq!(ui.left("pane-path"), dir);
    }

    #[gpui_kit::test]
    fn a_folder_gone_since_is_skipped_and_named(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "history-gone");
        let (dir, other) = (ui.dir.display().to_string(), ui.other.display().to_string());
        ui.press("enter")
            .press("secondary-l")
            .type_text(&other)
            .press("enter");
        fs::remove_dir_all(ui.dir.join("dir")).unwrap();
        ui.press(BACK);
        assert_eq!(ui.left("pane-path"), dir);
        assert_eq!(ui.note(), "Skipped dir: it's gone");
    }

    #[gpui_kit::test]
    fn with_every_folder_behind_gone_the_pane_stays_and_says_so(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "history-all-gone");
        let other = ui.other.display().to_string();
        ui.press("enter")
            .press("secondary-l")
            .type_text(&other)
            .press("enter");
        fs::remove_dir_all(&ui.dir).unwrap();
        ui.press(BACK);
        assert_eq!(ui.left("pane-path"), other);
        assert_eq!(ui.note(), "Skipped 2 folders that are gone");
        ui.press(BACK);
        assert_eq!(ui.left("pane-path"), other);
    }

    #[gpui_kit::test]
    fn leaving_a_folder_still_being_listed_remembers_where_its_cursor_was_going(
        cx: &mut TestAppContext,
    ) {
        let root = sample_dir("history-loading");
        for n in 1..=3 {
            fs::create_dir(root.join(format!("dir-{n}"))).unwrap();
        }
        let deep = root.join("dir-3");
        for name in ["a.txt", "b.txt", "c.txt", "d.txt", "e.txt"] {
            fs::write(deep.join(name), "").unwrap();
        }
        let mut ui = Ui::open_in(cx, root);
        // Into dir-3 on row 3, and out again before its rows arrive: the rows
        // on screen are still the ones of the folder above.
        ui.press("down down down").press_now("enter");
        ui.press("backspace").press(BACK);
        assert_eq!(ui.left("pane-path"), deep.display().to_string());
        assert_eq!(ui.targets(), ["a.txt"]);
    }

    #[gpui_kit::test]
    fn going_elsewhere_while_back_looks_for_its_folder_wins(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "history-race");
        let dir = ui.dir.display().to_string();
        ui.press("enter").press_now(BACK).press("backspace");
        assert_eq!(ui.left("pane-path"), dir);
    }

    #[gpui_kit::test]
    fn going_back_and_forward_can_be_given_keys_and_run_from_the_palette(cx: &mut TestAppContext) {
        let dir = sample_dir("history-commands");
        let mut ui = Ui::open_in_set(cx, dir.clone(), "[keys]\ngo_back = \"F9\"\n");
        let inner = dir.join("dir").display().to_string();
        ui.press("enter").press("f9");
        assert_eq!(ui.left("pane-path"), dir.display().to_string());
        ui.press("secondary-shift-p")
            .type_text("go forward")
            .press("enter");
        assert_eq!(ui.left("pane-path"), inner);
    }

    #[gpui_kit::test]
    fn the_mouse_side_buttons_go_back_and_forward_in_the_pane_under_the_pointer(
        cx: &mut TestAppContext,
    ) {
        let mut ui = Ui::open(cx, "history-mouse");
        let dir = ui.dir.display().to_string();
        let inner = ui.dir.join("dir").display().to_string();
        let back = MouseButton::Navigate(NavigationDirection::Back);
        let forward = MouseButton::Navigate(NavigationDirection::Forward);
        ui.press("enter").press("tab");
        // Over the status line, where no file list takes the focus by itself.
        let at = ui.left_bounds("pane-status").unwrap().center();
        ui.click_button_at(at, back);
        assert_eq!(ui.left("pane-path"), dir);
        // The pane under the pointer has the focus now, so a key acts on it.
        ui.press(FORWARD);
        assert_eq!(ui.left("pane-path"), inner);
        ui.press("tab").click_button_at(at, back).press("tab");
        ui.click_button_at(at, forward);
        assert_eq!(ui.left("pane-path"), inner);
        ui.press(BACK);
        assert_eq!(ui.left("pane-path"), dir);
    }

    #[gpui_kit::test]
    fn the_history_keys_do_nothing_from_a_name_field(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "history-field");
        let inner = ui.dir.join("dir").display().to_string();
        ui.press("enter");
        for opens in ["f2", "secondary-l", "secondary-shift-n"] {
            ui.press(opens).press(BACK).press(FORWARD).press("escape");
            assert_eq!(ui.left("pane-path"), inner, "{opens}");
        }
    }

    /// The key that bookmarks the folder shown, and the one that opens the
    /// bookmark picker, as spud shows them.
    const BOOKMARK_KEY: &str = if cfg!(target_os = "macos") {
        "⌘D"
    } else {
        "Ctrl+D"
    };
    const PICK_KEY: &str = if cfg!(target_os = "macos") {
        "⌘B"
    } else {
        "Ctrl+B"
    };

    /// `path` as a settings file can give it on any OS: a literal string.
    fn toml_path(path: &Path) -> String {
        format!("'{}'", path.display())
    }

    /// A `[bookmarks]` table listing each `(name, folder)`.
    fn bookmarks_table(bookmarks: &[(&str, &Path)]) -> String {
        let lines: String = bookmarks
            .iter()
            .map(|(name, dir)| format!("\"{name}\" = {}\n", toml_path(dir)))
            .collect();
        format!("[bookmarks]\n{lines}")
    }

    impl Ui<'_> {
        /// The rows of the open Open with picker.
        fn app_rows(&mut self) -> Vec<String> {
            self.cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    (0usize..)
                        .map_while(|ix| window.try_find(("app", ix)))
                        .map(|row| row.label().unwrap_or_default().to_string())
                        .collect()
                })
                .unwrap()
        }

        /// What row `ix` of the open bookmark picker says, if it shows.
        fn bookmark(&mut self, ix: usize) -> Option<String> {
            self.cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    let row = window.try_find(("bookmark", ix))?;
                    Some(row.label().unwrap_or_default().to_string())
                })
                .unwrap()
        }

        /// The rows of the open bookmark picker.
        fn bookmark_rows(&mut self) -> Vec<String> {
            (0..).map_while(|ix| self.bookmark(ix)).collect()
        }

        /// The bookmarks the settings file lists, each as its name and folder.
        fn bookmarks_in_file(&self) -> Vec<(String, PathBuf)> {
            let text = self.settings_file();
            let (settings, _) = Settings::load(&text, &Settings::default(), &|_| true).unwrap();
            settings
                .bookmarks()
                .iter()
                .map(|b| (b.name.clone(), b.path.clone()))
                .collect()
        }
    }

    /// A picker row as it reads: the name, the folder as bookmarks show it,
    /// and whether it's missing.
    fn picker_row(name: &str, dir: &Path, missing: bool) -> String {
        let row = format!("{name} {}", short_path(dir));
        if missing {
            format!("{row} missing")
        } else {
            row
        }
    }

    #[gpui_kit::test]
    fn the_bookmark_key_lists_the_folder_shown_and_says_so(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "bookmark-add");
        let inner = ui.dir.join("dir");
        ui.press("enter").press("secondary-d");
        assert_eq!(
            ui.note(),
            format!("Bookmarked dir · {PICK_KEY} lists bookmarks")
        );
        assert_eq!(ui.bookmarks_in_file(), [("dir".to_string(), inner)]);
    }

    #[gpui_kit::test]
    fn a_folder_bookmarked_already_is_only_named(cx: &mut TestAppContext) {
        let dir = sample_dir("bookmark-again");
        let settings = bookmarks_table(&[("mine", &dir)]);
        let mut ui = Ui::open_in_set(cx, dir, &settings);
        ui.press("secondary-d");
        assert_eq!(ui.note(), "Already bookmarked as mine");
        assert_eq!(ui.settings_file(), settings);
    }

    #[gpui_kit::test]
    fn a_bookmark_name_taken_by_another_folder_gets_a_number(cx: &mut TestAppContext) {
        let dir = sample_dir("bookmark-clash");
        let mut other = dir.clone().into_os_string();
        other.push("-to");
        let other = PathBuf::from(other);
        let mut ui = Ui::open_in_set(cx, dir.clone(), &bookmarks_table(&[("dir", &other)]));
        ui.press("enter").press("secondary-d");
        assert_eq!(
            ui.note(),
            format!("Bookmarked dir 2 · {PICK_KEY} lists bookmarks")
        );
        assert_eq!(
            ui.bookmarks_in_file(),
            [
                ("dir".to_string(), other),
                ("dir 2".to_string(), dir.join("dir"))
            ]
        );
    }

    #[gpui_kit::test]
    fn bookmarking_with_a_broken_settings_file_lasts_the_session(cx: &mut TestAppContext) {
        let dir = sample_dir("bookmark-broken");
        let mut ui = Ui::open_in_set(cx, dir, "[files\n");
        ui.press("enter").press("secondary-d");
        assert_eq!(
            ui.note(),
            "Bookmarked dir (not saved: settings.toml has a problem)"
        );
        assert_eq!(ui.settings_file(), "[files\n");
        ui.press("secondary-b");
        assert_eq!(
            ui.bookmark_rows(),
            [picker_row("dir", &ui.dir.join("dir"), false)]
        );
    }

    #[gpui_kit::test]
    fn the_picker_lists_bookmarks_in_the_files_order_for_the_focused_pane(cx: &mut TestAppContext) {
        let dir = sample_dir("bookmark-list");
        let inner = dir.join("dir");
        let settings = bookmarks_table(&[("zed", &inner), ("ada", &dir)]);
        let mut ui = Ui::open_in_set(cx, dir.clone(), &settings);
        ui.press("secondary-b");
        assert_eq!(
            ui.bookmark_rows(),
            [
                picker_row("zed", &inner, false),
                picker_row("ada", &dir, false)
            ]
        );
        assert_eq!(
            ui.label_of("bookmark-picker"),
            "Go to a bookmark in the left pane"
        );
        let hint = if cfg!(target_os = "macos") {
            "⏎ go · ⌘⏎ new tab · ⌦ remove"
        } else {
            "Enter go · Ctrl+Enter new tab · Del remove"
        };
        assert_eq!(ui.label_of("bookmark-keys"), hint);
        // Esc closes the picker once its update is over, as between two real key presses.
        ui.press("escape").press("tab secondary-b");
        assert_eq!(
            ui.label_of("bookmark-picker"),
            "Go to a bookmark in the right pane"
        );
        ui.press("enter");
        assert_eq!(ui.left("pane-path"), dir.display().to_string());
        let right = ui.cx.read(|cx| ui.other_pane.read(cx).dir().to_path_buf());
        assert_eq!(right, inner);
    }

    #[gpui_kit::test]
    fn typing_in_the_picker_keeps_the_bookmarks_it_matches(cx: &mut TestAppContext) {
        let dir = sample_dir("bookmark-filter");
        let inner = dir.join("dir");
        let settings = bookmarks_table(&[("alpha", &dir), ("fjörd", &inner)]);
        let mut ui = Ui::open_in_set(cx, dir, &settings);
        ui.press("secondary-b").type_text("ö");
        assert_eq!(ui.bookmark_rows(), [picker_row("fjörd", &inner, false)]);
    }

    #[gpui_kit::test]
    fn enter_in_the_picker_goes_to_the_bookmark_and_back_returns(cx: &mut TestAppContext) {
        let dir = sample_dir("bookmark-go");
        let inner = dir.join("dir");
        let mut ui = Ui::open_in_set(cx, dir.clone(), &bookmarks_table(&[("in", &inner)]));
        ui.press("down down secondary-b enter");
        assert_eq!(ui.left("pane-path"), inner.display().to_string());
        assert_eq!(ui.bookmark_rows(), Vec::<String>::new());
        assert_eq!(
            ui.targets(),
            ["inner.txt"],
            "the cursor is on the first row"
        );
        ui.press(BACK);
        assert_eq!(ui.left("pane-path"), dir.display().to_string());
        assert_eq!(ui.targets(), ["b.txt"]);
    }

    #[gpui_kit::test]
    fn the_new_tab_key_in_the_picker_opens_the_bookmark_in_a_new_tab(cx: &mut TestAppContext) {
        let dir = sample_dir("bookmark-tab");
        let inner = dir.join("dir");
        let mut ui = Ui::open_in_set(cx, dir.clone(), &bookmarks_table(&[("in", &inner)]));
        ui.press("secondary-b secondary-enter");
        assert_eq!(ui.tabs().len(), 2);
        assert_eq!(ui.left("pane-path"), inner.display().to_string());
        ui.press("secondary-w");
        ui.cx
            .update(|cx| Store::set(&TABS, Value::Switch(false), cx));
        ui.press("secondary-b");
        let hint = if cfg!(target_os = "macos") {
            "⏎ go · ⌦ remove"
        } else {
            "Enter go · Del remove"
        };
        assert_eq!(ui.label_of("bookmark-keys"), hint);
        ui.press("secondary-enter");
        assert_eq!(ui.left("pane-path"), inner.display().to_string());
    }

    #[gpui_kit::test]
    fn a_tab_shown_while_a_bookmark_is_looked_for_stays_where_it_is(cx: &mut TestAppContext) {
        let dir = sample_dir("bookmark-race");
        let inner = dir.join("dir");
        let mut ui = Ui::open_in_set(cx, dir.clone(), &bookmarks_table(&[("in", &inner)]));
        ui.press("secondary-t secondary-b").press_now("enter");
        ui.press("ctrl-tab");
        assert_eq!(ui.left("pane-path"), dir.display().to_string());
    }

    #[gpui_kit::test]
    fn delete_at_the_end_of_the_typed_text_removes_the_bookmark(cx: &mut TestAppContext) {
        let dir = sample_dir("bookmark-remove");
        let inner = dir.join("dir");
        let settings = bookmarks_table(&[("one", &dir), ("two", &inner)]);
        let mut ui = Ui::open_in_set(cx, dir.clone(), &settings);
        ui.press("secondary-b delete");
        assert_eq!(ui.bookmark_rows(), [picker_row("two", &inner, false)]);
        assert_eq!(ui.bookmarks_in_file(), [("two".to_string(), inner.clone())]);
        // Inside the typed text, Delete deletes a letter.
        ui.type_text("t").press("left delete");
        assert_eq!(ui.bookmarks_in_file(), [("two".to_string(), inner.clone())]);
        ui.type_text("w").press("delete");
        assert_eq!(ui.bookmark_rows(), Vec::<String>::new());
        assert_eq!(ui.bookmarks_in_file(), []);
        assert!(ui.settings_file().starts_with("[bookmarks]\n"));
    }

    #[gpui_kit::test]
    fn escape_closes_the_picker_and_keys_reach_the_list_again(cx: &mut TestAppContext) {
        let dir = sample_dir("bookmark-escape");
        let mut ui = Ui::open_in_set(cx, dir.clone(), &bookmarks_table(&[("here", &dir)]));
        let targets = ui.press("secondary-b escape down").targets();
        assert_eq!(ui.bookmark_rows(), Vec::<String>::new());
        assert_eq!(targets, ["a.txt"]);
    }

    #[gpui_kit::test]
    fn a_missing_bookmark_is_marked_and_going_there_says_so(cx: &mut TestAppContext) {
        let dir = sample_dir("bookmark-missing");
        let gone = dir.join("gone");
        let mut ui = Ui::open_in_set(cx, dir.clone(), &bookmarks_table(&[("gone", &gone)]));
        ui.press("secondary-b");
        assert_eq!(ui.bookmark_rows(), [picker_row("gone", &gone, true)]);
        ui.press("enter");
        assert_eq!(ui.left("pane-path"), dir.display().to_string());
        assert_eq!(ui.note(), format!("{} isn't there", short_path(&gone)));
    }

    #[gpui_kit::test]
    fn editing_the_bookmarks_in_the_file_updates_an_open_picker(cx: &mut TestAppContext) {
        let dir = sample_dir("bookmark-edit");
        let inner = dir.join("dir");
        let mut ui = Ui::open_in_set(cx, dir.clone(), &bookmarks_table(&[("one", &dir)]));
        ui.press("secondary-b");
        ui.edit_settings(&bookmarks_table(&[("one", &dir), ("two", &inner)]));
        assert!(ui.until(|ui| ui.bookmark_rows().len() == 2));
    }

    #[gpui_kit::test]
    fn with_no_bookmarks_the_picker_says_how_to_make_one(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "bookmark-none");
        ui.press("secondary-b");
        assert_eq!(
            ui.label_of("bookmarks-none"),
            format!("No bookmarks yet · {BOOKMARK_KEY} bookmarks the folder you're in")
        );
        assert_eq!(
            ui.label_of("bookmark-keys"),
            "",
            "nothing to go to or remove"
        );
    }

    #[gpui_kit::test]
    fn the_bookmark_keys_do_nothing_from_a_name_field_or_a_prompt(cx: &mut TestAppContext) {
        let dir = sample_dir("bookmark-field");
        let mut ui = Ui::open_in_set(cx, dir.clone(), &bookmarks_table(&[("here", &dir)]));
        ui.press("enter");
        for opens in ["f2", "secondary-l", "secondary-shift-n", "shift-delete"] {
            ui.press(opens).press("secondary-d secondary-b");
            assert_eq!(ui.bookmark_rows(), Vec::<String>::new(), "{opens}");
            ui.press("escape");
            assert_eq!(ui.bookmarks_in_file().len(), 1, "{opens}");
        }
    }

    #[gpui_kit::test]
    fn the_bookmark_commands_can_be_given_keys_and_run_from_the_palette(cx: &mut TestAppContext) {
        let dir = sample_dir("bookmark-commands");
        let mut ui = Ui::open_in_set(cx, dir.clone(), "[keys]\nbookmark_this_folder = \"F9\"\n");
        ui.press("f9");
        assert_eq!(ui.bookmarks_in_file().len(), 1);
        ui.press("secondary-shift-p")
            .type_text("go to a bookmark")
            .press("enter");
        assert_eq!(ui.bookmark_rows().len(), 1);
    }

    impl Ui<'_> {
        /// The rows of the open drive picker.
        fn drive_rows(&mut self) -> Vec<String> {
            self.cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    (0usize..)
                        .map_while(|ix| window.try_find(("drive", ix)))
                        .map(|row| row.label().unwrap_or_default().to_string())
                        .collect()
                })
                .unwrap()
        }

        /// Lets a second pass, the drive picker's wait between listings.
        fn tick(&mut self) -> &mut Self {
            self.cx.executor().advance_clock(Duration::from_secs(1));
            self.cx.run_until_parked();
            self
        }
    }

    /// Stand-in drives at folders called `names` in `dir`, made for the
    /// test, so going to one really goes there.
    fn drives_in(dir: &Path, names: &[&str]) -> Vec<Volume> {
        names
            .iter()
            .map(|name| {
                let root = dir.join(name);
                fs::create_dir_all(&root).unwrap();
                Volume {
                    root,
                    letter: None,
                    name: (*name).into(),
                    kind: Kind::External,
                    file_system: Some("exfat".into()),
                    offline: false,
                    device: None,
                    mounted: true,
                }
            })
            .collect()
    }

    /// A drive row as it reads with no details yet.
    fn drive_row(drive: &Volume) -> String {
        format!("{} {} exfat ext", drive.name, short_path(&drive.root))
    }

    /// The drive picker's key line, as spud shows it.
    const DRIVE_KEYS: &str = if cfg!(target_os = "macos") {
        "⏎ go · ⌘⏎ new tab · ⌘E eject"
    } else {
        "Enter go · Ctrl+Enter new tab · Ctrl+E eject"
    };

    #[gpui_kit::test]
    fn the_drive_picker_lists_the_drives_for_the_focused_pane(cx: &mut TestAppContext) {
        let dir = sample_dir("drive-list");
        let drives = drives_in(&dir, &["alpha", "beta"]);
        crate::drives::source::set_volumes(drives.clone());
        let mut ui = Ui::open_in(cx, dir.clone());
        ui.press("secondary-shift-d");
        assert_eq!(
            ui.drive_rows(),
            drives.iter().map(drive_row).collect::<Vec<_>>()
        );
        assert_eq!(
            ui.label_of("drive-picker"),
            "Go to a drive in the left pane"
        );
        assert_eq!(ui.label_of("drive-keys"), DRIVE_KEYS);
        ui.press("escape").press("tab secondary-shift-d");
        assert_eq!(
            ui.label_of("drive-picker"),
            "Go to a drive in the right pane"
        );
        ui.press("enter");
        let right = ui.cx.read(|cx| ui.other_pane.read(cx).dir().to_path_buf());
        assert_eq!(right, drives[0].root);
        assert_eq!(ui.left("pane-path"), dir.display().to_string());
        if cfg!(target_os = "macos") {
            ui.press("tab cmd-shift-c");
            assert_eq!(ui.drive_rows().len(), 2, "Finder's key opens it too");
        }
    }

    #[gpui_kit::test]
    fn typing_in_the_drive_picker_keeps_the_drives_it_matches(cx: &mut TestAppContext) {
        let dir = sample_dir("drive-filter");
        // Only one name has an ö; any other letter may also be in the temp folder's path.
        let drives = drives_in(&dir, &["alpha", "fjörd"]);
        crate::drives::source::set_volumes(drives.clone());
        let mut ui = Ui::open_in(cx, dir);
        ui.press("secondary-shift-d").type_text("ö");
        assert_eq!(ui.drive_rows(), [drive_row(&drives[1])]);
    }

    #[gpui_kit::test]
    fn enter_in_the_drive_picker_goes_to_the_drive_and_back_returns(cx: &mut TestAppContext) {
        let dir = sample_dir("drive-go");
        let drives = drives_in(&dir, &["alpha", "beta"]);
        crate::drives::source::set_volumes(drives.clone());
        let mut ui = Ui::open_in(cx, dir.clone());
        ui.press("secondary-shift-d").press("down enter");
        assert_eq!(ui.left("pane-path"), drives[1].root.display().to_string());
        assert_eq!(ui.drive_rows(), Vec::<String>::new());
        ui.press(BACK);
        assert_eq!(ui.left("pane-path"), dir.display().to_string());
    }

    #[gpui_kit::test]
    fn the_new_tab_key_in_the_drive_picker_opens_the_drive_in_a_new_tab(cx: &mut TestAppContext) {
        let dir = sample_dir("drive-tab");
        let drives = drives_in(&dir, &["alpha"]);
        crate::drives::source::set_volumes(drives.clone());
        let mut ui = Ui::open_in(cx, dir.clone());
        ui.press("secondary-shift-d").press("secondary-enter");
        assert_eq!(ui.tabs().len(), 2);
        assert_eq!(ui.left("pane-path"), drives[0].root.display().to_string());
        ui.press("secondary-w");
        ui.cx
            .update(|cx| Store::set(&TABS, Value::Switch(false), cx));
        ui.press("secondary-shift-d");
        let keys = if cfg!(target_os = "macos") {
            "⏎ go · ⌘E eject"
        } else {
            "Enter go · Ctrl+E eject"
        };
        assert_eq!(ui.label_of("drive-keys"), keys);
        ui.press("secondary-enter");
        assert_eq!(ui.left("pane-path"), drives[0].root.display().to_string());
    }

    /// A drive row as it reads while the drive is being ejected.
    fn ejecting_row(drive: &Volume) -> String {
        format!(
            "{} {} exfat ejecting… ext",
            drive.name,
            short_path(&drive.root)
        )
    }

    impl Ui<'_> {
        /// Goes to `dir` in the left pane, as a step in its history.
        fn go(&mut self, dir: &Path) -> &mut Self {
            let dir = dir.to_path_buf();
            self.pane
                .update(self.cx, |pane, cx| pane.go_to_place(dir, false, cx));
            self.wait()
        }

        /// The folders of the left pane's tabs, in their order.
        fn tab_dirs(&self) -> Vec<PathBuf> {
            self.cx.read(|cx| {
                self.pane
                    .read(cx)
                    .tabs
                    .iter()
                    .map(|t| t.dir.clone())
                    .collect()
            })
        }

        /// The right pane's folder.
        fn other_dir(&self) -> PathBuf {
            self.cx
                .read(|cx| self.other_pane.read(cx).dir().to_path_buf())
        }
    }

    /// [`drives_in`], with the first two drives on one device.
    fn drives_on_one_device(dir: &Path) -> Vec<Volume> {
        let mut drives = drives_in(dir, &["alpha", "beta", "gamma"]);
        for (drive, device) in drives.iter_mut().zip(["d1", "d1", "d2"]) {
            drive.device = Some(device.into());
        }
        drives
    }

    #[gpui_kit::test]
    fn ctrl_e_ejects_the_drive_after_taking_every_tab_off_it(cx: &mut TestAppContext) {
        let dir = sample_dir("drive-eject");
        let drives = drives_on_one_device(&dir);
        let sub = drives[0].root.join("sub");
        fs::create_dir(&sub).unwrap();
        crate::drives::source::set_volumes(drives.clone());
        crate::drives::source::hold_eject(&drives[0].root);
        let mut ui = Ui::open_in(cx, dir.clone());
        ui.go(&sub).press("secondary-t");
        ui.go(&drives[1].root).press("ctrl-tab");
        assert_eq!(ui.tab_dirs(), [sub.clone(), drives[1].root.clone()]);
        ui.press("secondary-shift-d").press("secondary-e");
        assert_eq!(
            ui.drive_rows(),
            [
                ejecting_row(&drives[0]),
                ejecting_row(&drives[1]),
                drive_row(&drives[2])
            ]
        );
        let home = std::env::home_dir().unwrap();
        assert_eq!(ui.tab_dirs(), [home.clone(), home]);
        assert_eq!(ui.other_dir(), ui.other);
        assert_eq!(crate::drives::source::ejected(), [drives[0].root.clone()]);
        ui.press("secondary-e");
        assert_eq!(
            crate::drives::source::ejected(),
            [drives[0].root.clone()],
            "ejecting it already"
        );
        crate::drives::source::set_volumes(drives[2..].to_vec());
        crate::drives::source::finish_eject(&drives[0].root, Ok(()));
        ui.wait();
        assert_eq!(ui.note(), "Ejected alpha and beta");
        assert_eq!(ui.drive_rows(), [drive_row(&drives[2])]);
        ui.press("escape").press(BACK);
        assert_eq!(ui.left("pane-path"), dir.display().to_string());
    }

    #[gpui_kit::test]
    fn a_failed_eject_puts_every_tab_back_and_says_why(cx: &mut TestAppContext) {
        let dir = sample_dir("drive-eject-fail");
        let drives = drives_in(&dir, &["alpha"]);
        let sub = drives[0].root.join("sub");
        fs::create_dir(&sub).unwrap();
        fs::write(sub.join("one.txt"), "").unwrap();
        fs::write(sub.join("two.txt"), "").unwrap();
        crate::drives::source::set_volumes(drives.clone());
        crate::drives::source::hold_eject(&drives[0].root);
        let mut ui = Ui::open_in(cx, dir);
        ui.go(&sub).press("insert");
        ui.press("secondary-t");
        ui.go(&drives[0].root).press("insert").press("ctrl-tab");
        let before = ui.cx.read(|cx| ui.pane.read(cx).held(cx));
        let two = (
            Some(sub.join("two.txt")),
            Some(1),
            HashSet::from([sub.join("one.txt")]),
        );
        assert_eq!(before, two);
        let root = drives[0].root.clone();
        (ui.other_pane).update(ui.cx, |pane, cx| pane.go_to_place(root.clone(), false, cx));
        ui.wait();
        ui.press("secondary-shift-d").press("secondary-e");
        assert_eq!(ui.drive_rows(), [ejecting_row(&drives[0])]);
        assert_eq!(ui.other_dir(), std::env::home_dir().unwrap());
        crate::drives::source::finish_eject(
            &drives[0].root,
            Err("a program has a file open on it".into()),
        );
        ui.wait();
        assert_eq!(ui.other_dir(), root);
        assert_eq!(ui.tab_dirs(), [sub.clone(), root]);
        assert_eq!(ui.cx.read(|cx| ui.pane.read(cx).held(cx)), two);
        assert_eq!(
            ui.note(),
            "Couldn't eject alpha: a program has a file open on it"
        );
        assert_eq!(ui.drive_rows(), [drive_row(&drives[0])]);
        ui.press("escape").press("ctrl-tab");
        let hidden = ui.cx.read(|cx| ui.pane.read(cx).held(cx));
        assert_eq!(hidden.2, HashSet::from([sub]), "the hidden tab's mark");
    }

    #[gpui_kit::test]
    fn a_tab_whose_folder_went_with_a_failed_eject_stays_home(cx: &mut TestAppContext) {
        let dir = sample_dir("drive-eject-half");
        let drives = drives_in(&dir, &["alpha"]);
        let root = drives[0].root.clone();
        crate::drives::source::set_volumes(drives);
        crate::drives::source::hold_eject(&root);
        let mut ui = Ui::open_in(cx, dir);
        ui.go(&root).press("secondary-t").press("secondary-shift-d");
        ui.press("secondary-e");
        fs::remove_dir(&root).unwrap();
        crate::drives::source::finish_eject(&root, Err("target is busy".into()));
        ui.wait();
        let home = std::env::home_dir().unwrap();
        assert_eq!(ui.tab_dirs(), [home.clone(), home]);
        assert_eq!(ui.note(), "Couldn't eject alpha: target is busy");
    }

    #[gpui_kit::test]
    fn enter_on_a_drive_being_ejected_does_nothing(cx: &mut TestAppContext) {
        let dir = sample_dir("drive-eject-enter");
        let drives = drives_in(&dir, &["alpha"]);
        crate::drives::source::set_volumes(drives.clone());
        crate::drives::source::hold_eject(&drives[0].root);
        let mut ui = Ui::open_in(cx, dir.clone());
        ui.press("secondary-shift-d").press("secondary-e");
        ui.press("enter").press("secondary-enter");
        assert_eq!(ui.tab_dirs(), [dir]);
        assert_eq!(ui.drive_rows(), [ejecting_row(&drives[0])]);
    }

    #[gpui_kit::test]
    fn a_picker_opened_during_an_eject_lists_the_drives(cx: &mut TestAppContext) {
        let dir = sample_dir("drive-eject-reopen");
        let drives = drives_in(&dir, &["alpha", "beta"]);
        crate::drives::source::set_volumes(drives.clone());
        crate::drives::source::hold_eject(&drives[0].root);
        let mut ui = Ui::open_in(cx, dir);
        ui.press("secondary-shift-d").press("secondary-e");
        ui.press("escape").press("secondary-shift-d");
        assert_eq!(
            ui.drive_rows(),
            [ejecting_row(&drives[0]), drive_row(&drives[1])]
        );
    }

    #[gpui_kit::test]
    fn a_share_that_never_lets_go_doesnt_stop_the_list(cx: &mut TestAppContext) {
        let dir = sample_dir("drive-eject-share");
        let mut drives = drives_in(&dir, &["alpha", "delta"]);
        drives[0].kind = Kind::Network;
        crate::drives::source::set_volumes(drives[..1].to_vec());
        crate::drives::source::hold_eject(&drives[0].root);
        let mut ui = Ui::open_in(cx, dir);
        ui.press("secondary-shift-d").press("secondary-e");
        crate::drives::source::set_volumes(drives.clone());
        ui.tick();
        assert_eq!(ui.drive_rows()[1..], [drive_row(&drives[1])]);
    }

    #[gpui_kit::test]
    fn the_drive_with_the_home_folder_cant_be_ejected(cx: &mut TestAppContext) {
        let dir = sample_dir("drive-eject-home");
        let home = std::env::home_dir().unwrap();
        let mut drives = drives_in(&dir, &["alpha"]);
        drives[0].root = home;
        crate::drives::source::set_volumes(drives);
        let mut ui = Ui::open_in(cx, dir.clone());
        ui.press("secondary-shift-d").press("secondary-e");
        assert_eq!(ui.note(), "alpha can't be ejected");
        assert_eq!(crate::drives::source::ejected(), Vec::<PathBuf>::new());
        assert_eq!(ui.tab_dirs(), [dir]);
    }

    #[gpui_kit::test]
    fn a_tab_taken_elsewhere_during_an_eject_stays_there(cx: &mut TestAppContext) {
        let dir = sample_dir("drive-eject-elsewhere");
        let [elsewhere, also] = ["elsewhere", "also"].map(|name| dir.join(name));
        fs::create_dir(&elsewhere).unwrap();
        fs::create_dir(&also).unwrap();
        let drives = drives_in(&dir, &["alpha"]);
        crate::drives::source::set_volumes(drives.clone());
        crate::drives::source::hold_eject(&drives[0].root);
        let mut ui = Ui::open_in(cx, dir);
        ui.go(&drives[0].root).press("secondary-t");
        ui.press("secondary-shift-d").press("secondary-e");
        ui.go(&elsewhere).press("escape").press("ctrl-tab");
        ui.go(&also);
        // The second tab, hidden, is elsewhere too.
        crate::drives::source::finish_eject(&drives[0].root, Err("it's busy".into()));
        ui.wait();
        assert_eq!(ui.tab_dirs(), [also, elsewhere]);
        assert_eq!(ui.note(), "Couldn't eject alpha: it's busy");
    }

    /// A stick at the right pane's folder.
    fn other_drive(ui: &Ui) -> Volume {
        Volume {
            root: ui.other.clone(),
            letter: None,
            name: "stick".into(),
            kind: Kind::External,
            file_system: Some("exfat".into()),
            offline: false,
            device: None,
            mounted: true,
        }
    }

    #[gpui_kit::test]
    fn ctrl_e_waits_while_a_job_uses_the_drive(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "eject-job");
        let stick = other_drive(&ui);
        crate::drives::source::set_volumes(vec![stick.clone()]);
        fs::write(ui.other.join("a.txt"), "old").unwrap();
        ui.press("down alt-c enter");
        assert!(ui.shows("jobs-strip"));
        ui.press("secondary-shift-d").press("secondary-e");
        let key = if cfg!(target_os = "macos") {
            "⌘J"
        } else {
            "Ctrl+J"
        };
        assert_eq!(ui.note(), format!("stick is in use by 1 job ({key})"));
        assert_eq!(ui.other_dir(), ui.other);
        assert_eq!(crate::drives::source::ejected(), Vec::<PathBuf>::new());
        // The second key puts the keyboard back in the pane.
        ui.press("escape").press("secondary-j delete secondary-j");
        ui.press("secondary-shift-d").press("secondary-e");
        assert_eq!(crate::drives::source::ejected(), [stick.root]);
    }

    #[gpui_kit::test]
    fn a_job_elsewhere_doesnt_hold_up_an_eject(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "eject-job-elsewhere");
        // Inside a folder, so the listing the keys move through stays as it is.
        let drives = drives_in(&ui.dir.join("dir"), &["zulu"]);
        crate::drives::source::set_volumes(drives.clone());
        fs::write(ui.other.join("a.txt"), "old").unwrap();
        ui.press("down alt-c enter");
        assert!(ui.shows("jobs-strip"), "a clash left to settle");
        ui.press("secondary-shift-d").press("secondary-e");
        assert_eq!(crate::drives::source::ejected(), [drives[0].root.clone()]);
    }

    #[cfg(unix)]
    #[gpui_kit::test]
    fn a_failed_job_doesnt_hold_up_an_eject(cx: &mut TestAppContext) {
        use std::os::unix::fs::PermissionsExt as _;
        let mut ui = Ui::open(cx, "eject-failed-job");
        let stick = other_drive(&ui);
        crate::drives::source::set_volumes(vec![stick.clone()]);
        let unreadable = fs::Permissions::from_mode(0o000);
        fs::set_permissions(ui.dir.join("a.txt"), unreadable).unwrap();
        ui.press("down alt-c enter");
        assert!(ui.shows("jobs-strip"), "the failed job stays listed");
        ui.press("secondary-shift-d").press("secondary-e");
        assert_eq!(crate::drives::source::ejected(), [stick.root]);
    }

    #[gpui_kit::test]
    fn a_device_in_use_names_every_drive_and_job(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "eject-in-use");
        let twin_dir = ui.dir.join("dir").join("twin");
        fs::create_dir(&twin_dir).unwrap();
        let mut stick = other_drive(&ui);
        stick.device = Some("d1".into());
        let mut twin = stick.clone();
        (twin.root, twin.name) = (twin_dir, "twin".into());
        crate::drives::source::set_volumes(vec![stick, twin]);
        fs::write(ui.other.join("a.txt"), "old").unwrap();
        fs::write(ui.other.join("b.txt"), "old").unwrap();
        ui.press("down alt-c enter").press("down alt-c enter");
        ui.press("secondary-shift-d").press("secondary-e");
        let key = if cfg!(target_os = "macos") {
            "⌘J"
        } else {
            "Ctrl+J"
        };
        assert_eq!(
            ui.note(),
            format!("stick and twin are in use by 2 jobs ({key})")
        );
    }

    #[gpui_kit::test]
    fn internal_and_offline_drives_say_why_they_dont_eject(cx: &mut TestAppContext) {
        let dir = sample_dir("drive-eject-not");
        let mut drives = drives_in(&dir, &["alpha"]);
        drives[0].kind = Kind::Internal;
        let share = Volume {
            root: dir.join("share"),
            letter: Some('Z'),
            name: "nas/backup".into(),
            kind: Kind::Network,
            file_system: None,
            offline: true,
            device: None,
            mounted: true,
        };
        drives.push(share);
        crate::drives::source::set_volumes(drives.clone());
        let mut ui = Ui::open_in(cx, dir.clone());
        ui.press("secondary-shift-d").press("secondary-e");
        assert_eq!(ui.note(), "alpha can't be ejected");
        ui.press("down secondary-e");
        assert_eq!(ui.note(), "nas/backup (Z:) isn't connected");
        assert_eq!(crate::drives::source::ejected(), Vec::<PathBuf>::new());
        assert_eq!(ui.left("pane-path"), dir.display().to_string());
    }

    #[gpui_kit::test]
    fn a_mapped_drive_that_doesnt_answer_isnt_disconnected(cx: &mut TestAppContext) {
        let dir = sample_dir("drive-eject-silent");
        let mut drives = drives_in(&dir, &["silent"]);
        drives[0].letter = Some('Z');
        drives[0].kind = Kind::Network;
        crate::drives::source::set_volumes(drives.clone());
        crate::drives::source::set_details(&drives[0].root, Details::Unreachable);
        let mut ui = Ui::open_in(cx, dir);
        ui.press("secondary-shift-d").press("secondary-e");
        assert_eq!(ui.note(), "silent (Z:) isn't connected");
        assert_eq!(crate::drives::source::ejected(), Vec::<PathBuf>::new());
    }

    #[gpui_kit::test]
    fn a_mounted_share_or_a_stick_that_doesnt_answer_is_ejected(cx: &mut TestAppContext) {
        let dir = sample_dir("drive-eject-dead");
        let mut drives = drives_in(&dir, &["dead", "raw"]);
        drives[0].kind = Kind::Network;
        drives[1].letter = Some('E');
        for drive in &drives {
            crate::drives::source::set_details(&drive.root, Details::Unreachable);
        }
        crate::drives::source::set_volumes(drives.clone());
        let mut ui = Ui::open_in(cx, dir);
        ui.press("secondary-shift-d").press("secondary-e");
        assert_eq!(ui.note(), "Ejected dead");
        ui.press("secondary-e");
        assert_eq!(ui.note(), "Ejected raw (E:)");
    }

    #[gpui_kit::test]
    fn the_list_waits_for_an_eject_to_finish(cx: &mut TestAppContext) {
        let dir = sample_dir("drive-eject-list");
        let drives = drives_in(&dir, &["alpha", "delta"]);
        crate::drives::source::set_volumes(drives[..1].to_vec());
        crate::drives::source::hold_eject(&drives[0].root);
        let mut ui = Ui::open_in(cx, dir);
        ui.press("secondary-shift-d").press("secondary-e");
        crate::drives::source::set_volumes(drives.clone());
        ui.tick();
        assert_eq!(ui.drive_rows(), [ejecting_row(&drives[0])]);
        crate::drives::source::set_volumes(drives[1..].to_vec());
        crate::drives::source::finish_eject(&drives[0].root, Ok(()));
        ui.tick();
        assert_eq!(ui.drive_rows(), [drive_row(&drives[1])]);
    }

    #[gpui_kit::test]
    fn a_drive_plugged_in_or_pulled_while_the_picker_is_open_shows_or_drops_within_a_second(
        cx: &mut TestAppContext,
    ) {
        let dir = sample_dir("drive-live");
        let drives = drives_in(&dir, &["alpha", "beta"]);
        crate::drives::source::set_volumes(drives[..1].to_vec());
        let mut ui = Ui::open_in(cx, dir);
        ui.press("secondary-shift-d");
        assert_eq!(ui.drive_rows(), [drive_row(&drives[0])]);
        crate::drives::source::set_volumes(drives.clone());
        ui.tick();
        assert_eq!(
            ui.drive_rows(),
            drives.iter().map(drive_row).collect::<Vec<_>>()
        );
        crate::drives::source::set_volumes(drives[1..].to_vec());
        ui.tick();
        assert_eq!(ui.drive_rows(), [drive_row(&drives[1])]);
    }

    #[gpui_kit::test]
    fn a_slow_drive_never_holds_the_picker_and_shows_its_details_when_they_arrive(
        cx: &mut TestAppContext,
    ) {
        let dir = sample_dir("drive-slow");
        let drives = drives_in(&dir, &["alpha", "beta"]);
        crate::drives::source::set_volumes(drives.clone());
        crate::drives::source::hold(&drives[1].root);
        let space = Details::Ready {
            label: None,
            file_system: Some("exfat".into()),
            space: Some(Space {
                free: 1536,
                total: 4096,
            }),
        };
        let mut ui = Ui::open_in(cx, dir);
        ui.press("secondary-shift-d");
        assert_eq!(
            ui.drive_rows(),
            drives.iter().map(drive_row).collect::<Vec<_>>()
        );
        ui.type_text("alp").press("enter");
        assert_eq!(ui.left("pane-path"), drives[0].root.display().to_string());
        ui.press("secondary-shift-d");
        crate::drives::source::set_details(&drives[1].root, space);
        ui.wait();
        let with_space = format!(
            "beta {} exfat 1.5k free of 4.0k ext",
            short_path(&drives[1].root)
        );
        assert_eq!(ui.drive_rows()[1], with_space);
    }

    #[gpui_kit::test]
    fn the_cursor_stays_on_its_drive_when_the_list_changes(cx: &mut TestAppContext) {
        let dir = sample_dir("drive-cursor");
        let drives = drives_in(&dir, &["alpha", "beta", "gamma"]);
        crate::drives::source::set_volumes(drives[1..].to_vec());
        let mut ui = Ui::open_in(cx, dir);
        ui.press("secondary-shift-d").press("down");
        crate::drives::source::set_volumes(drives.clone());
        ui.tick();
        ui.press("enter");
        assert_eq!(ui.left("pane-path"), drives[2].root.display().to_string());
    }

    #[gpui_kit::test]
    fn a_highlighted_drive_that_goes_away_leaves_the_cursor_on_one_still_there(
        cx: &mut TestAppContext,
    ) {
        let dir = sample_dir("drive-gone");
        let drives = drives_in(&dir, &["alpha", "beta", "gamma"]);
        crate::drives::source::set_volumes(drives.clone());
        let mut ui = Ui::open_in(cx, dir);
        ui.press("secondary-shift-d").press("down");
        crate::drives::source::set_volumes(vec![drives[0].clone(), drives[2].clone()]);
        ui.tick();
        ui.press("enter");
        assert_eq!(ui.left("pane-path"), drives[2].root.display().to_string());
    }

    #[gpui_kit::test]
    fn enter_on_a_drive_with_no_disc_says_so(cx: &mut TestAppContext) {
        let dir = sample_dir("drive-no-disc");
        let dvd = Volume {
            root: dir.join("dvd"),
            letter: Some('F'),
            name: String::new(),
            kind: Kind::Disc,
            file_system: None,
            offline: false,
            device: None,
            mounted: true,
        };
        crate::drives::source::set_volumes(vec![dvd.clone()]);
        crate::drives::source::set_details(&dvd.root, Details::NoMedia);
        let mut ui = Ui::open_in(cx, dir.clone());
        ui.press("secondary-shift-d");
        assert_eq!(ui.drive_rows(), ["F: no disc disc"]);
        ui.press("enter");
        assert_eq!(ui.note(), "No disc in F:");
        assert_eq!(ui.left("pane-path"), dir.display().to_string());
    }

    #[gpui_kit::test]
    fn the_drive_and_bookmark_pickers_fit_a_narrow_window_at_any_text_size(
        cx: &mut TestAppContext,
    ) {
        let dir = sample_dir("drive-narrow");
        crate::drives::source::set_volumes(drives_in(&dir, &["alpha"]));
        let settings = format!(
            "[look]\ntext_size = 20\n{}",
            bookmarks_table(&[("here", &dir)])
        );
        let mut ui = Ui::open_in_set(cx, dir, &settings);
        ui.resize(600.);
        for (keys, id) in [
            ("secondary-shift-d", "drive-picker"),
            ("secondary-b", "bookmark-picker"),
        ] {
            ui.press(keys);
            let picker = ui.label_bounds(id);
            assert!(
                picker.left() >= px(0.) && picker.right() <= px(600.),
                "{id}: {picker:?}"
            );
            ui.press("escape");
        }
    }

    /// A stick that isn't mounted, at `/dev/sdb1`.
    fn unmounted_stick() -> Volume {
        Volume {
            root: "/dev/sdb1".into(),
            letter: None,
            name: "KINGSTON".into(),
            kind: Kind::External,
            file_system: Some("exfat".into()),
            offline: false,
            device: Some("sdb".into()),
            mounted: false,
        }
    }

    #[gpui_kit::test]
    fn enter_on_a_drive_that_isnt_mounted_mounts_it_and_goes_there(cx: &mut TestAppContext) {
        let dir = sample_dir("drive-mount");
        let alpha = dir.join("alpha");
        fs::create_dir(&alpha).unwrap();
        let stick = unmounted_stick();
        crate::drives::source::set_volumes(vec![stick.clone()]);
        crate::drives::source::set_mount(&stick.root, Ok(alpha.clone()));
        let space = Details::Ready {
            label: None,
            file_system: None,
            space: Some(Space {
                free: 1536,
                total: 4096,
            }),
        };
        crate::drives::source::set_details(&stick.root, space);
        let mut ui = Ui::open_in(cx, dir);
        ui.press("secondary-shift-d");
        assert_eq!(
            ui.drive_rows(),
            ["KINGSTON /dev/sdb1 exfat not mounted ext"]
        );
        ui.press("enter");
        assert_eq!(ui.tab_dirs(), [alpha]);
        assert_eq!(ui.drive_rows(), Vec::<String>::new());
    }

    #[gpui_kit::test]
    fn ctrl_enter_mounts_a_drive_into_a_new_tab(cx: &mut TestAppContext) {
        let dir = sample_dir("drive-mount-tab");
        let alpha = dir.join("alpha");
        fs::create_dir(&alpha).unwrap();
        let stick = unmounted_stick();
        crate::drives::source::set_volumes(vec![stick.clone()]);
        crate::drives::source::set_mount(&stick.root, Ok(alpha.clone()));
        let mut ui = Ui::open_in(cx, dir.clone());
        ui.press("secondary-shift-d").press("secondary-enter");
        assert_eq!(ui.tab_dirs(), [dir, alpha]);
    }

    #[gpui_kit::test]
    fn a_drive_that_wont_mount_says_why(cx: &mut TestAppContext) {
        let dir = sample_dir("drive-no-mount");
        let stick = unmounted_stick();
        crate::drives::source::set_volumes(vec![stick.clone()]);
        crate::drives::source::set_mount(
            &stick.root,
            Err("Not authorized to perform operation".into()),
        );
        let mut ui = Ui::open_in(cx, dir.clone());
        ui.press("secondary-shift-d").press("enter");
        assert_eq!(
            ui.note(),
            "Couldn't mount KINGSTON: Not authorized to perform operation"
        );
        assert_eq!(ui.tab_dirs(), [dir]);
    }

    #[gpui_kit::test]
    fn a_disc_put_in_while_the_picker_is_open_shows_within_a_second(cx: &mut TestAppContext) {
        let dir = sample_dir("drive-disc-in");
        let drives = drives_in(&dir, &["dvd"]);
        crate::drives::source::set_volumes(drives.clone());
        crate::drives::source::set_details(&drives[0].root, Details::NoMedia);
        let mut ui = Ui::open_in(cx, dir);
        ui.press("secondary-shift-d");
        let empty = format!("dvd {} exfat no disc ext", short_path(&drives[0].root));
        assert_eq!(ui.drive_rows(), [empty]);
        let disc = Details::Ready {
            label: None,
            file_system: Some("exfat".into()),
            space: None,
        };
        crate::drives::source::set_details(&drives[0].root, disc);
        ui.tick();
        assert_eq!(ui.drive_rows(), [drive_row(&drives[0])]);
        ui.press("enter");
        assert_eq!(ui.left("pane-path"), drives[0].root.display().to_string());
    }

    #[gpui_kit::test]
    fn enter_on_an_offline_drive_tries_it_and_says_when_it_isnt_there(cx: &mut TestAppContext) {
        let dir = sample_dir("drive-offline");
        let share = Volume {
            root: dir.join("not-connected"),
            letter: Some('Z'),
            name: "nas/backup".into(),
            kind: Kind::Network,
            file_system: None,
            offline: true,
            device: None,
            mounted: true,
        };
        crate::drives::source::set_volumes(vec![share.clone()]);
        let mut ui = Ui::open_in(cx, dir.clone());
        ui.press("secondary-shift-d");
        assert_eq!(ui.drive_rows(), ["Z: nas/backup offline net"]);
        ui.press("enter");
        assert_eq!(
            ui.note(),
            format!("{} isn't there", short_path(&share.root))
        );
        assert_eq!(ui.left("pane-path"), dir.display().to_string());
    }

    #[gpui_kit::test]
    fn enter_on_an_offline_drive_says_why_it_doesnt_connect(cx: &mut TestAppContext) {
        let dir = sample_dir("drive-connect");
        let mut drives = drives_in(&dir, &["nas"]);
        drives[0].letter = Some('Z');
        drives[0].kind = Kind::Network;
        drives[0].offline = true;
        crate::drives::source::set_volumes(drives.clone());
        crate::drives::source::set_mount(
            &drives[0].root,
            Err("The network name cannot be found".into()),
        );
        let mut ui = Ui::open_in(cx, dir.clone());
        ui.press("secondary-shift-d").press("enter");
        assert_eq!(
            ui.note(),
            "Couldn't connect nas (Z:): The network name cannot be found"
        );
        assert_eq!(ui.left("pane-path"), dir.display().to_string());
    }

    #[gpui_kit::test]
    fn a_share_ejected_and_listed_again_offline_is_highlighted(cx: &mut TestAppContext) {
        let dir = sample_dir("drive-again");
        let mut drives = drives_in(&dir, &["alpha", "nas"]);
        drives[1].letter = Some('Z');
        drives[1].kind = Kind::Network;
        crate::drives::source::set_volumes(drives.clone());
        let mut ui = Ui::open_in(cx, dir);
        ui.press("secondary-shift-d")
            .type_text("nas")
            .press("secondary-e");
        assert_eq!(ui.note(), "Ejected nas (Z:)");
        drives[1].offline = true;
        crate::drives::source::set_volumes(drives.clone());
        ui.tick();
        ui.press("enter");
        assert_eq!(ui.left("pane-path"), drives[1].root.display().to_string());
    }

    #[gpui_kit::test]
    fn overlays_stay_open_while_another_app_is_in_front(cx: &mut TestAppContext) {
        let dir = sample_dir("overlays-away");
        let drives = drives_in(&dir, &["alpha"]);
        crate::drives::source::set_volumes(drives.clone());
        let marked = dir.join("dir");
        let settings = bookmarks_table(&[("marked", &marked)]);
        let mut ui = Ui::open_in_set(cx, dir.clone(), &settings);
        ui.activate();
        ui.press("secondary-shift-d").switch_away_and_back();
        ui.press("enter");
        assert_eq!(ui.left("pane-path"), drives[0].root.display().to_string());
        ui.press("secondary-b").switch_away_and_back();
        ui.press("enter");
        assert_eq!(ui.left("pane-path"), marked.display().to_string());
        ui.go(&dir);
        ui.press("secondary-p").type_text("alph");
        ui.switch_away_and_back().type_text("a/");
        assert!(ui.counts("1 of 8"), "{}", ui.label_of("finder-count"));
        // The first one clears what's typed.
        ui.press("escape").press("escape");
        ui.press("secondary-shift-p").type_text("nf");
        ui.switch_away_and_back().press("enter");
        assert!(ui.left_bounds("pane-bar").is_some(), "the new folder bar");
    }

    #[gpui_kit::test]
    fn the_drive_list_goes_on_while_another_app_is_in_front(cx: &mut TestAppContext) {
        let dir = sample_dir("drives-away");
        let drives = drives_in(&dir, &["alpha", "delta"]);
        crate::drives::source::set_volumes(drives[..1].to_vec());
        let mut ui = Ui::open_in(cx, dir);
        ui.activate().press("secondary-shift-d").switch_away();
        crate::drives::source::set_volumes(drives.clone());
        ui.tick();
        assert_eq!(
            ui.drive_rows(),
            [drive_row(&drives[0]), drive_row(&drives[1])]
        );
    }

    #[gpui_kit::test]
    fn a_drive_whose_folder_has_a_space_goes_to_exactly_that_folder(cx: &mut TestAppContext) {
        let dir = sample_dir("drive-spaced");
        let drives = drives_in(&dir, &["My Stick"]);
        crate::drives::source::set_volumes(drives.clone());
        let mut ui = Ui::open_in(cx, dir);
        ui.press("secondary-shift-d").press("enter");
        let here = ui.cx.read(|cx| ui.pane.read(cx).dir().to_path_buf());
        assert_eq!(here, drives[0].root);
    }

    #[gpui_kit::test]
    fn the_drive_keys_do_nothing_from_a_name_field_or_a_prompt(cx: &mut TestAppContext) {
        let dir = sample_dir("drive-field");
        crate::drives::source::set_volumes(drives_in(&dir, &["alpha"]));
        // The cursor starts on the folder `alpha`, which F2 renames and Shift+Delete asks about.
        let mut ui = Ui::open_in(cx, dir);
        let keys = if cfg!(target_os = "macos") {
            "secondary-shift-d cmd-shift-c"
        } else {
            "secondary-shift-d"
        };
        for opens in ["f2", "secondary-l", "secondary-shift-n", "shift-delete"] {
            ui.press(opens).press(keys);
            assert_eq!(ui.drive_rows(), Vec::<String>::new(), "{opens}");
            ui.press("escape");
        }
    }

    #[gpui_kit::test]
    fn go_to_a_drive_can_be_given_a_key_and_run_from_the_palette(cx: &mut TestAppContext) {
        let dir = sample_dir("drive-commands");
        crate::drives::source::set_volumes(drives_in(&dir, &["alpha"]));
        let mut ui = Ui::open_in_set(cx, dir, "[keys]\ngo_to_a_drive = \"F9\"\n");
        ui.press("f9");
        assert_eq!(ui.drive_rows().len(), 1);
        ui.press("escape secondary-shift-p")
            .type_text("go to a drive")
            .press("enter");
        assert_eq!(ui.drive_rows().len(), 1);
    }

    /// The finder's key line, as spud shows it.
    const FINDER_KEYS: &str = if cfg!(target_os = "macos") {
        "⏎ go to · ⌘⏎ show in pane · ⌘I all files"
    } else {
        "Enter go to · Ctrl+Enter show in pane · Ctrl+I all files"
    };

    /// A small project: code, notes, a build folder its `.gitignore` skips,
    /// and a hidden file.
    fn project_dir(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("spud-finder-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for (path, text) in [
            ("crates/app/src/pane.rs", ""),
            ("crates/app/src/panes.rs", ""),
            ("docs/app/panel-notes.md", ""),
            ("target/debug/pane.rs", ""),
            (".gitignore", "target/\n"),
            (".env", ""),
        ] {
            let at = root.join(path);
            fs::create_dir_all(at.parent().unwrap()).unwrap();
            fs::write(at, text).unwrap();
        }
        root
    }

    /// What the finder lists for a [`project_dir`] with nothing typed, as
    /// written with `/`.
    const PROJECT_ROWS: [&str; 8] = [
        "crates/",
        "crates/app/",
        "crates/app/src/",
        "crates/app/src/pane.rs",
        "crates/app/src/panes.rs",
        "docs/",
        "docs/app/",
        "docs/app/panel-notes.md",
    ];

    /// `path`, written with `/`, with the OS's separators.
    fn os_path(path: &str) -> String {
        path.replace('/', std::path::MAIN_SEPARATOR_STR)
    }

    fn folder_name(dir: &Path) -> String {
        dir.file_name().unwrap().to_string_lossy().into_owned()
    }

    impl Ui<'_> {
        /// The finder's row `ix` as its label says it, or `None` past the
        /// last one drawn.
        fn found(&mut self, ix: usize) -> Option<String> {
            self.cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    let row = window.try_find(("found", ix))?;
                    Some(row.label().unwrap_or_default().to_string())
                })
                .unwrap()
        }

        /// The finder's rows drawn, best first.
        fn found_rows(&mut self) -> Vec<String> {
            (0..).map_while(|ix| self.found(ix)).collect()
        }

        /// Waits until the finder's count line reads `count`.
        fn counts(&mut self, count: &str) -> bool {
            self.until(|ui| ui.label_of("finder-count") == count)
        }
    }

    #[gpui_kit::test]
    fn the_find_key_lists_whats_under_the_panes_folder(cx: &mut TestAppContext) {
        let dir = project_dir("list");
        let mut ui = Ui::open_in(cx, dir.clone());
        ui.press("secondary-p");
        assert_eq!(
            ui.label_of("finder"),
            format!("Find in {}", folder_name(&dir))
        );
        assert!(ui.counts("8 files"), "{}", ui.label_of("finder-count"));
        let mut rows = ui.found_rows();
        rows.sort();
        assert_eq!(rows, PROJECT_ROWS.map(os_path));
    }

    #[gpui_kit::test]
    fn the_usual_search_key_finds_a_file_too(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "find-f");
        ui.press("secondary-f");
        assert!(ui.shows("finder"));
    }

    #[gpui_kit::test]
    fn the_finder_searches_the_focused_panes_folder(cx: &mut TestAppContext) {
        let (left, right) = (project_dir("left"), project_dir("right"));
        let mut ui = Ui::open_pair(cx, left, right.clone());
        ui.press("tab secondary-p");
        assert_eq!(
            ui.label_of("finder"),
            format!("Find in {}", folder_name(&right))
        );
    }

    #[gpui_kit::test]
    fn typing_narrows_to_the_best_matches(cx: &mut TestAppContext) {
        let mut ui = Ui::open_in(cx, project_dir("narrow"));
        ui.press("secondary-p").type_text("srcpane");
        assert!(ui.counts("2 of 8"), "{}", ui.label_of("finder-count"));
        assert_eq!(
            ui.found_rows(),
            [
                os_path("crates/app/src/pane.rs"),
                os_path("crates/app/src/panes.rs")
            ]
        );
    }

    #[gpui_kit::test]
    fn a_big_folder_is_counted_by_the_thousand(cx: &mut TestAppContext) {
        let dir = std::env::temp_dir().join(format!("spud-finder-{}-many", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        for i in 0..5000 {
            let at = dir.join(format!("d{}", i % 50)).join(format!("f{i}"));
            fs::create_dir_all(at.parent().unwrap()).unwrap();
            fs::write(at, "").unwrap();
        }
        let mut ui = Ui::open_in(cx, dir);
        ui.press("secondary-p");
        assert!(ui.counts("5,050 files"), "{}", ui.label_of("finder-count"));
    }

    #[gpui_kit::test]
    fn a_folder_with_nothing_to_find_says_so(cx: &mut TestAppContext) {
        let dir = std::env::temp_dir().join(format!("spud-finder-{}-empty", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let mut ui = Ui::open_in(cx, dir);
        ui.press("secondary-p");
        assert!(
            ui.counts("Nothing here to find"),
            "{}",
            ui.label_of("finder-count")
        );
        // The list stays blank: the count line says it, not the Kit's own "No results found."
        assert!(ui.shows("finder-blank"));
    }

    #[gpui_kit::test]
    fn escape_closes_the_finder_and_keys_reach_the_list_again(cx: &mut TestAppContext) {
        let mut ui = Ui::open_in(cx, project_dir("escape"));
        let targets = ui.press("secondary-p escape down").targets();
        assert!(!ui.shows("finder"));
        assert_eq!(targets, ["docs"]);
    }

    #[gpui_kit::test]
    fn the_find_key_does_nothing_from_a_name_field_or_a_prompt(cx: &mut TestAppContext) {
        let mut ui = Ui::open_in(cx, project_dir("field"));
        for opens in ["f2", "secondary-l", "secondary-shift-n", "shift-delete"] {
            ui.press(opens).press("secondary-p");
            assert!(!ui.shows("finder"), "{opens}");
            ui.press("escape");
        }
    }

    #[gpui_kit::test]
    fn find_a_file_can_be_given_a_key_and_run_from_the_palette(cx: &mut TestAppContext) {
        let mut ui = Ui::open_in_set(
            cx,
            project_dir("commands"),
            "[keys]\nfind_a_file = \"F9\"\n",
        );
        ui.press("f9");
        assert!(ui.shows("finder"));
        ui.press("escape");
        ui.press("secondary-shift-p")
            .type_text("find a file")
            .press("enter");
        assert!(ui.shows("finder"));
    }

    /// `dir`'s `crates/app/src`, as a [`project_dir`] has it.
    fn src_of(dir: &Path) -> PathBuf {
        dir.join("crates").join("app").join("src")
    }

    #[gpui_kit::test]
    fn enter_on_a_file_puts_the_cursor_on_it_in_its_folder(cx: &mut TestAppContext) {
        let dir = project_dir("file");
        let mut ui = Ui::open_in(cx, dir.clone());
        ui.press("secondary-p").type_text("srcpane");
        assert!(ui.counts("2 of 8"), "{}", ui.label_of("finder-count"));
        ui.press("enter");
        assert!(!ui.shows("finder"));
        assert_eq!(ui.left("pane-path"), src_of(&dir).display().to_string());
        assert_eq!(ui.targets(), ["pane.rs"]);
        assert_eq!(crate::opener::opened(), Vec::<PathBuf>::new());
    }

    #[gpui_kit::test]
    fn clicking_a_found_file_puts_the_cursor_on_it_in_its_folder(cx: &mut TestAppContext) {
        let dir = project_dir("click");
        let mut ui = Ui::open_in(cx, dir.clone());
        ui.press("secondary-p").type_text("srcpane");
        assert!(ui.counts("2 of 8"), "{}", ui.label_of("finder-count"));
        let at = ui.label_bounds(("found", 0usize)).center();
        ui.activate().press_mouse(at).release_mouse(at);
        assert_eq!(ui.left("pane-path"), src_of(&dir).display().to_string());
        assert_eq!(ui.targets(), ["pane.rs"]);
    }

    #[gpui_kit::test]
    fn enter_on_a_folder_takes_the_pane_there_and_back_returns(cx: &mut TestAppContext) {
        let dir = project_dir("folder");
        let mut ui = Ui::open_in(cx, dir.clone());
        ui.press("secondary-p").type_text("docs/app/");
        assert!(ui.counts("2 of 8"), "{}", ui.label_of("finder-count"));
        assert_eq!(ui.found(0), Some(os_path("docs/app/")));
        ui.press("enter");
        let docs_app = dir.join("docs").join("app");
        assert_eq!(ui.left("pane-path"), docs_app.display().to_string());
        ui.press(BACK);
        assert_eq!(ui.left("pane-path"), dir.display().to_string());
        assert_eq!(ui.targets(), ["crates"]);
    }

    #[gpui_kit::test]
    fn the_show_key_puts_the_cursor_on_the_item_in_its_folder(cx: &mut TestAppContext) {
        let dir = project_dir("show");
        let mut ui = Ui::open_in(cx, dir.clone());
        ui.press("secondary-p").type_text("docs/app/");
        assert!(ui.counts("2 of 8"), "{}", ui.label_of("finder-count"));
        ui.press("secondary-enter");
        assert!(!ui.shows("finder"));
        assert_eq!(ui.left("pane-path"), dir.join("docs").display().to_string());
        assert_eq!(ui.targets(), ["app"]);
    }

    #[gpui_kit::test]
    fn an_item_gone_since_the_walk_says_so(cx: &mut TestAppContext) {
        let dir = project_dir("gone");
        let mut ui = Ui::open_in(cx, dir.clone());
        ui.press("secondary-p").type_text("srcpane");
        assert!(ui.counts("2 of 8"), "{}", ui.label_of("finder-count"));
        fs::remove_file(src_of(&dir).join("pane.rs")).unwrap();
        ui.press("enter");
        assert_eq!(
            ui.note(),
            format!("{} isn't there anymore", os_path("crates/app/src/pane.rs"))
        );
        assert_eq!(crate::opener::opened(), Vec::<PathBuf>::new());
    }

    #[gpui_kit::test]
    fn a_tab_shown_while_a_found_item_is_looked_for_stays_where_it_is(cx: &mut TestAppContext) {
        let dir = project_dir("found-race");
        let mut ui = Ui::open_in(cx, dir.clone());
        ui.press("secondary-t secondary-p").type_text("docs/app/");
        assert!(ui.counts("2 of 8"), "{}", ui.label_of("finder-count"));
        ui.press_now("enter");
        ui.press("ctrl-tab");
        assert_eq!(ui.left("pane-path"), dir.display().to_string());
    }

    #[gpui_kit::test]
    fn enter_goes_to_an_odd_name_by_its_real_path(cx: &mut TestAppContext) {
        let dir = project_dir("odd");
        fs::write(dir.join("a [b] ö.txt"), "").unwrap();
        let mut ui = Ui::open_in(cx, dir);
        ui.press("secondary-p").type_text("'[b]");
        assert!(ui.counts("1 of 9"), "{}", ui.label_of("finder-count"));
        ui.press("enter");
        assert_eq!(ui.targets(), ["a [b] ö.txt"]);
    }

    #[gpui_kit::test]
    fn the_all_files_key_brings_back_what_was_skipped(cx: &mut TestAppContext) {
        let mut ui = Ui::open_in(cx, project_dir("all"));
        ui.press("secondary-p").type_text("pane");
        assert!(ui.counts("3 of 8"), "{}", ui.label_of("finder-count"));
        ui.press("secondary-i");
        // Five more: the build folder's three, which .gitignore skips, and two hidden files.
        assert!(
            ui.counts("4 of 13 · all files"),
            "{}",
            ui.label_of("finder-count")
        );
        assert!(ui.found_rows().contains(&os_path("target/debug/pane.rs")));
    }

    #[gpui_kit::test]
    fn the_all_files_key_again_goes_back_to_the_settings(cx: &mut TestAppContext) {
        let mut ui = Ui::open_in(cx, project_dir("all-again"));
        ui.press("secondary-p")
            .type_text("pane")
            .press("secondary-i");
        assert!(ui.counts("4 of 13 · all files"));
        ui.press("secondary-i");
        assert!(ui.counts("3 of 8"), "{}", ui.label_of("finder-count"));
    }

    #[gpui_kit::test]
    fn a_new_finder_starts_from_the_settings_again(cx: &mut TestAppContext) {
        let mut ui = Ui::open_in(cx, project_dir("all-new"));
        ui.press("secondary-p secondary-i");
        assert!(ui.counts("13 files · all files"));
        ui.press("escape").press("secondary-p");
        assert!(ui.counts("8 files"), "{}", ui.label_of("finder-count"));
    }

    #[gpui_kit::test]
    fn skip_settings_apply_to_the_finder(cx: &mut TestAppContext) {
        let settings = "[find]\nuse_gitignore = false\nskip = [\"docs\"]\n";
        let mut ui = Ui::open_in_set(cx, project_dir("skip-set"), settings);
        ui.press("secondary-p");
        assert!(ui.counts("8 files"), "{}", ui.label_of("finder-count"));
        let mut rows = ui.found_rows();
        rows.sort();
        let expected = [
            "crates/",
            "crates/app/",
            "crates/app/src/",
            "crates/app/src/pane.rs",
            "crates/app/src/panes.rs",
            "target/",
            "target/debug/",
            "target/debug/pane.rs",
        ];
        assert_eq!(rows, expected.map(os_path));
    }

    #[gpui_kit::test]
    fn showing_a_hidden_item_found_in_all_files_says_its_hidden(cx: &mut TestAppContext) {
        let mut ui = Ui::open_in(cx, project_dir("all-hidden"));
        ui.press("secondary-p secondary-i").type_text("'.env");
        assert!(
            ui.counts("1 of 13 · all files"),
            "{}",
            ui.label_of("finder-count")
        );
        ui.press("secondary-enter");
        assert_eq!(ui.note(), ".env is hidden");
    }

    #[gpui_kit::test]
    fn the_finder_fits_a_narrow_window_at_any_text_size(cx: &mut TestAppContext) {
        let mut ui = Ui::open_in_set(cx, project_dir("narrow-box"), "[look]\ntext_size = 20\n");
        ui.resize(600.).press("secondary-p");
        let finder = ui.label_bounds("finder");
        assert!(
            finder.left() >= px(0.) && finder.right() <= px(600.),
            "{finder:?}"
        );
    }

    #[gpui_kit::test]
    fn the_key_line_names_the_finders_keys(cx: &mut TestAppContext) {
        let mut ui = Ui::open_in(cx, project_dir("keys"));
        ui.press("secondary-p");
        assert_eq!(ui.label_of("finder-keys"), FINDER_KEYS);
    }

    /// A fresh folder holding one item of each kind the file list tells apart, which it
    /// lists as: album, clip.mkv, code.rs, data.bin, pack.zip, photo.png, song.mp3, text.md.
    fn kinds_dir(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("spud-pane-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("album")).unwrap();
        for file in [
            "clip.mkv",
            "code.rs",
            "data.bin",
            "pack.zip",
            "photo.png",
            "song.mp3",
            "text.md",
        ] {
            fs::write(root.join(file), "").unwrap();
        }
        root
    }

    impl Ui<'_> {
        /// What the icons before the left pane's first eight names say they are; empty
        /// for a row without one.
        fn icons(&mut self) -> Vec<String> {
            (0..8usize).map(|row| self.left(("icon", row))).collect()
        }
    }

    impl Ui<'_> {
        /// The background spud is drawn on, in UI Kit's parts and in its own.
        fn background(&self) -> [Hsla; 2] {
            self.cx.update(|cx| {
                let own: Hsla = rgb(ink::tones(cx).background).into();
                [cx.theme().background, own]
            })
        }
    }

    impl Ui<'_> {
        /// Opens the font picker for the setting whose search `words` finds it alone.
        fn pick_font(&mut self, words: &str) -> &mut Self {
            self.press("secondary-,")
                .type_text(words)
                .press("down enter")
        }

        /// The fonts the open picker lists.
        fn fonts_listed(&mut self) -> Vec<String> {
            self.cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    (0usize..)
                        .map_while(|ix| window.try_find(("font", ix)))
                        .map(|row| row.label().unwrap_or_default().to_string())
                        .collect()
                })
                .unwrap()
        }

        /// The fonts spud is drawn in: of names, and of sizes and dates.
        fn fonts(&self) -> [String; 2] {
            self.cx.read(|cx| {
                [&cx.theme().font_family, &cx.theme().mono_font_family].map(ToString::to_string)
            })
        }
    }

    #[test]
    fn a_font_is_picked_from_those_that_draw_text_and_a_monospaced_one_from_the_fixed_width() {
        with_fonts(|cx| {
            let mut ui = Ui::open(cx, "fonts-listed");
            ui.pick_font("menus");
            assert_eq!(
                ui.fonts_listed(),
                [BUNDLED_FONT, "Broad Serif", "Typewriter"],
                "the one in use first"
            );
            ui.press("escape")
                .press("escape escape")
                .pick_font("monospaced");
            assert_eq!(ui.fonts_listed(), [BUNDLED_FONT, "Typewriter"]);
        });
    }

    #[test]
    fn the_font_in_use_is_listed_even_when_it_isnt_fixed_width() {
        with_fonts(|cx| {
            let text = "[look]\nmono_font = \"Broad Serif\"\n";
            let mut ui = Ui::open_in_set(cx, sample_dir("fonts-by-hand"), text);
            ui.pick_font("monospaced");
            assert_eq!(
                ui.fonts_listed(),
                ["Broad Serif", BUNDLED_FONT, "Typewriter"]
            );
            assert_eq!(ui.fonts(), [BUNDLED_FONT, "Broad Serif"]);
        });
    }

    #[test]
    fn the_highlighted_font_is_drawn_at_once_and_esc_goes_back() {
        with_fonts(|cx| {
            let mut ui = Ui::open(cx, "fonts-tried");
            ui.pick_font("monospaced").press("down");
            assert_eq!(ui.fonts(), [BUNDLED_FONT, "Typewriter"]);
            assert!(!ui.shows("settings"), "the panes show it");
            ui.press("escape");
            assert_eq!(ui.fonts(), [BUNDLED_FONT; 2]);
            assert!(!ui.shows("font-picker"));
            assert_eq!(ui.settings_rows(), ["Monospaced font: JetBrains Mono NL"]);
            assert_eq!(ui.settings_file(), "");
            // The settings have the keyboard again.
            ui.press("enter");
            assert!(ui.shows("font-picker"));
        });
    }

    #[test]
    fn enter_sets_the_highlighted_font_and_delete_puts_the_bundled_one_back() {
        with_fonts(|cx| {
            let mut ui = Ui::open(cx, "fonts-picked");
            ui.pick_font("monospaced").press("down enter");
            assert_eq!(ui.fonts(), [BUNDLED_FONT, "Typewriter"]);
            assert_eq!(ui.settings_rows(), ["Monospaced font: Typewriter"]);
            assert!(
                ui.settings_file()
                    .contains("[look]\nmono_font = \"Typewriter\"\n"),
                "{}",
                ui.settings_file()
            );
            ui.press("delete");
            assert_eq!(ui.fonts(), [BUNDLED_FONT; 2]);
            assert!(!ui.settings_file().contains("mono_font"));
        });
    }

    #[test]
    fn typing_in_the_font_picker_draws_the_best_match_and_clearing_it_the_current_font() {
        with_fonts(|cx| {
            let mut ui = Ui::open(cx, "fonts-typed");
            ui.pick_font("menus").type_text("serif");
            assert_eq!(ui.fonts_listed(), ["Broad Serif"]);
            assert_eq!(ui.fonts(), ["Broad Serif", BUNDLED_FONT]);
            ui.type_text("zzz");
            assert_eq!(ui.label_of("fonts-none"), "No fonts match");
            assert_eq!(ui.fonts(), [BUNDLED_FONT; 2]);
            ui.press("escape").press("down");
            assert_eq!(ui.fonts(), ["Broad Serif", BUNDLED_FONT]);
            ui.press("up");
            assert_eq!(ui.fonts(), [BUNDLED_FONT; 2]);
        });
    }

    #[test]
    fn a_click_beside_the_font_picker_goes_back_to_the_settings() {
        with_fonts(|cx| {
            let mut ui = Ui::open(cx, "fonts-click");
            let row = ui.label_bounds(("size", 2usize)).center().y;
            let before = ui.targets();
            ui.pick_font("monospaced").press("down");
            ui.cx
                .update_window(ui.window, |_, window, cx| {
                    window.render_frame(cx);
                    let position = point(px(60.), row);
                    for event in [
                        PlatformInput::MouseDown(MouseDownEvent {
                            button: MouseButton::Left,
                            position,
                            modifiers: NONE,
                            click_count: 1,
                            first_mouse: false,
                        }),
                        PlatformInput::MouseUp(MouseUpEvent {
                            button: MouseButton::Left,
                            position,
                            modifiers: NONE,
                            click_count: 1,
                        }),
                    ] {
                        window.dispatch_event(event, cx);
                    }
                })
                .unwrap();
            ui.cx.run_until_parked();
            assert_eq!(ui.fonts(), [BUNDLED_FONT; 2]);
            assert!(ui.shows("settings"));
            assert_eq!(ui.targets(), before, "the click stays out of the pane");
            ui.press("enter");
            assert!(ui.shows("font-picker"), "the settings have the keyboard");
        });
    }

    #[test]
    fn a_font_in_the_settings_file_is_drawn_from_the_start_and_in_any_scheme() {
        with_fonts(|cx| {
            let text = "[look]\nfont = \"Broad Serif\"\n";
            let mut ui = Ui::open_in_set(cx, sample_dir("fonts-start"), text);
            assert_eq!(ui.fonts(), ["Broad Serif", BUNDLED_FONT]);
            ui.edit_settings(&format!("{text}scheme = \"paper\"\n"));
            assert!(ui.until(|ui| ui.background() == [rgb(0xf6f4ef).into(); 2]));
            assert_eq!(ui.fonts(), ["Broad Serif", BUNDLED_FONT]);
        });
    }

    #[test]
    fn a_font_in_the_settings_file_that_isnt_installed_is_told_of() {
        with_fonts(|cx| {
            let text = "[look]\nfont = \"Symbols\"\n";
            let mut ui = Ui::open_in_set(cx, sample_dir("fonts-missing"), text);
            assert_eq!(ui.fonts(), [BUNDLED_FONT; 2]);
            assert_eq!(
                ui.note(),
                "settings.toml line 2: `look.font`: \"Symbols\" isn't installed"
            );
        });
    }

    #[gpui_kit::test]
    fn the_settings_screen_steps_through_the_colour_schemes(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "schemes");
        ui.press("secondary-,")
            .type_text("colour scheme")
            .press("down");
        for scheme in &spud_core::scheme::ALL {
            assert_eq!(
                ui.settings_rows(),
                [format!("Colour scheme: {}", spud_core::t!(scheme.label))]
            );
            let wanted: Hsla = rgb(scheme.palette.background).into();
            assert_eq!(ui.background(), [wanted; 2], "{}", scheme.label);
            ui.press("right");
        }
    }

    #[gpui_kit::test]
    fn a_colour_scheme_in_the_settings_file_is_drawn_from_the_start(cx: &mut TestAppContext) {
        let text = "[look]\nscheme = \"gruvbox\"\ntext_size = 20\n";
        let mut ui = Ui::open_in_set(cx, sample_dir("scheme-start"), text);
        assert_eq!(ui.background(), [rgb(0x1d2021).into(); 2]);
        let path = ui.left_bounds("pane-path").unwrap().size.height;
        assert!(
            (path - px(ink::LEGEND * 20. / 12.)).abs() < px(1.),
            "{path:?}"
        );
    }

    #[gpui_kit::test]
    fn the_text_size_stays_when_the_colour_scheme_changes(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "scheme-size");
        // Nothing reads a broken file again, which would set the size once more.
        ui.edit_settings("[look\n");
        assert!(ui.until(|ui| ui.note().starts_with("settings.toml line 1")));
        ui.press("secondary-=")
            .press("secondary-,")
            .type_text("colour scheme")
            .press("down right");
        let size = ui.cx.read(|cx| cx.theme().font_size);
        assert_eq!(size, px(13.));
    }

    #[gpui_kit::test]
    fn a_colour_scheme_put_in_the_settings_file_keeps_the_text_size(cx: &mut TestAppContext) {
        let size = "[look]\ntext_size = 20\n";
        let mut ui = Ui::open_in_set(cx, sample_dir("scheme-edit"), size);
        ui.edit_settings(&format!("{size}scheme = \"paper\"\n"));
        assert!(
            ui.until(|ui| ui.background() == [rgb(0xf6f4ef).into(); 2]),
            "{:?}",
            ui.background()
        );
        let path = ui.left_bounds("pane-path").unwrap().size.height;
        assert!(
            (path - px(ink::LEGEND * 20. / 12.)).abs() < px(1.),
            "{path:?}"
        );
    }

    #[gpui_kit::test]
    fn the_command_list_ends_on_a_whole_row_at_any_text_size(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "palette-rows");
        ui.press("secondary-- secondary--");
        for size in 10..=20 {
            ui.press("secondary-shift-p");
            // The list ends where the room the frame keeps under it starts.
            let scale = size as f32 / ink::BASE;
            let end = ui.label_bounds("palette").bottom() - px((ink::LEGEND - 1.) * scale);
            let cut: Vec<_> = (0..12usize)
                .filter_map(|row| ui.bounds_of(("command", row)))
                .filter(|row| row.top() < end - px(1.) && row.bottom() > end + px(1.))
                .collect();
            assert!(
                cut.is_empty(),
                "text size {size}: the list ends at {end:?}, across {cut:?}"
            );
            ui.press("escape escape secondary-=");
        }
    }

    #[gpui_kit::test]
    fn each_name_has_the_icon_of_its_kind(cx: &mut TestAppContext) {
        let mut ui = Ui::open_in(cx, kinds_dir("icons"));
        assert_eq!(
            ui.icons(),
            [
                "folder", "video", "code", "file", "archive", "picture", "audio", "document"
            ]
        );
    }

    #[gpui_kit::test]
    fn the_icons_go_once_the_settings_file_switches_them_off(cx: &mut TestAppContext) {
        let mut ui = Ui::open_in(cx, kinds_dir("icons-off"));
        ui.edit_settings("[look]\nicons = false\n");
        assert!(
            ui.until(|ui| ui.icons().iter().all(String::is_empty)),
            "{:?}",
            ui.icons()
        );
        assert_eq!(ui.listed().len(), 8);
    }

    /// The bytes of a zip holding `items`, each a path inside it and its bytes.
    fn zipped(items: &[(&str, &[u8])]) -> Vec<u8> {
        use std::io::Write as _;
        let mut zip = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
        for (name, data) in items {
            let options = zip::write::SimpleFileOptions::default();
            zip.start_file(*name, options).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    /// Writes `dir/name`, a zip holding `items`, each a path inside it and its bytes.
    fn zip_in(dir: &Path, name: &str, items: &[(&str, &[u8])]) -> PathBuf {
        let path = dir.join(name);
        fs::write(&path, zipped(items)).unwrap();
        path
    }

    /// A fresh empty folder.
    fn empty_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("spud-pane-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A fresh folder holding only `photos.zip`, which holds `2024/beach.jpg` and `notes.txt`.
    fn photos_dir(name: &str) -> PathBuf {
        let dir = empty_dir(name);
        zip_in(
            &dir,
            "photos.zip",
            &[("2024/beach.jpg", b"jpg"), ("notes.txt", b"hi")],
        );
        dir
    }

    #[gpui_kit::test]
    fn enter_on_a_zip_lists_what_is_inside(cx: &mut TestAppContext) {
        let mut ui = Ui::open_in(cx, photos_dir("zip-enter"));
        ui.press("enter");
        assert_eq!(ui.listed(), ["2024", "notes.txt"]);
        let status = ui.left("pane-summary");
        assert!(status.contains("inside photos.zip, read-only"), "{status}");
        assert_eq!(ui.left_bounds("pane-free"), None, "no free space is told");
    }

    #[gpui_kit::test]
    fn the_status_line_inside_a_lone_bz2_leaves_out_the_size_it_does_not_know(
        cx: &mut TestAppContext,
    ) {
        let dir = empty_dir("status-lone-bz2");
        // A lone .bz2 records no size, and listing it reads none of it.
        fs::write(dir.join("notes.txt.bz2"), "").unwrap();
        let mut ui = Ui::open_in(cx, dir);
        ui.press("enter");
        let inside = "inside notes.txt.bz2, read-only";
        assert_eq!(ui.left("pane-summary"), format!("1 item · {inside}"));
        ui.press("insert");
        assert_eq!(ui.left("pane-summary"), format!("1 marked · {inside}"));
    }

    #[gpui_kit::test]
    fn backspace_at_the_top_of_an_archive_leaves_it_onto_the_archive(cx: &mut TestAppContext) {
        let dir = photos_dir("zip-leave");
        let mut ui = Ui::open_in(cx, dir.clone());
        ui.press("enter").press("backspace");
        assert_eq!(ui.left("pane-path"), dir.display().to_string());
        assert_eq!(ui.targets(), ["photos.zip"]);
    }

    #[gpui_kit::test]
    fn back_and_forward_go_in_and_out_of_an_archive(cx: &mut TestAppContext) {
        let dir = photos_dir("zip-history");
        let mut ui = Ui::open_in(cx, dir.clone());
        ui.press("enter").press("enter");
        assert_eq!(ui.listed(), ["beach.jpg"]);
        ui.press(BACK).press(BACK);
        assert_eq!(ui.left("pane-path"), dir.display().to_string());
        ui.press(FORWARD);
        assert_eq!(
            ui.left("pane-path"),
            dir.join("photos.zip").display().to_string()
        );
        assert_eq!(ui.note(), "", "nothing on the way counts as gone");
    }

    #[gpui_kit::test]
    fn enter_on_an_archive_inside_an_archive_opens_it(cx: &mut TestAppContext) {
        let dir = empty_dir("zip-nested");
        let inner = zipped(&[("deep.txt", b"deep")]);
        zip_in(&dir, "photos.zip", &[("inner.zip", &inner)]);
        let mut ui = Ui::open_in(cx, dir.clone());
        ui.press("enter").press("enter");
        assert_eq!(ui.listed(), ["deep.txt"]);
        let shown = ui.cx.read(|cx| ui.pane.read(cx).dir().to_path_buf());
        assert!(
            shown.ends_with("photos.zip/inner.zip"),
            "{}",
            shown.display()
        );
        let status = ui.left("pane-summary");
        assert!(status.contains("inside inner.zip, read-only"), "{status}");
    }

    #[gpui_kit::test]
    fn enter_on_a_rar_still_opens_it_in_its_app(cx: &mut TestAppContext) {
        let dir = empty_dir("rar");
        fs::write(dir.join("x.rar"), "").unwrap();
        let mut ui = Ui::open_in(cx, dir.clone());
        ui.press("enter");
        assert_eq!(crate::opener::opened(), [dir.join("x.rar")]);
    }

    #[gpui_kit::test]
    fn an_archive_removed_while_inside_sends_the_pane_up(cx: &mut TestAppContext) {
        let dir = photos_dir("zip-removed");
        let mut ui = Ui::open_in(cx, dir.clone());
        ui.press("enter").press("enter").watching();
        fs::remove_file(dir.join("photos.zip")).unwrap();
        assert!(ui.until(|ui| ui.left("pane-path") == dir.display().to_string()));
        assert_eq!(ui.note(), t!("note-archive-removed", name = "photos.zip"));
    }

    #[gpui_kit::test]
    fn an_archive_rewritten_without_the_folder_names_the_folder(cx: &mut TestAppContext) {
        let dir = photos_dir("zip-rewritten");
        let mut ui = Ui::open_in(cx, dir.clone());
        ui.press("enter").press("enter").watching();
        zip_in(&dir, "photos.zip", &[("notes.txt", b"hi")]);
        assert!(ui.until(|ui| ui.left("pane-path") == dir.display().to_string()));
        assert_eq!(ui.note(), "2024 was removed");
    }

    #[gpui_kit::test]
    fn a_broken_archive_says_why(cx: &mut TestAppContext) {
        let dir = empty_dir("zip-broken");
        fs::write(dir.join("bad.zip"), "nope").unwrap();
        let mut ui = Ui::open_in(cx, dir);
        ui.press("enter");
        let why = ui.left("pane-error");
        assert!(why.starts_with("Couldn't read bad.zip"), "{why}");
        assert!(!ui.shows("pane-password"));
    }

    #[gpui_kit::test]
    fn going_to_a_path_or_a_bookmark_inside_an_archive_lists_it(cx: &mut TestAppContext) {
        let dir = photos_dir("zip-go-to");
        let mut ui = Ui::open_in(cx, dir.clone());
        let inside = dir.join("photos.zip").join("2024");
        ui.press("secondary-l")
            .type_text(&inside.display().to_string())
            .press("enter");
        assert_eq!(ui.listed(), ["beach.jpg"]);
        ui.go(&dir.join("photos.zip"));
        assert_eq!(ui.listed(), ["2024", "notes.txt"]);
        assert_eq!(ui.note(), "");
    }

    #[gpui_kit::test]
    fn going_to_a_file_inside_an_archive_puts_the_cursor_on_it(cx: &mut TestAppContext) {
        let dir = photos_dir("zip-go-to-file");
        let mut ui = Ui::open_in(cx, dir.clone());
        let folder = dir.join("photos.zip").join("2024");
        ui.press("secondary-l")
            .type_text(&folder.join("beach.jpg").display().to_string())
            .press("enter");
        assert_eq!(ui.left("pane-path"), folder.display().to_string());
        assert_eq!(ui.targets(), ["beach.jpg"]);
    }

    #[gpui_kit::test]
    fn reveal_inside_an_archive_shows_the_archive_file(cx: &mut TestAppContext) {
        let mut ui = inside_photos(cx, "zip-reveal");
        ui.press(REVEAL_KEY);
        assert_eq!(crate::opener::revealed(), [ui.dir.join("photos.zip")]);
    }

    #[gpui_kit::test]
    fn an_archive_opens_in_a_new_tab(cx: &mut TestAppContext) {
        let mut ui = Ui::open_in(cx, photos_dir("zip-new-tab"));
        let name = ui.name();
        ui.press("secondary-enter");
        assert_eq!(ui.tabs(), [name, "photos.zip (shown)".into()]);
        assert_eq!(ui.listed(), ["2024", "notes.txt"]);
    }

    #[gpui_kit::test]
    fn a_place_under_a_broken_archive_still_says_it_is_inside_it(cx: &mut TestAppContext) {
        let dir = empty_dir("zip-broken-under");
        fs::write(dir.join("bad.zip"), "nope").unwrap();
        let mut ui = Ui::open_in(cx, dir.clone());
        let under = dir.join("bad.zip").join("inner.zip");
        ui.press("secondary-l")
            .type_text(&under.display().to_string())
            .press("enter");
        let why = ui.left("pane-error");
        assert!(why.starts_with("Couldn't read bad.zip"), "{why}");
        let status = ui.left("pane-summary");
        assert!(status.contains("inside bad.zip, read-only"), "{status}");
    }

    /// What a command that would change `photos.zip` says instead.
    const READ_ONLY: &str = "photos.zip can't be changed; extract first";

    /// A focused pane inside `photos.zip`, which holds `a.txt` and `b.txt`,
    /// with the cursor on `a.txt`.
    fn inside_photos<'a>(cx: &'a mut TestAppContext, name: &str) -> Ui<'a> {
        let dir = empty_dir(name);
        zip_in(&dir, "photos.zip", &[("a.txt", b"a"), ("b.txt", b"b")]);
        let mut ui = Ui::open_in(cx, dir);
        ui.press("enter");
        ui
    }

    #[gpui_kit::test]
    fn keys_that_would_change_an_archive_say_so_and_change_nothing(cx: &mut TestAppContext) {
        let mut ui = inside_photos(cx, "zip-keys");
        let zip = ui.dir.join("photos.zip");
        let before = fs::read(&zip).unwrap();
        for key in [
            "delete",
            "shift-delete",
            "f2",
            "secondary-shift-n",
            "alt-m",
            "secondary-x",
            "secondary-v",
        ] {
            // Copying the paths, which works inside an archive, changes the note before each key.
            ui.press(workspace::COPY_PATHS).press(key);
            assert_eq!(ui.note(), READ_ONLY, "{key}");
            assert_eq!(ui.prompt(), "", "{key}");
            assert!(!ui.shows("pane-bar"), "{key}");
        }
        assert_eq!(fs::read(&zip).unwrap(), before);
    }

    #[gpui_kit::test]
    fn copying_out_of_an_archive_waits_for_extract(cx: &mut TestAppContext) {
        let mut ui = inside_photos(cx, "zip-copy-out");
        ui.press("alt-c");
        assert_eq!(ui.note(), READ_ONLY);
        assert!(!ui.shows("pane-bar"));
        ui.press("secondary-c");
        assert_eq!(ui.note(), READ_ONLY);
        assert_eq!(ui.clipboard(), Held::Nothing);
    }

    #[gpui_kit::test]
    fn the_row_menu_inside_an_archive_greys_out_what_would_change_it(cx: &mut TestAppContext) {
        let mut ui = inside_photos(cx, "zip-row-menu");
        let row = ui.on_row(0);
        ui.menu_at(row);
        assert_eq!(
            ui.disabled_items(),
            [
                "Copy to the other pane",
                "Move to the other pane",
                "Copy",
                "Cut",
                "Paste",
                "Rename",
                &t!("cmd-delete"),
                "Delete permanently"
            ]
        );
        ui.press("escape");
        let below = ui.below_rows();
        ui.menu_at(below);
        assert_eq!(ui.disabled_items(), ["New folder", "Paste"]);
    }

    #[gpui_kit::test]
    fn copying_into_a_pane_inside_an_archive_is_refused(cx: &mut TestAppContext) {
        let other = empty_dir("zip-copy-in-to");
        zip_in(&other, "photos.zip", &[("a.txt", b"a"), ("b.txt", b"b")]);
        let mut ui = Ui::open_pair(cx, sample_dir("zip-copy-in"), other);
        ui.press("tab enter tab");
        assert_eq!(ui.other_listed(), ["a.txt", "b.txt"]);
        ui.press("down insert");
        for key in ["alt-c", "alt-m"] {
            ui.press(key);
            assert!(!ui.shows("pane-bar"), "{key}");
            assert_eq!(ui.left("pane-note"), READ_ONLY, "{key}");
        }
    }

    #[gpui_kit::test]
    fn a_destination_typed_inside_an_archive_is_refused(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "zip-copy-typed");
        zip_in(&ui.other, "photos.zip", &[("a.txt", b"a")]);
        let to = ui.other_folder(&["photos.zip", "2024"]);
        ui.press("down alt-c secondary-a").type_text(&to);
        assert_eq!(ui.label_of("name-problem"), READ_ONLY);
        ui.press("enter");
        assert!(!ui.shows("jobs-strip"));
    }

    #[gpui_kit::test]
    fn a_new_folder_typed_inside_an_archive_is_refused(cx: &mut TestAppContext) {
        let mut ui = Ui::open_in(cx, photos_dir("zip-new-folder-typed"));
        let zip = ui.dir.join("photos.zip");
        let before = fs::read(&zip).unwrap();
        ui.press("secondary-shift-n").type_text("photos.zip/2024");
        assert_eq!(ui.label_of("name-problem"), READ_ONLY);
        ui.press("enter");
        assert_eq!(fs::read(&zip).unwrap(), before);
    }

    #[gpui_kit::test]
    fn files_dropped_inside_an_archive_are_refused(cx: &mut TestAppContext) {
        let mut ui = inside_photos(cx, "zip-drop");
        let zip = ui.dir.join("photos.zip");
        let before = fs::read(&zip).unwrap();
        let files = ui.files_elsewhere(&["x.txt"]);
        let at = ui.below_rows();
        ui.drop_files(&files, at);
        assert!(!ui.shows("jobs-strip"));
        assert_eq!(ui.note(), READ_ONLY);
        assert_eq!(fs::read(&zip).unwrap(), before);
    }

    #[gpui_kit::test]
    fn files_over_a_pane_inside_an_archive_light_nothing_and_say_nothing(cx: &mut TestAppContext) {
        let mut ui = Ui::open_in(cx, photos_dir("zip-drop-hover"));
        ui.press("enter");
        let files = ui.files_elsewhere(&["x.txt"]);
        let folder = ui.on_row(0);
        ui.hover_files(&files, folder);
        assert!(ui.lit_for_drop().is_empty());
        assert!(!ui.outlined());
        assert_eq!(ui.drop_hint(), "");
    }

    #[gpui_kit::test]
    fn compare_inside_an_archive_says_to_extract_first(cx: &mut TestAppContext) {
        let mut ui = inside_photos(cx, "zip-compare");
        ui.press("insert insert").compare();
        assert!(!ui.shows("compare"));
        assert_eq!(ui.note(), "Extract them first to compare them");
    }

    #[gpui_kit::test]
    fn two_archive_files_still_compare_as_files(cx: &mut TestAppContext) {
        let dir = photos_dir("zip-compare-files");
        zip_in(&dir, "more.zip", &[("x.txt", b"x")]);
        let mut ui = Ui::open_in(cx, dir);
        ui.press("insert insert").compare();
        assert!(ui.shows("compare"));
    }

    /// Writes `dir/names-locked.7z`, whose names and contents are locked with the password
    /// "secret"; it holds `hello.txt`.
    fn locked_7z(dir: &Path) {
        locked_7z_at(&dir.join("names-locked.7z"), "secret", "hello.txt", b"hi");
    }

    /// Writes `path`, a 7z whose names and contents are locked with `password`, holding the file
    /// `name` with `bytes` in it.
    fn locked_7z_at(path: &Path, password: &str, name: &str, bytes: &[u8]) {
        let mut sz = sevenz_rust2::ArchiveWriter::create(path).unwrap();
        sz.set_content_methods(vec![
            sevenz_rust2::encoder_options::AesEncoderOptions::new(password.into()).into(),
            sevenz_rust2::EncoderMethod::LZMA2.into(),
        ]);
        sz.push_archive_entry(sevenz_rust2::ArchiveEntry::new_file(name), Some(bytes))
            .unwrap();
        sz.finish().unwrap();
    }

    /// A fresh folder holding only `outer.7z`, locked with "outer-secret", which holds
    /// `inner.7z`, locked with "inner-secret", which holds `hello.txt`.
    fn nested_locked_dir(name: &str) -> PathBuf {
        let dir = empty_dir(name);
        let inner = dir.join("inner.7z");
        locked_7z_at(&inner, "inner-secret", "hello.txt", b"hi");
        let bytes = fs::read(&inner).unwrap();
        fs::remove_file(&inner).unwrap();
        locked_7z_at(&dir.join("outer.7z"), "outer-secret", "inner.7z", &bytes);
        dir
    }

    #[gpui_kit::test]
    fn going_from_a_locked_7z_to_another_asks_only_for_its_password(cx: &mut TestAppContext) {
        let dir = empty_dir("password-two");
        locked_7z_at(&dir.join("a.7z"), "a-secret", "a.txt", b"a");
        locked_7z_at(&dir.join("b.7z"), "b-secret", "b.txt", b"b");
        let mut ui = Ui::open_in(cx, dir.clone());
        ui.press("enter").type_text("a-secret").press("enter");
        assert_eq!(ui.listed(), ["a.txt"]);
        ui.press("secondary-l")
            .type_text(&dir.join("b.7z").display().to_string())
            .press("enter");
        assert_eq!(ui.left("pane-path"), dir.display().to_string());
        assert_eq!(ui.targets(), ["b.7z"]);
        assert_eq!(ui.label_of("pane-password"), "b.7z needs a password");
    }

    #[gpui_kit::test]
    fn a_tab_switched_to_inside_a_locked_7z_asks_for_the_password_next_to_it(
        cx: &mut TestAppContext,
    ) {
        let dir = empty_dir("password-tab");
        let elsewhere = dir.join("elsewhere");
        fs::create_dir(&elsewhere).unwrap();
        locked_7z(&dir);
        let other = empty_dir("password-tab-to");
        let tabs = vec![
            tab_state(&elsewhere),
            tab_state(&dir.join("names-locked.7z")),
        ];
        let start = Start {
            panes: [PaneTabs { tabs, shown: 0 }, one(tab_state(&other))],
            focused: 0,
            window: None,
            hidden_update: None,
        };
        let mut ui = Ui::open_started(cx, dir.clone(), other, start, false, "");
        ui.press("ctrl-tab");
        assert_eq!(ui.left("pane-path"), dir.display().to_string());
        assert_eq!(ui.targets(), ["names-locked.7z"]);
        assert_eq!(
            ui.label_of("pane-password"),
            "names-locked.7z needs a password"
        );
    }

    #[gpui_kit::test]
    fn a_locked_7z_inside_a_locked_7z_takes_both_passwords(cx: &mut TestAppContext) {
        let dir = nested_locked_dir("password-nested");
        let mut ui = Ui::open_in(cx, dir.clone());
        let inner = dir.join("outer.7z").join("inner.7z");
        ui.press("secondary-l")
            .type_text(&inner.display().to_string())
            .press("enter");
        assert_eq!(ui.label_of("pane-password"), "outer.7z needs a password");
        ui.type_text("outer-secret").press("enter");
        assert_eq!(ui.label_of("pane-password"), "inner.7z needs a password");
        ui.type_text("inner-secret").press("enter");
        assert_eq!(ui.listed(), ["hello.txt"]);
        assert_eq!(ui.note(), "", "the outer archive's password is still known");
    }

    #[gpui_kit::test]
    fn entering_a_7z_with_locked_names_asks_for_the_password(cx: &mut TestAppContext) {
        let dir = empty_dir("password-ask");
        locked_7z(&dir);
        let mut ui = Ui::open_in(cx, dir);
        ui.press("enter");
        assert_eq!(
            ui.label_of("pane-password"),
            "names-locked.7z needs a password"
        );
        ui.type_text("secret").press("enter");
        assert_eq!(ui.listed(), ["hello.txt"]);
        assert!(!ui.shows("pane-password"));
    }

    #[gpui_kit::test]
    fn a_wrong_password_keeps_the_bar_and_says_so(cx: &mut TestAppContext) {
        let dir = empty_dir("password-wrong");
        locked_7z(&dir);
        let mut ui = Ui::open_in(cx, dir);
        ui.press("enter").type_text("nope").press("enter");
        assert_eq!(ui.label_of("pane-password"), "That's not the password");
        assert_eq!(ui.listed(), ["names-locked.7z"], "the pane stays outside");
    }

    #[gpui_kit::test]
    fn escape_on_the_password_bar_stays_outside(cx: &mut TestAppContext) {
        let dir = empty_dir("password-escape");
        let inner = dir.join("inner");
        fs::create_dir(&inner).unwrap();
        locked_7z(&inner);
        let mut ui = Ui::open_in(cx, dir.clone());
        ui.press("enter").press("enter").press("escape");
        assert_eq!(ui.left("pane-path"), inner.display().to_string());
        assert_eq!(ui.targets(), ["names-locked.7z"]);
        assert!(!ui.shows("pane-password"));
        ui.press(BACK);
        assert_eq!(
            ui.left("pane-path"),
            dir.display().to_string(),
            "back goes where it went before the archive"
        );
    }

    #[gpui_kit::test]
    fn the_password_field_hides_what_is_typed(cx: &mut TestAppContext) {
        let dir = empty_dir("password-masked");
        locked_7z(&dir);
        let mut ui = Ui::open_in(cx, dir);
        ui.press("enter").type_text("secret");
        assert!(ui.shows("pane-password"));
        // The painted glyphs aren't recorded for tests; a masked field also keeps its text from
        // screen readers, which see it as a password field.
        let field = ui
            .cx
            .update_window(ui.window, |_, window, cx| {
                window.render_frame(cx);
                let elements = window.elements();
                let field = elements
                    .iter()
                    .find(|e| e.role().is_some() && e.focused() == Some(true))?;
                Some((field.role(), field.value().map(str::to_owned)))
            })
            .unwrap();
        assert_eq!(field, Some((Some(Role::PasswordInput), None)));
    }

    /// A fresh folder holding only `photos.zip`, which holds `docs` with two files of 3 B in all,
    /// `notes.md` with "# Hi", and `pic.png`, a 1×1 picture.
    fn previews_dir(name: &str) -> PathBuf {
        let dir = empty_dir(name);
        let mut png = Vec::new();
        image::RgbImage::new(1, 1)
            .write_to(&mut io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        zip_in(
            &dir,
            "photos.zip",
            &[
                ("docs/a.txt", b"1"),
                ("docs/b.txt", b"22"),
                ("notes.md", b"# Hi"),
                ("pic.png", &png),
            ],
        );
        dir
    }

    /// A fresh folder holding only `s.zip`, whose one file, `s.txt` holding "hush", is encrypted
    /// with the password "secret".
    fn locked_zip_dir(name: &str) -> PathBuf {
        use std::io::Write as _;
        let dir = empty_dir(name);
        let mut zip = zip::ZipWriter::new(fs::File::create(dir.join("s.zip")).unwrap());
        let options = zip::write::SimpleFileOptions::default()
            .with_aes_encryption(zip::AesMode::Aes256, "secret");
        zip.start_file("s.txt", options).unwrap();
        zip.write_all(b"hush").unwrap();
        zip.finish().unwrap();
        dir
    }

    /// Asserts that `opened` is one temporary copy of `photos.zip`'s `notes.md`, outside `dir`.
    fn is_copy_of_notes(opened: &[PathBuf], dir: &Path) {
        let [copy] = opened else {
            panic!("{opened:?}");
        };
        assert_eq!(copy.file_name().unwrap(), "notes.md");
        assert!(!copy.starts_with(dir), "{}", copy.display());
        assert_eq!(fs::read(copy).unwrap(), b"# Hi");
    }

    #[gpui_kit::test]
    fn space_previews_a_text_file_inside_an_archive(cx: &mut TestAppContext) {
        let mut ui = Ui::open_in(cx, previews_dir("preview-text"));
        ui.press("enter").press("down").press("space").press("tab");
        assert_eq!(ui.viewer_text("notes.md").as_deref(), Some("# Hi"));
        let title = ui.viewer_title();
        assert!(title.starts_with("notes.md · 4 B"), "{title}");
    }

    #[gpui_kit::test]
    fn space_on_a_folder_inside_an_archive_shows_its_card_with_what_is_inside(
        cx: &mut TestAppContext,
    ) {
        let mut ui = Ui::open_in(cx, previews_dir("preview-folder"));
        ui.press("enter").press("space");
        let card = ui.card();
        assert!(card.contains(&"Kind: Folder".to_string()), "{card:?}");
        assert_eq!(card.last().map(String::as_str), Some("2 items, 3 B"));
    }

    #[gpui_kit::test]
    fn space_shows_a_picture_inside_an_archive(cx: &mut TestAppContext) {
        let mut ui = Ui::open_in(cx, previews_dir("preview-picture"));
        ui.press("enter").press("down").press("down").press("space");
        assert!(ui.shows("viewer-picture"));
        let title = ui.viewer_title();
        assert!(title.starts_with("pic.png"), "{title}");
    }

    #[gpui_kit::test]
    fn enter_opens_a_temporary_copy_and_says_so(cx: &mut TestAppContext) {
        let dir = previews_dir("open-copy");
        let mut ui = Ui::open_in(cx, dir.clone());
        ui.press("enter").press("down").press("enter");
        is_copy_of_notes(&crate::opener::opened(), &dir);
        assert_eq!(
            ui.note(),
            "Opened a temporary copy; changes won't go back into photos.zip"
        );
    }

    #[gpui_kit::test]
    fn enter_on_a_file_being_extracted_says_so_and_opens_it_once(cx: &mut TestAppContext) {
        let dir = previews_dir("open-copy-once");
        let mut ui = Ui::open_in(cx, dir.clone());
        ui.press("enter").press("down").press_now("enter");
        assert_eq!(ui.note(), "Extracting notes.md...");
        ui.press_now("enter").wait();
        is_copy_of_notes(&crate::opener::opened(), &dir);
        assert_eq!(
            ui.note(),
            "Opened a temporary copy; changes won't go back into photos.zip"
        );
    }

    #[gpui_kit::test]
    fn space_on_a_huge_picture_inside_an_archive_shows_its_card_without_extracting_it(
        cx: &mut TestAppContext,
    ) {
        let dir = empty_dir("preview-huge-picture");
        // A picture the zip says is about 4 GiB unpacked: the size its central directory records,
        // 24 bytes into the file's record there.
        let mut zip = zipped(&[("huge.png", b"png")]);
        let record = zip.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
        zip[record + 24..record + 28].copy_from_slice(&0xFFFF_FFF0u32.to_le_bytes());
        fs::write(dir.join("photos.zip"), zip).unwrap();
        let mut ui = Ui::open_in(cx, dir);
        ui.press("enter").press("space");
        assert!(!ui.shows("viewer-picture"));
        let card = ui.card();
        assert_eq!(
            card.last().map(String::as_str),
            Some("Extract it first to preview it"),
            "{card:?}"
        );
    }

    #[gpui_kit::test]
    fn space_on_a_picture_of_unknown_size_inside_an_archive_shows_its_card(
        cx: &mut TestAppContext,
    ) {
        let dir = empty_dir("preview-unknown-picture");
        // A lone .gz records no size, and listing it reads none of it.
        fs::write(dir.join("pic.png.gz"), "").unwrap();
        let mut ui = Ui::open_in(cx, dir);
        ui.press("enter").press("space");
        let card = ui.card();
        assert_eq!(
            card.last().map(String::as_str),
            Some("Extract it first to preview it"),
            "{card:?}"
        );
    }

    #[gpui_kit::test]
    fn open_with_on_a_file_inside_an_archive_opens_a_temporary_copy(cx: &mut TestAppContext) {
        crate::opener::offer(vec![program("TextEdit", true)]);
        let dir = previews_dir("open-with-copy");
        let mut ui = Ui::open_in(cx, dir.clone());
        ui.press("enter");
        ui.menu_on(1);
        ui.pick("Open with…").press("enter");
        let opened = crate::opener::opened_with();
        let [(paths, app)] = &opened[..] else {
            panic!("{opened:?}");
        };
        assert_eq!(app, "/Apps/TextEdit");
        is_copy_of_notes(paths, &dir);
        assert_eq!(
            ui.note(),
            "Opened a temporary copy; changes won't go back into photos.zip"
        );
    }

    #[gpui_kit::test]
    fn previewing_an_encrypted_file_asks_for_the_password_first(cx: &mut TestAppContext) {
        let mut ui = Ui::open_in(cx, locked_zip_dir("preview-locked"));
        ui.press("enter").press("space");
        assert_eq!(ui.label_of("pane-password"), "s.zip needs a password");
        assert!(!ui.shows("viewer"));
        ui.type_text("secret").press("enter");
        assert_eq!(ui.viewer_text("s.txt").as_deref(), Some("hush"));
    }

    #[gpui_kit::test]
    fn open_with_on_an_encrypted_file_asks_for_the_password_first(cx: &mut TestAppContext) {
        crate::opener::offer(vec![program("TextEdit", true)]);
        let mut ui = Ui::open_in(cx, locked_zip_dir("open-with-locked"));
        ui.press("enter");
        ui.menu_on(0);
        ui.pick("Open with…").press("enter");
        assert_eq!(ui.label_of("pane-password"), "s.zip needs a password");
        assert!(crate::opener::opened_with().is_empty());
        ui.type_text("secret").press("enter");
        let opened = crate::opener::opened_with();
        let [(paths, app)] = &opened[..] else {
            panic!("{opened:?}");
        };
        assert_eq!(app, "/Apps/TextEdit");
        let [copy] = &paths[..] else {
            panic!("{paths:?}");
        };
        assert_eq!(fs::read(copy).unwrap(), b"hush");
    }

    #[gpui_kit::test]
    fn opening_an_encrypted_file_asks_for_the_password_first(cx: &mut TestAppContext) {
        let mut ui = Ui::open_in(cx, locked_zip_dir("open-locked"));
        ui.press("enter").press("enter");
        assert_eq!(ui.label_of("pane-password"), "s.zip needs a password");
        assert_eq!(crate::opener::opened(), Vec::<PathBuf>::new());
        ui.type_text("secret").press("enter");
        let opened = crate::opener::opened();
        let [copy] = &opened[..] else {
            panic!("{opened:?}");
        };
        assert_eq!(fs::read(copy).unwrap(), b"hush");
    }
}
