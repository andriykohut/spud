//! The command palette. Ctrl+Shift+P opens a search over the commands that
//! apply where focus was, the file list or the jobs drawer, each with its
//! key; picking one runs it there, as if its key had been pressed. Typing
//! matches letters in order with gaps allowed, so "nf" finds New folder; with
//! nothing typed, the commands run most recently come first.

use std::cmp::Reverse;

use gpui_kit::{
    component::{
        command::{Command, CommandItem, CommandState},
        h_flex,
    },
    *,
};

use crate::{jobs, keys, pane, settings_screen, theme, update, workspace};

/// A command as the palette lists it: its name and the action it runs.
pub type Entry = (&'static str, &'static dyn Action);

/// What the palette offers from a file list.
pub const LIST: &[Entry] = &[
    ("Open", &pane::Open),
    ("Open with…", &workspace::OpenWith),
    ("Quick preview", &workspace::QuickView),
    ("Compare files", &workspace::CompareFiles),
    ("Go to the parent folder", &pane::Parent),
    ("Go back", &pane::GoBack),
    ("Go forward", &pane::GoForward),
    ("Bookmark this folder", &pane::BookmarkThisFolder),
    ("Go to a bookmark", &workspace::GoToABookmark),
    ("Go to a drive", &workspace::GoToADrive),
    ("Find a file", &workspace::FindAFile),
    ("Refresh", &pane::Refresh),
    ("Sort by name", &pane::SortByName),
    ("Sort by size", &pane::SortBySize),
    ("Sort by modified", &pane::SortByModified),
    ("Reverse sort", &pane::ReverseSort),
    ("Show or hide hidden files", &pane::ToggleHidden),
    ("Bigger text", &theme::BiggerText),
    ("Smaller text", &theme::SmallerText),
    ("Default text size", &theme::DefaultTextSize),
    ("Go to a folder", &pane::GoToPath),
    ("Copy to the other pane", &workspace::CopyTo),
    ("Move to the other pane", &workspace::MoveTo),
    ("Copy", &workspace::CopyFiles),
    ("Cut", &workspace::CutFiles),
    ("Paste", &workspace::PasteFiles),
    #[cfg(target_os = "macos")]
    ("Move copied items here", &workspace::MoveHere),
    ("Copy full paths", &workspace::CopyPaths),
    (pane::REVEAL, &pane::RevealInFileManager),
    ("Rename", &pane::Rename),
    ("New folder", &pane::NewFolder),
    (pane::DELETE, &pane::Delete),
    ("Delete permanently", &pane::DeletePermanently),
    ("Undo", &workspace::Undo),
    ("Mark or unmark", &pane::ToggleMark),
    ("Mark all", &pane::MarkAll),
    ("Invert marks", &pane::InvertMarks),
    ("Clear marks", &pane::ClearMarks),
    ("Mark and move up", &pane::MarkUp),
    ("Mark and move down", &pane::MarkDown),
    ("Mark to the top", &pane::MarkToStart),
    ("Mark to the bottom", &pane::MarkToEnd),
    ("Switch to the other pane", &workspace::SwitchPane),
    ("Show jobs", &jobs::ToggleJobs),
    ("Settings", &settings_screen::OpenSettings),
    ("Show keys", &settings_screen::ShowKeys),
    ("Open the settings file", &settings_screen::OpenSettingsFile),
    ("Check for updates", &update::CheckForUpdates),
    ("Quit", &workspace::Quit),
];

/// What the palette also offers from a file list while tabs are on.
pub const TABS: &[Entry] = &[
    ("New tab", &pane::NewTab),
    ("Open in a new tab", &pane::OpenInNewTab),
    ("Close tab", &pane::CloseTab),
    ("Next tab", &pane::NextTab),
    ("Previous tab", &pane::PreviousTab),
];

/// What the palette also offers from a file list while the vim keys are on.
pub const VIM: &[Entry] = &[
    ("Down", &pane::vim::Down),
    ("Up", &pane::vim::Up),
    ("Half a page down", &pane::vim::HalfPageDown),
    ("Half a page up", &pane::vim::HalfPageUp),
    ("A page down", &pane::vim::PageDown),
    ("A page up", &pane::vim::PageUp),
    ("First item", &pane::vim::First),
    ("Last item", &pane::vim::Last),
    ("Visual mode", &pane::vim::Visual),
    ("Mark or unmark, then move up", &pane::vim::ToggleMarkUp),
    ("Left pane", &workspace::LeftPane),
    ("Right pane", &workspace::RightPane),
    ("Find in this folder", &pane::vim::Find),
    ("Next match", &pane::vim::NextMatch),
    ("Previous match", &pane::vim::PreviousMatch),
];

/// What the palette offers from the jobs drawer.
pub const JOBS: &[Entry] = &[
    ("Pause or resume the job", &jobs::PauseJob),
    ("Cancel or dismiss the job", &jobs::CancelJob),
    ("Overwrite", &jobs::Overwrite),
    ("Overwrite if newer", &jobs::OverwriteOlder),
    ("Keep both", &jobs::KeepBoth),
    ("Skip", &jobs::Skip),
    ("Overwrite all", &jobs::OverwriteAll),
    ("Overwrite all if newer", &jobs::OverwriteOlderAll),
    ("Keep both for all", &jobs::KeepBothAll),
    ("Skip all", &jobs::SkipAll),
    ("Undo", &workspace::Undo),
    ("Close jobs", &jobs::CloseJobs),
];

/// An open palette.
pub struct Palette {
    state: Entity<CommandState>,
    /// Where focus was when it opened; the picked command runs there.
    pub origin: FocusHandle,
    entries: Vec<Entry>,
    query: String,
    /// The commands as last listed, so a picked row maps back to its command.
    shown: Vec<Entry>,
    _focus_out: Subscription,
}

impl Palette {
    /// Opens a palette over `entries`, focused, that runs commands at
    /// `origin`; it closes itself when focus moves elsewhere, such as on a click.
    pub fn open(
        entries: Vec<Entry>,
        origin: FocusHandle,
        window: &mut Window,
        cx: &mut Context<workspace::Workspace>,
    ) -> Self {
        let state = cx.new(|cx| CommandState::new(window, cx));
        let field = state.focus_handle(cx);
        field.focus(window, cx);
        let focus_out = workspace::Workspace::close_on_focus_out(
            &field,
            workspace::Workspace::close_palette,
            window,
            cx,
        );
        Self {
            state,
            origin,
            entries,
            query: String::new(),
            shown: Vec::new(),
            _focus_out: focus_out,
        }
    }

    /// The command listed in `row`.
    pub fn picked(&self, row: usize) -> Option<Entry> {
        self.shown.get(row).copied()
    }

    /// The palette, listing the commands matching what's typed, best first,
    /// with ties going to the most recent of `recent`.
    pub fn render(
        &mut self,
        recent: &[&str],
        window: &mut Window,
        cx: &mut Context<workspace::Workspace>,
    ) -> impl IntoElement + use<> {
        self.shown = ranked(&self.entries, &self.query, recent);
        let list = theme::popup_list(Command::new(&self.state), window, cx);
        let items = self.shown.iter().enumerate().map(|(i, &(name, action))| {
            let shown = window
                .highest_precedence_binding_for_action_in(action, &self.origin)
                .map(|b| keys::show_binding(&b));
            let key = shown.clone().unwrap_or_default();
            CommandItem::new().label(name).child(move |_, cx| {
                h_flex()
                    .id(("command", i))
                    .aria_label(format!("{name} {key}"))
                    .w_full()
                    .justify_between()
                    .child(name)
                    .children(shown.clone().map(|shown| theme::key_hint(shown, cx)))
                    .test_support()
            })
        });
        let this = cx.entity().downgrade();
        let (on_query, on_confirm, on_cancel) = (this.clone(), this.clone(), this);
        let origin = self.origin.clone();
        theme::popup_layer(
            theme::popup(
                div().id("palette").occlude().w(theme::scaled(560.)),
                "Commands",
                cx,
            )
            .child(
                list.filterable(false)
                    .placeholder("Run a command")
                    .items(items)
                    .on_query(move |query, _, cx| {
                        let query = query.to_string();
                        on_query
                            .update(cx, |this, cx| {
                                if let Some(palette) = &mut this.palette {
                                    palette.query = query;
                                    cx.notify();
                                }
                            })
                            .ok();
                    })
                    .on_confirm(move |picked, window, cx| {
                        on_confirm
                            .update(cx, |this, cx| this.run_command(picked.row, window, cx))
                            .ok();
                    })
                    .on_cancel(move |window, cx| {
                        origin.focus(window, cx);
                        let this = on_cancel.clone();
                        // The palette is mid-update here; it goes once that's over.
                        window.defer(cx, move |_, cx| {
                            this.update(cx, |this, cx| this.close_palette(cx)).ok();
                        });
                    }),
            )
            .test_support(),
            cx,
        )
    }
}

/// The entries matching `query`, best match first; equal matches go in the
/// order of `recent`, most recent first, then in their own order.
fn ranked(entries: &[Entry], query: &str, recent: &[&str]) -> Vec<Entry> {
    let mut ranked: Vec<(i32, usize, Entry)> = entries
        .iter()
        .filter_map(|&entry| {
            let recency = recent.iter().position(|r| *r == entry.0);
            Some((score(query, entry.0)?, recency.unwrap_or(usize::MAX), entry))
        })
        .collect();
    ranked.sort_by_key(|&(score, recency, _)| (Reverse(score), recency));
    ranked.into_iter().map(|(_, _, entry)| entry).collect()
}

/// How well `query` matches `name`, higher being better, or `None` unless
/// its letters appear in `name` in order, ignoring case and spaces. Letters
/// at the start of a word and letters right after the previous one count more.
pub(crate) fn score(query: &str, name: &str) -> Option<i32> {
    let name: Vec<char> = name.to_lowercase().chars().collect();
    let (mut score, mut from, mut last) = (0, 0, None);
    for wanted in query.to_lowercase().chars().filter(|c| !c.is_whitespace()) {
        let at = (from..name.len()).find(|&i| name[i] == wanted)?;
        score += 1;
        if at == 0 || name[at - 1] == ' ' {
            score += 8;
        }
        if last.is_some_and(|last| last + 1 == at) {
            score += 4;
        }
        (from, last) = (at + 1, Some(at));
    }
    Some(score)
}
