//! The Open with picker. It lists the apps the system says can open the items
//! a command acts on, where the command palette opens: the app they open in
//! by default first, marked so, then the rest by name. Typing matches as in
//! the palette. Picking an app opens the items in it; "Other app…" at the
//! bottom picks any app instead, in a file dialog, or in Windows' own "Open
//! with" dialog there.

use std::path::PathBuf;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    component::{
        command::{Command, CommandItem, CommandState},
        h_flex,
    },
    *,
};
use spud_core::t;
use spud_platform::open_with::App as Program;

use crate::{palette, pane::Pane, theme as ink, workspace::Workspace};

/// The message id of the last row, which picks an app the system doesn't list.
pub const OTHER: &str = "open-with-other";

/// What a row of the picker stands for.
#[derive(Clone, Debug, PartialEq)]
pub enum Choice {
    App(Program),
    Other,
}

/// An open picker.
pub struct Picker {
    state: Entity<CommandState>,
    /// The pane the items are in, whose note says when an app fails to start.
    pub pane: Entity<Pane>,
    /// The items to open.
    pub paths: Vec<PathBuf>,
    /// The apps that can open them; `None` while they're being looked up.
    apps: Option<Vec<Program>>,
    query: String,
    /// The rows as last listed, so a picked row maps back to its choice.
    shown: Vec<Choice>,
    _focus_out: Subscription,
    _look: Task<()>,
}

impl Picker {
    /// Opens a picker, focused, for opening `paths` from `pane`; it closes
    /// itself when focus moves elsewhere, such as on a click. The apps are
    /// looked up off the UI thread.
    pub fn open(
        pane: Entity<Pane>,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Self {
        let state = cx.new(|cx| CommandState::new(window, cx));
        let field = state.focus_handle(cx);
        field.focus(window, cx);
        let focus_out =
            Workspace::close_on_focus_out(&field, Workspace::close_open_with, window, cx);
        let found = crate::opener::apps(paths.clone(), cx);
        let look = cx.spawn(async move |this, cx| {
            let apps = found.await;
            this.update(cx, |this, cx| {
                if let Some(picker) = &mut this.open_with {
                    picker.apps = Some(apps);
                    cx.notify();
                }
            })
            .ok();
        });
        Self {
            state,
            pane,
            paths,
            apps: None,
            query: String::new(),
            shown: Vec::new(),
            _focus_out: focus_out,
            _look: look,
        }
    }

    /// The choice in `row`, or in the highlighted row with `None`.
    pub fn picked(&self, row: Option<usize>, cx: &App) -> Option<Choice> {
        let row = row.or_else(|| Some(self.state.read(cx).selected_index()?.row))?;
        self.shown.get(row).cloned()
    }

    /// The picker, listing the apps matching what's typed, best first, then
    /// "Other app…"; while the apps are being looked up, a line saying so.
    pub fn render(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> impl IntoElement + use<> {
        let tones = ink::tones(cx);
        self.shown = (self.apps.iter().flat_map(|apps| ranked(apps, &self.query)))
            .map(Choice::App)
            .chain(
                (self.apps.is_some() && palette::score(&self.query, &t!(OTHER)).is_some())
                    .then_some(Choice::Other),
            )
            .collect();
        let items = self.shown.iter().enumerate().map(|(i, choice)| {
            let (name, default) = match choice {
                Choice::App(app) => (app.name.clone(), app.default),
                Choice::Other => (t!(OTHER), false),
            };
            let label = if default {
                format!("{name} {}", t!("open-with-default"))
            } else {
                name.clone()
            };
            CommandItem::new().label(name.clone()).child(move |_, _| {
                h_flex()
                    .id(("app", i))
                    .aria_label(label.clone())
                    .w_full()
                    .gap(ink::scaled(12.))
                    .child(div().flex_1().min_w_0().truncate().child(name.clone()))
                    .when(default, |row| {
                        row.child(
                            div()
                                .flex_none()
                                .text_color(rgb(tones.quiet))
                                .child(t!("open-with-default")),
                        )
                    })
                    .test_support()
            })
        });
        let looking = self.apps.is_none();
        let this = cx.entity().downgrade();
        let (on_query, on_confirm, on_cancel) = (this.clone(), this.clone(), this);
        let origin = self.pane.focus_handle(cx);
        let what = match self.paths.as_slice() {
            [one] => one
                .file_name()
                .map_or_else(|| one.to_string_lossy(), |name| name.to_string_lossy())
                .into_owned(),
            many => t!("pane-items", count = many.len()),
        };
        let placeholder = t!("open-with-search", what = what);
        ink::popup_layer(
            div()
                .id("open-with-picker")
                .aria_label(placeholder.clone())
                .occlude()
                .w(ink::scaled(460.))
                // Narrower than its longest line in a small window; the lines wrap.
                .min_w_0()
                .map(|picker| ink::popup(picker, t!("open-with-title"), cx))
                .child(
                    ink::popup_list(Command::new(&self.state), window, cx)
                        .filterable(false)
                        .placeholder(placeholder)
                        .items(items)
                        .when(looking, |command| {
                            command.empty(move |_, _, _| {
                                div()
                                    .id("open-with-looking")
                                    .aria_label(t!("open-with-looking"))
                                    // In line with the rows' text.
                                    .px(ink::scaled(6.))
                                    .text_color(rgb(tones.faint))
                                    .child(format!("{}…", t!("open-with-looking")))
                                    .test_support()
                            })
                        })
                        .on_query(move |query, _, cx| {
                            let query = query.to_string();
                            on_query
                                .update(cx, |this, cx| {
                                    if let Some(picker) = &mut this.open_with {
                                        picker.query = query;
                                        cx.notify();
                                    }
                                })
                                .ok();
                        })
                        .on_confirm(move |picked, window, cx| {
                            on_confirm
                                .update(cx, |this, cx| {
                                    this.open_in_app(Some(picked.row), window, cx)
                                })
                                .ok();
                        })
                        .on_cancel(move |window, cx| {
                            origin.focus(window, cx);
                            let this = on_cancel.clone();
                            // The picker is mid-update here; it goes once that's over.
                            window.defer(cx, move |_, cx| {
                                this.update(cx, |this, cx| this.close_open_with(cx)).ok();
                            });
                        }),
                )
                .test_support(),
            cx,
        )
    }
}

/// The apps matching `query`, best match first; equal matches stay in their
/// order, which keeps the default first while nothing is typed.
fn ranked(apps: &[Program], query: &str) -> Vec<Program> {
    let mut ranked: Vec<(i32, &Program)> = apps
        .iter()
        .filter_map(|app| Some((palette::score(query, &app.name)?, app)))
        .collect();
    ranked.sort_by_key(|&(score, _)| std::cmp::Reverse(score));
    ranked.into_iter().map(|(_, app)| app.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    // `gpui_kit::*` brings GPUI's `test` macro into scope; plain tests need the built-in one.
    use ::core::prelude::v1::test;

    fn app(name: &str, default: bool) -> Program {
        Program {
            name: name.into(),
            id: format!("/{name}"),
            default,
        }
    }

    fn names(apps: Vec<Program>) -> Vec<String> {
        apps.into_iter().map(|app| app.name).collect()
    }

    #[test]
    fn with_nothing_typed_the_default_stays_first() {
        let apps = [app("TextEdit", true), app("Atom", false), app("Zed", false)];
        assert_eq!(names(ranked(&apps, "")), ["TextEdit", "Atom", "Zed"]);
    }

    #[test]
    fn typing_keeps_only_the_matching_apps_best_first() {
        let apps = [
            app("TextEdit", true),
            app("Xcode", false),
            app("Visual Studio Code", false),
        ];
        assert_eq!(
            names(ranked(&apps, "code")),
            ["Visual Studio Code", "Xcode"]
        );
    }
}
