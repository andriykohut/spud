//! The command palette. Ctrl+Shift+P opens a search over the commands that
//! apply where focus was, the file list or the jobs drawer, each with its
//! key; picking one runs it there, as if its key had been pressed. Typing
//! matches letters in order with gaps allowed, so "nf" finds New folder; with
//! nothing typed, the commands run most recently come first.

use std::cmp::Reverse;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    component::{
        command::{Command, CommandItem, CommandState},
        h_flex,
    },
    *,
};

use spud_core::{
    i18n::{self, Language},
    t,
};

use crate::{jobs, keys, pane, settings_screen, theme, update, workspace};

/// A command as the palette lists it: the message naming it and the action it runs.
pub type Entry = (&'static str, &'static dyn Action);

/// What the palette offers from a file list.
pub const LIST: &[Entry] = &[
    ("cmd-open", &pane::Open),
    ("cmd-open-with", &workspace::OpenWith),
    ("cmd-quick-preview", &workspace::QuickView),
    ("cmd-compare-files", &workspace::CompareFiles),
    ("cmd-go-to-the-parent-folder", &pane::Parent),
    ("cmd-go-back", &pane::GoBack),
    ("cmd-go-forward", &pane::GoForward),
    ("cmd-bookmark-this-folder", &pane::BookmarkThisFolder),
    ("cmd-go-to-a-bookmark", &workspace::GoToABookmark),
    ("cmd-go-to-a-drive", &workspace::GoToADrive),
    ("cmd-find-a-file", &workspace::FindAFile),
    ("cmd-search-inside-files", &workspace::SearchInsideFiles),
    ("cmd-refresh", &pane::Refresh),
    ("cmd-sort-by-name", &pane::SortByName),
    ("cmd-sort-by-size", &pane::SortBySize),
    ("cmd-sort-by-modified", &pane::SortByModified),
    ("cmd-reverse-sort", &pane::ReverseSort),
    ("cmd-show-or-hide-hidden-files", &pane::ToggleHidden),
    ("cmd-bigger-text", &theme::BiggerText),
    ("cmd-smaller-text", &theme::SmallerText),
    ("cmd-default-text-size", &theme::DefaultTextSize),
    ("cmd-go-to-a-folder", &pane::GoToPath),
    ("cmd-copy-to-the-other-pane", &workspace::CopyTo),
    ("cmd-move-to-the-other-pane", &workspace::MoveTo),
    ("cmd-extract", &workspace::Extract),
    ("cmd-extract-here", &pane::ExtractHere),
    ("cmd-pack", &workspace::Pack),
    ("cmd-copy", &workspace::CopyFiles),
    ("cmd-cut", &workspace::CutFiles),
    ("cmd-paste", &workspace::PasteFiles),
    #[cfg(target_os = "macos")]
    ("cmd-move-copied-items-here", &workspace::MoveHere),
    ("cmd-copy-full-paths", &workspace::CopyPaths),
    ("cmd-reveal-in-file-manager", &pane::RevealInFileManager),
    ("cmd-rename", &pane::Rename),
    ("cmd-new-folder", &pane::NewFolder),
    ("cmd-delete", &pane::Delete),
    ("cmd-delete-permanently", &pane::DeletePermanently),
    ("cmd-undo", &workspace::Undo),
    ("cmd-mark-or-unmark", &pane::ToggleMark),
    ("cmd-mark-all", &pane::MarkAll),
    ("cmd-invert-marks", &pane::InvertMarks),
    ("cmd-clear-marks", &pane::ClearMarks),
    ("cmd-mark-and-move-up", &pane::MarkUp),
    ("cmd-mark-and-move-down", &pane::MarkDown),
    ("cmd-mark-to-the-top", &pane::MarkToStart),
    ("cmd-mark-to-the-bottom", &pane::MarkToEnd),
    ("cmd-switch-to-the-other-pane", &workspace::SwitchPane),
    ("cmd-show-jobs", &jobs::ToggleJobs),
    ("cmd-settings", &settings_screen::OpenSettings),
    ("cmd-show-keys", &settings_screen::ShowKeys),
    (
        "cmd-open-the-settings-file",
        &settings_screen::OpenSettingsFile,
    ),
    ("cmd-check-for-updates", &update::CheckForUpdates),
    ("cmd-quit", &workspace::Quit),
];

/// What the palette also offers from a file list while tabs are on.
pub const TABS: &[Entry] = &[
    ("cmd-new-tab", &pane::NewTab),
    ("cmd-open-in-a-new-tab", &pane::OpenInNewTab),
    ("cmd-close-tab", &pane::CloseTab),
    ("cmd-next-tab", &pane::NextTab),
    ("cmd-previous-tab", &pane::PreviousTab),
    ("cmd-move-tab-left", &pane::MoveTabLeft),
    ("cmd-move-tab-right", &pane::MoveTabRight),
];

/// What the palette also offers from a file list while the vim keys are on.
pub const VIM: &[Entry] = &[
    ("cmd-down", &pane::vim::Down),
    ("cmd-up", &pane::vim::Up),
    ("cmd-half-page-down", &pane::vim::HalfPageDown),
    ("cmd-half-page-up", &pane::vim::HalfPageUp),
    ("cmd-page-down", &pane::vim::PageDown),
    ("cmd-page-up", &pane::vim::PageUp),
    ("cmd-first-item", &pane::vim::First),
    ("cmd-last-item", &pane::vim::Last),
    ("cmd-visual-mode", &pane::vim::Visual),
    ("cmd-mark-or-unmark-and-move-up", &pane::vim::ToggleMarkUp),
    ("cmd-left-pane", &workspace::LeftPane),
    ("cmd-right-pane", &workspace::RightPane),
    ("cmd-find-in-this-folder", &pane::vim::Find),
    ("cmd-next-match", &pane::vim::NextMatch),
    ("cmd-previous-match", &pane::vim::PreviousMatch),
];

/// What the palette offers from the jobs drawer.
pub const JOBS: &[Entry] = &[
    ("cmd-pause-or-resume-the-job", &jobs::PauseJob),
    ("cmd-cancel-or-dismiss-the-job", &jobs::CancelJob),
    ("cmd-overwrite", &jobs::Overwrite),
    ("cmd-overwrite-if-newer", &jobs::OverwriteOlder),
    ("cmd-keep-both", &jobs::KeepBoth),
    ("cmd-skip", &jobs::Skip),
    ("cmd-overwrite-all", &jobs::OverwriteAll),
    ("cmd-overwrite-all-if-newer", &jobs::OverwriteOlderAll),
    ("cmd-keep-both-for-all", &jobs::KeepBothAll),
    ("cmd-skip-all", &jobs::SkipAll),
    ("cmd-undo", &workspace::Undo),
    ("cmd-close-jobs", &jobs::CloseJobs),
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
    /// with ties going to the most recent of `recent`. While `in_archive`,
    /// [`pane::CHANGES`] are drawn quiet; picked, they still run.
    pub fn render(
        &mut self,
        recent: &[&str],
        in_archive: bool,
        window: &mut Window,
        cx: &mut Context<workspace::Workspace>,
    ) -> impl IntoElement + use<> {
        self.shown = ranked(&self.entries, &self.query, recent);
        let list = theme::popup_list(Command::new(&self.state), window, cx);
        let items = self.shown.iter().enumerate().map(|(i, &(id, action))| {
            let name = t!(id);
            let shown = window
                .highest_precedence_binding_for_action_in(action, &self.origin)
                .map(|b| keys::show_binding(&b));
            let key = shown.clone().unwrap_or_default();
            let quiet = in_archive && pane::changes(action);
            CommandItem::new().label(name.clone()).child(move |_, cx| {
                h_flex()
                    .id(("command", i))
                    .aria_label(format!("{name} {key}"))
                    .w_full()
                    .justify_between()
                    .when(quiet, |row| row.text_color(rgb(theme::tones(cx).quiet)))
                    .child(name.clone())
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
                t!("palette-title"),
                cx,
            )
            .child(
                list.filterable(false)
                    .placeholder(t!("palette-search"))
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

/// The entries matching `query` by their names in the language shown or in English, best
/// match first; equal matches go in the order of `recent`, most recent first, then in their
/// own order.
fn ranked(entries: &[Entry], query: &str, recent: &[&str]) -> Vec<Entry> {
    let mut ranked: Vec<(i32, usize, Entry)> = entries
        .iter()
        .filter_map(|&entry| {
            let recency = recent.iter().position(|r| *r == entry.0);
            let names = [t!(entry.0), i18n::text(Language::English, entry.0, None)];
            let best = names.iter().filter_map(|name| score(query, name)).max()?;
            Some((best, recency.unwrap_or(usize::MAX), entry))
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
