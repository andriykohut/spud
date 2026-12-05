//! The compare view, over the whole window as the viewer is: two files' text
//! side by side, the first on the left, with what changed marked and the
//! unchanged runs folded; for files that can't be shown as text, whether
//! their bytes match and where they first part.

use std::{
    io,
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
};

use crate::{
    keys, theme as ink,
    viewer::{Stop, file_name},
};
use gpui_kit::{
    component::{
        ActiveTheme as _,
        diff::{Diff, DiffFile, DiffHunkSeparator, DiffInlineUnit, DiffMode, DiffState},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use spud_core::{
    compare::{self, Compared},
    format_size,
};

actions!(compare, [CloseCompare, NextChange, PreviousChange]);

pub(crate) const CONTEXT: &str = "Compare";

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("escape", CloseCompare, Some(CONTEXT)),
        KeyBinding::new("f7", NextChange, Some(CONTEXT)),
        KeyBinding::new("shift-f7", PreviousChange, Some(CONTEXT)),
    ]);
}

pub struct Compare {
    paths: [PathBuf; 2],
    shown: Shown,
    focus: FocusHandle,
    _compare: Task<()>,
    /// Stops a comparison still reading when the view closes.
    _stop: Stop,
}

enum Shown {
    Comparing,
    Diff(Entity<DiffState>),
    /// What the comparison found, when it has no lines to show.
    Said(String),
}

impl Focusable for Compare {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Compare {
    /// Compares the files at `a` and `b` in the background, then shows how they differ.
    pub fn new(a: PathBuf, b: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let (left, right, stopped) = (a.clone(), b.clone(), stop.clone());
        let compared = cx
            .background_executor()
            .spawn(async move { compare::compare(&left, &right, &stopped) });
        let compare = cx.spawn_in(window, async move |this, cx| {
            let compared = compared.await;
            let _ = this.update_in(cx, |this, window, cx| this.show(compared, window, cx));
        });
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        Self {
            paths: [a, b],
            shown: Shown::Comparing,
            focus,
            _compare: compare,
            _stop: Stop(stop),
        }
    }

    fn show(
        &mut self,
        compared: io::Result<Compared>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.shown = match compared {
            Ok(Compared::Patch(patch)) => match DiffFile::parse(&patch) {
                Ok(files) => {
                    let state = cx.new(|cx| {
                        DiffState::new(files, cx)
                            .with_mode(DiffMode::Split)
                            .with_inline_unit(Some(DiffInlineUnit::Character))
                    });
                    state.focus_handle(cx).focus(window, cx);
                    Shown::Diff(state)
                }
                Err(e) => Shown::Said(format!("Couldn't compare: {e}")),
            },
            Ok(Compared::SameText {
                line_endings: false,
            })
            | Ok(Compared::Bytes(None)) => Shown::Said("The files are identical".into()),
            Ok(Compared::SameText { line_endings: true }) => {
                Shown::Said("Same text; only the line endings differ".into())
            }
            Ok(Compared::Bytes(Some(at))) => {
                Shown::Said(format!("The files differ, starting at offset {at}"))
            }
            Err(e) => Shown::Said(format!("Couldn't compare: {e}")),
        };
        cx.notify();
    }

    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        if let Shown::Diff(state) = &self.shown {
            state.update(cx, |state, cx| {
                if forward {
                    state.next_change(cx);
                } else {
                    state.previous_change(cx);
                }
            });
        }
    }

    /// The header's text: both names, then both sizes and, once shown, how
    /// many lines were added and removed. Names that are the same get their
    /// folder's name in front.
    fn title(&self, cx: &App) -> (String, String) {
        let [a, b] = self.paths.each_ref().map(|p| file_name(p));
        let names = if a == b {
            self.paths.each_ref().map(|p| {
                let folder = p.parent().map(file_name).unwrap_or_default();
                Path::new(&folder).join(&a).display().to_string()
            })
        } else {
            [a, b]
        };
        let [a_size, b_size] = self.paths.each_ref().map(|p| {
            p.metadata()
                .map(|m| format_size(m.len()))
                .unwrap_or_default()
        });
        let mut details = format!(" \u{b7} {a_size} ↔ {b_size}");
        if let Shown::Diff(state) = &self.shown
            && let [file] = state.read(cx).files()
        {
            details += &format!(" \u{b7} +{} −{}", file.additions(), file.deletions());
        }
        (names.join(" ↔ "), details)
    }
}

impl Render for Compare {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tones = ink::tones(cx);
        let (names, details) = self.title(cx);
        let hints = match self.shown {
            Shown::Diff(_) => {
                let key = |action: &dyn Action| keys::shown(action, cx).unwrap_or_default();
                format!(
                    "{} next change \u{b7} {} previous \u{b7} Esc close",
                    key(&NextChange),
                    key(&PreviousChange)
                )
            }
            _ => "Esc close".into(),
        };
        let body = match &self.shown {
            Shown::Diff(state) => Diff::new(state)
                .header_visible(false)
                // The patch is one hunk holding every line, so its `@@` header says nothing.
                .hunk_separator(DiffHunkSeparator::LineInfo)
                .border_0()
                .into_any_element(),
            Shown::Comparing => said("Comparing…", cx),
            Shown::Said(text) => said(text, cx),
        };
        let theme = cx.theme();
        v_flex()
            .id("compare")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &NextChange, _, cx| this.step(true, cx)))
            .on_action(cx.listener(|this, _: &PreviousChange, _, cx| this.step(false, cx)))
            .size_full()
            .map(|view| ink::framed(view, true, cx))
            .child(
                // The names, sizes and changes are the legend on the frame's top line, and the
                // keys the one at its other end, as in the viewer.
                ink::on_top_line()
                    .text_size(ink::scaled(12.))
                    .child(
                        ink::legend(cx)
                            .id("compare-title")
                            .aria_label(format!("{names}{details}"))
                            .test_support()
                            .gap_0()
                            .overflow_hidden()
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(names),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .font_family(theme.mono_font_family.clone())
                                    .text_color(rgb(tones.quiet))
                                    .child(details),
                            ),
                    )
                    .child(div().flex_1())
                    .child(ink::legend(cx).flex_none().child(ink::hints(&hints, cx))),
            )
            .child(div().flex_1().min_h_0().child(body))
            .test_support()
    }
}

/// `text` in place of the two files' lines.
fn said(text: &str, cx: &App) -> AnyElement {
    div()
        .id("compare-said")
        .aria_label(text.to_string())
        .test_support()
        .p_6()
        .text_color(cx.theme().muted_foreground)
        .child(text.to_string())
        .into_any_element()
}
