//! The bookmark picker. Ctrl+B opens a search over the folders the settings
//! file's `[bookmarks]` lists, where the command palette opens, for the pane
//! that had the focus. Typing matches as in the palette, over each
//! bookmark's name and folder. Picking one takes that pane there or opens it
//! in a new tab; Delete takes the picked one off the list once there's
//! nothing after the caret for it to delete.

use std::{cmp::Reverse, collections::HashSet, path::PathBuf};

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    component::{
        ActiveTheme as _,
        command::{Command, CommandItem, CommandState},
        h_flex, input,
    },
    *,
};
use spud_core::settings::{Bookmark, TABS, short_path};

use crate::{palette, pane::Pane, settings::Store, theme as ink, workspace::Workspace};

actions!(bookmarks, [GoInNewTab]);

pub(crate) const CONTEXT: &str = "BookmarkPicker";

/// An open picker.
pub struct Picker {
    state: Entity<CommandState>,
    /// The pane it acts on, and which one that is: "left" or "right".
    pub pane: Entity<Pane>,
    side: &'static str,
    query: String,
    /// The bookmarks as last listed, so a picked row maps back to its bookmark.
    shown: Vec<Bookmark>,
    /// The bookmarked folders found not to be there.
    missing: HashSet<PathBuf>,
    _focus_out: Subscription,
    _looks: Vec<Task<()>>,
}

impl Picker {
    /// Opens a picker, focused, that acts on `pane`, the `side` one; it
    /// closes itself when focus moves elsewhere, such as on a click. Whether
    /// each bookmarked folder is there is looked up off the UI thread, since
    /// a drive that's gone can take a while to say so.
    pub fn open(
        pane: Entity<Pane>,
        side: &'static str,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Self {
        let state = cx.new(|cx| CommandState::new(window, cx));
        let field = state.focus_handle(cx);
        field.focus(window, cx);
        let focus_out = Workspace::close_on_focus_out(&field, Workspace::close_picker, window, cx);
        let dirs: Vec<PathBuf> = Store::get(cx)
            .bookmarks()
            .iter()
            .map(|b| b.path.clone())
            .collect();
        let looks = dirs
            .into_iter()
            .map(|dir| {
                let there = cx.background_executor().spawn({
                    let dir = dir.clone();
                    async move { dir.is_dir() }
                });
                cx.spawn(async move |this, cx| {
                    if there.await {
                        return;
                    }
                    this.update(cx, |this, cx| {
                        if let Some(picker) = &mut this.picker {
                            picker.missing.insert(dir);
                            cx.notify();
                        }
                    })
                    .ok();
                })
            })
            .collect();
        Self {
            state,
            pane,
            side,
            query: String::new(),
            shown: Vec::new(),
            missing: HashSet::new(),
            _focus_out: focus_out,
            _looks: looks,
        }
    }

    /// The bookmark in `row`, or in the highlighted row with `None`.
    pub fn picked(&self, row: Option<usize>, cx: &App) -> Option<Bookmark> {
        let row = row.or_else(|| Some(self.state.read(cx).selected_index()?.row))?;
        self.shown.get(row).cloned()
    }

    /// The picker, listing the bookmarks matching what's typed, best first,
    /// with a line under them naming its keys; with no bookmarks, a line
    /// saying how to make one instead.
    pub fn render(&mut self, cx: &mut Context<Workspace>) -> impl IntoElement + use<> {
        let settings = Store::get(cx);
        self.shown = ranked(settings.bookmarks(), &self.query);
        let none = settings.bookmarks().is_empty();
        let tabs = settings.switch(&TABS);
        let items = self.shown.iter().enumerate().map(|(i, bookmark)| {
            let name = bookmark.name.clone();
            let path = short_path(&bookmark.path);
            let missing = self.missing.contains(&bookmark.path);
            let label = if missing {
                format!("{name} {path} missing")
            } else {
                format!("{name} {path}")
            };
            CommandItem::new().label(name.clone()).child(move |_, _| {
                h_flex()
                    .id(("bookmark", i))
                    .aria_label(label.clone())
                    .w_full()
                    .gap(ink::scaled(12.))
                    .child(div().flex_none().child(name.clone()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(rgb(ink::QUIET))
                            .child(path.clone()),
                    )
                    .when(missing, |row| {
                        row.child(
                            div()
                                .flex_none()
                                .text_color(rgb(ink::FAINT))
                                .child("missing"),
                        )
                    })
                    .test_support()
            })
        });
        let make_one = crate::keys::shown(&crate::pane::BookmarkThisFolder, cx).map_or_else(
            || "No bookmarks yet".to_string(),
            |key| format!("No bookmarks yet · {key} bookmarks the folder you're in"),
        );
        let hint = if cfg!(target_os = "macos") {
            ["⏎ go", "⌘⏎ new tab", "⌦ remove"]
        } else {
            ["Enter go", "Ctrl+Enter new tab", "Del remove"]
        };
        let hint = if tabs {
            hint.join(" · ")
        } else {
            [hint[0], hint[2]].join(" · ")
        };
        let this = cx.entity().downgrade();
        let (on_query, on_confirm, on_cancel, on_new_tab, on_delete) =
            (this.clone(), this.clone(), this.clone(), this.clone(), this);
        let state = self.state.clone();
        let origin = self.pane.focus_handle(cx);
        let placeholder = format!("Go to a bookmark in the {} pane", self.side);
        let theme = cx.theme();
        div()
            .absolute()
            .top(ink::scaled(48.))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .child(
                div()
                    .id("bookmark-picker")
                    .aria_label(placeholder.clone())
                    .key_context(CONTEXT)
                    .on_action(move |_: &GoInNewTab, window, cx| {
                        on_new_tab
                            .update(cx, |this, cx| this.go_to_bookmark(None, true, window, cx))
                            .ok();
                    })
                    // Delete at the end of the typed text would change nothing, so it
                    // takes the bookmark off instead; elsewhere it deletes as usual.
                    .capture_action(move |_: &input::Delete, window, cx| {
                        let before = state.read(cx).query(cx);
                        let (state, this) = (state.clone(), on_delete.clone());
                        window.defer(cx, move |_, cx| {
                            if state.read(cx).query(cx) == before {
                                this.update(cx, |this, cx| this.remove_bookmark(cx)).ok();
                            }
                        });
                    })
                    .occlude()
                    .w(ink::scaled(560.))
                    // Narrower than its longest line in a small window; the lines wrap.
                    .min_w_0()
                    .bg(theme.popover)
                    .shadow_lg()
                    .child(
                        Command::new(&self.state)
                            .filterable(false)
                            .placeholder(placeholder)
                            .items(items)
                            .when(none, |command| {
                                command.empty(move |_, _, _| {
                                    div()
                                        .id("bookmarks-none")
                                        .aria_label(make_one.clone())
                                        // In line with the rows' text.
                                        .px(ink::scaled(6.))
                                        .text_color(rgb(ink::FAINT))
                                        .child(make_one.clone())
                                        .test_support()
                                })
                            })
                            .when(!none, |command| {
                                command.footer(move |_, _, _| {
                                    div()
                                        .id("bookmark-keys")
                                        .aria_label(hint.clone())
                                        .px(ink::scaled(12.))
                                        .py(ink::scaled(4.))
                                        .text_color(rgb(ink::FAINT))
                                        .child(hint.clone())
                                        .test_support()
                                })
                            })
                            .on_query(move |query, _, cx| {
                                let query = query.to_string();
                                on_query
                                    .update(cx, |this, cx| {
                                        if let Some(picker) = &mut this.picker {
                                            picker.query = query;
                                            cx.notify();
                                        }
                                    })
                                    .ok();
                            })
                            .on_confirm(move |picked, window, cx| {
                                on_confirm
                                    .update(cx, |this, cx| {
                                        this.go_to_bookmark(Some(picked.row), false, window, cx)
                                    })
                                    .ok();
                            })
                            .on_cancel(move |window, cx| {
                                origin.focus(window, cx);
                                let this = on_cancel.clone();
                                // The picker is mid-update here; it goes once that's over.
                                window.defer(cx, move |_, cx| {
                                    this.update(cx, |this, cx| this.close_picker(cx)).ok();
                                });
                            }),
                    )
                    .test_support(),
            )
    }
}

/// The bookmarks matching `query` by name or folder, best match first; a
/// match on the name goes before an equally good one on the folder, and
/// equal matches stay in their order.
fn ranked(bookmarks: &[Bookmark], query: &str) -> Vec<Bookmark> {
    let mut ranked: Vec<(i32, bool, &Bookmark)> = bookmarks
        .iter()
        .filter_map(|bookmark| {
            let name = palette::score(query, &bookmark.name);
            let path = palette::score(query, &short_path(&bookmark.path));
            let best = name.max(path)?;
            Some((best, name != Some(best), bookmark))
        })
        .collect();
    ranked.sort_by_key(|&(score, on_folder, _)| (Reverse(score), on_folder));
    ranked.into_iter().map(|(_, _, b)| b.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    // `gpui_kit::*` brings GPUI's `test` macro into scope; plain tests need the built-in one.
    use ::core::prelude::v1::test;

    fn bookmark(name: &str, path: &str) -> Bookmark {
        Bookmark {
            name: name.into(),
            path: path.into(),
        }
    }

    fn names(bookmarks: Vec<Bookmark>) -> Vec<String> {
        bookmarks.into_iter().map(|b| b.name).collect()
    }

    #[test]
    fn with_nothing_typed_the_bookmarks_stay_in_their_order() {
        let bookmarks = [bookmark("b", "/b"), bookmark("a", "/a")];
        assert_eq!(names(ranked(&bookmarks, "")), ["b", "a"]);
    }

    #[test]
    fn a_match_on_the_name_goes_before_an_equal_one_on_the_folder() {
        // "ab" matches "/ab" and "xab" alike: neither at the start of a word.
        let bookmarks = [bookmark("zz", "/ab"), bookmark("xab", "/zz")];
        assert_eq!(names(ranked(&bookmarks, "ab")), ["xab", "zz"]);
    }

    #[test]
    fn a_better_match_on_the_folder_goes_first() {
        let bookmarks = [bookmark("xmxexdxixa", "/zz"), bookmark("zz", "/srv/media")];
        assert_eq!(names(ranked(&bookmarks, "media")), ["zz", "xmxexdxixa"]);
    }
}
