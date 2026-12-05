//! The finder. Ctrl+P opens a search over every file and folder under the
//! focused pane's folder, where the command palette opens. What's typed is
//! matched against each one's whole path as fzf does ([`spud_core::find`]),
//! and the best matches show while the folder is still being walked, above
//! a line that counts them. What it skips comes from the settings, and
//! Ctrl+I skips nothing until it closes.

use std::{ops::Range, path::PathBuf, sync::Arc, time::Duration};

use futures::{StreamExt as _, channel::mpsc};
use gpui_kit::{
    component::{
        ActiveTheme as _,
        command::{Command, CommandItem, CommandState},
        h_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use spud_core::{
    find::{LiveSearch, Row, Skip, grouped},
    t,
};

use crate::{
    pane::{Pane, tab_name},
    settings::Store,
    theme as ink,
    workspace::Workspace,
};

actions!(finder, [ShowInPane, AllFiles]);

pub(crate) const CONTEXT: &str = "Finder";

/// The most rows handed to the list; the box shows about ten at a time.
const ROWS: u32 = 100;

/// How long the finder waits after taking in news before taking in more:
/// at most 60 redraws a second while a big folder is walked.
const SETTLE: Duration = Duration::from_millis(16);

/// An open finder.
pub struct Finder {
    state: Entity<CommandState>,
    /// The pane it acts on.
    pub pane: Entity<Pane>,
    root: PathBuf,
    query: String,
    /// Whether it skips nothing, after Ctrl+I.
    all: bool,
    search: LiveSearch,
    /// The rows as last drawn, so a picked row maps back to its item.
    shown: Vec<Row>,
    _wake: Task<()>,
    _focus_out: Subscription,
}

impl Finder {
    /// Opens a finder, focused, over `pane`'s folder, skipping what the
    /// settings say; it closes itself when focus moves elsewhere, such as on
    /// a click.
    pub fn open(pane: Entity<Pane>, window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let state = cx.new(|cx| CommandState::new(window, cx));
        let field = state.focus_handle(cx);
        field.focus(window, cx);
        let focus_out = Workspace::close_on_focus_out(&field, Workspace::close_finder, window, cx);
        let root = pane.read(cx).dir().to_path_buf();
        let (search, wake) = start(&root, &Store::get(cx).find_skip(), cx);
        Self {
            state,
            pane,
            root,
            query: String::new(),
            all: false,
            search,
            shown: Vec::new(),
            _wake: wake,
            _focus_out: focus_out,
        }
    }

    /// Skips nothing from now on, or what the settings say again, and
    /// searches afresh for what's typed.
    fn flip_all(&mut self, cx: &mut Context<Workspace>) {
        self.all = !self.all;
        let skip = if self.all {
            Skip::nothing()
        } else {
            Store::get(cx).find_skip()
        };
        let (search, wake) = start(&self.root, &skip, cx);
        (self.search, self._wake) = (search, wake);
        self.search.set_query(&self.query);
        cx.notify();
    }

    /// The match in `row`, or in the highlighted row with `None`, as last
    /// drawn.
    pub fn picked(&self, row: Option<usize>, cx: &App) -> Option<Row> {
        let row = row.or_else(|| Some(self.state.read(cx).selected_index()?.row))?;
        self.shown.get(row).cloned()
    }

    /// The finder: the best matches for what's typed, then a line counting
    /// them and one naming its keys.
    pub fn render(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> impl IntoElement + use<> {
        let tones = ink::tones(cx);
        let results = self.search.results();
        self.shown = results.rows;
        let theme = cx.theme();
        let accent = theme.blue;
        let items = self.shown.iter().enumerate().map(|(i, row)| {
            let shown: SharedString = row.shown.clone().into();
            let lit = lit_ranges(&row.shown, &row.lit);
            CommandItem::new().label(shown.clone()).child(move |_, _| {
                let highlights = lit.iter().map(|range| {
                    let style = HighlightStyle {
                        color: Some(accent),
                        ..HighlightStyle::default()
                    };
                    (range.clone(), style)
                });
                div()
                    .id(("found", i))
                    .aria_label(shown.clone())
                    .w_full()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis_start()
                    .child(StyledText::new(shown.clone()).with_highlights(highlights))
                    .test_support()
            })
        });
        let count: SharedString = Count {
            found: results.found,
            matched: results.matched,
            typed: !self.query.is_empty(),
            walking: results.walking,
            busy: results.busy,
            all: self.all,
        }
        .line()
        .into();
        let keys = t!("find-keys");
        let this = cx.entity().downgrade();
        let (on_query, on_confirm, on_cancel, on_show, on_all) =
            (this.clone(), this.clone(), this.clone(), this.clone(), this);
        let origin = self.pane.focus_handle(cx);
        let placeholder = t!("find-in", folder = tab_name(&self.root));
        ink::popup_layer(
            div()
                .id("finder")
                .aria_label(placeholder.clone())
                .key_context(CONTEXT)
                .on_action(move |_: &ShowInPane, window, cx| {
                    on_show
                        .update(cx, |this, cx| this.pick_found(None, true, window, cx))
                        .ok();
                })
                .on_action(move |_: &AllFiles, _, cx| {
                    on_all
                        .update(cx, |this, cx| {
                            if let Some(finder) = &mut this.finder {
                                finder.flip_all(cx);
                            }
                        })
                        .ok();
                })
                .occlude()
                .w(ink::scaled(720.))
                // Narrower than its longest line in a small window; the lines wrap.
                .min_w_0()
                .map(|finder| ink::popup(finder, t!("cmd-find-a-file"), cx))
                .child(
                    ink::popup_list(Command::new(&self.state), window, cx)
                        .filterable(false)
                        .placeholder(placeholder)
                        .items(items)
                        // The count line says when nothing is found or matches.
                        .empty(|_, _, _| div().id("finder-blank").test_support())
                        // The keys, and at the line's other end how much is found.
                        .footer(move |_, _, cx| {
                            h_flex()
                                .flex_wrap()
                                .px(ink::scaled(12.))
                                .pt(ink::scaled(6.))
                                .gap_x(ink::scaled(16.))
                                .child(
                                    div()
                                        .id("finder-keys")
                                        .aria_label(keys.clone())
                                        .child(ink::hints(&keys, cx))
                                        .test_support(),
                                )
                                .child(div().flex_1())
                                .child(
                                    div()
                                        .id("finder-count")
                                        .aria_label(count.clone())
                                        .flex_none()
                                        .font_family(cx.theme().mono_font_family.clone())
                                        .text_color(rgb(tones.quiet))
                                        .child(count.clone())
                                        .test_support(),
                                )
                        })
                        .on_query(move |query, _, cx| {
                            let query = query.to_string();
                            on_query
                                .update(cx, |this, cx| {
                                    if let Some(finder) = &mut this.finder {
                                        finder.search.set_query(&query);
                                        finder.query = query;
                                        cx.notify();
                                    }
                                })
                                .ok();
                        })
                        .on_confirm(move |picked, window, cx| {
                            on_confirm
                                .update(cx, |this, cx| {
                                    this.pick_found(Some(picked.row), false, window, cx)
                                })
                                .ok();
                        })
                        .on_cancel(move |window, cx| {
                            origin.focus(window, cx);
                            let this = on_cancel.clone();
                            // The finder is mid-update here; it goes once that's over.
                            window.defer(cx, move |_, cx| {
                                this.update(cx, |this, cx| this.close_finder(cx)).ok();
                            });
                        }),
                )
                .test_support(),
            cx,
        )
    }
}

/// What the finder's count line tells, as of the search's last tick.
struct Count {
    found: u32,
    matched: u32,
    /// Whether anything is typed.
    typed: bool,
    walking: bool,
    busy: bool,
    /// Whether nothing is skipped.
    all: bool,
}

impl Count {
    /// The line: how many items were found, and how many of them match once
    /// something is typed, then whether the walk is still going and whether
    /// nothing is skipped.
    fn line(&self) -> String {
        let mut line = if self.found == 0 && !self.busy {
            t!("find-nothing")
        } else if self.typed {
            let (matched, found) = (grouped(self.matched), grouped(self.found));
            t!("find-matched", matched = matched, found = found)
        } else {
            t!(
                "find-files",
                count = self.found,
                shown = grouped(self.found)
            )
        };
        if self.walking {
            line = format!("{line} · {}", t!("find-looking"));
        }
        if self.all {
            line = format!("{line} · {}", t!("find-all-files"));
        }
        line
    }
}

/// Starts searching `root`, skipping what `skip` says. The task redraws
/// the workspace as the search's news comes, no more often than [`SETTLE`]
/// allows; drawing the finder takes the news in.
fn start(
    root: &std::path::Path,
    skip: &Skip,
    cx: &mut Context<Workspace>,
) -> (LiveSearch, Task<()>) {
    let (news, mut heard) = mpsc::unbounded::<()>();
    let search = LiveSearch::start(
        root,
        skip,
        ROWS,
        Arc::new(move || {
            news.unbounded_send(()).ok();
        }),
    );
    let wake = cx.spawn(async move |this, cx| {
        while heard.next().await.is_some() {
            while heard.try_recv().is_ok() {}
            if this.update(cx, |_, cx| cx.notify()).is_err() {
                return;
            }
            cx.background_executor().timer(SETTLE).await;
        }
    });
    (search, wake)
}

/// The byte ranges in `text` of the chars at `lit`, ascending, with
/// neighbours joined into one range.
fn lit_ranges(text: &str, lit: &[usize]) -> Vec<Range<usize>> {
    let mut ranges: Vec<Range<usize>> = Vec::new();
    let mut lit = lit.iter().peekable();
    for (at, (byte, char)) in text.char_indices().enumerate() {
        if lit.peek() != Some(&&at) {
            continue;
        }
        lit.next();
        let end = byte + char.len_utf8();
        match ranges.last_mut() {
            Some(last) if last.end == byte => last.end = end,
            _ => ranges.push(byte..end),
        }
    }
    ranges
}

#[cfg(test)]
mod tests {
    use super::*;
    // `gpui_kit::*` brings GPUI's `test` macro into scope; plain tests need the built-in one.
    use ::core::prelude::v1::test;

    /// The count line for `found` items, all matching.
    fn count(found: u32) -> Count {
        Count {
            found,
            matched: found,
            typed: false,
            walking: false,
            busy: false,
            all: false,
        }
    }

    #[test]
    fn with_nothing_typed_the_count_is_of_everything_found() {
        assert_eq!(count(41207).line(), "41,207 files");
    }

    #[test]
    fn with_something_typed_the_count_is_of_the_matches() {
        let typed = Count {
            matched: 3,
            typed: true,
            ..count(41207)
        };
        assert_eq!(typed.line(), "3 of 41,207");
    }

    #[test]
    fn the_count_says_looking_while_the_walk_goes_on() {
        let walking = Count {
            walking: true,
            busy: true,
            ..count(41207)
        };
        assert_eq!(walking.line(), "41,207 files · looking…");
        let typed = Count {
            matched: 3,
            typed: true,
            ..walking
        };
        assert_eq!(typed.line(), "3 of 41,207 · looking…");
    }

    #[test]
    fn the_count_says_all_files_when_nothing_is_skipped() {
        let all = Count {
            walking: true,
            busy: true,
            all: true,
            ..count(7)
        };
        assert_eq!(all.line(), "7 files · looking… · all files");
    }

    #[test]
    fn nothing_found_once_settled_says_so() {
        assert_eq!(count(0).line(), "Nothing here to find");
        let still = Count {
            walking: true,
            busy: true,
            ..count(0)
        };
        assert_eq!(still.line(), "0 files · looking…");
    }

    #[test]
    fn lit_chars_become_byte_ranges_with_neighbours_joined() {
        assert_eq!(lit_ranges("fjörd.rs", &[0, 2, 3, 6]), [0..1, 2..5, 7..8]);
    }
}
