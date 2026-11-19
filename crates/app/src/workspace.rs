//! The window's root view: spud's own title bar, then two panes side by side
//! above the jobs strip. It owns what spans both panes: moving focus between
//! them, copying and moving from one to the other, undoing the last operation,
//! the command palette, and keeping each pane up to date with changes made
//! from elsewhere.

use std::path::PathBuf;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    component::{ActiveTheme as _, TitleBar, h_flex, v_flex},
    *,
};

use spud_core::transfer::Transfer;

use crate::{
    jobs::{self, JobDone, Jobs, ToggleJobs},
    palette::{self, Palette},
    pane::{self, Changed, Pane},
};

actions!(workspace, [SwitchPane, CopyTo, MoveTo, Undo, OpenPalette]);

pub(crate) const CONTEXT: &str = "Workspace";

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", SwitchPane, Some(CONTEXT)),
        KeyBinding::new("alt-c", CopyTo, Some(pane::LIST)),
        KeyBinding::new("alt-m", MoveTo, Some(pane::LIST)),
        // Text fields bind Ctrl+Z deeper, so typing undoes text, not files.
        KeyBinding::new(secondary!("z"), Undo, Some(CONTEXT)),
        KeyBinding::new(secondary!("shift-p"), OpenPalette, Some(pane::LIST)),
        KeyBinding::new(secondary!("shift-p"), OpenPalette, Some(jobs::CONTEXT)),
    ]);
}

pub struct Workspace {
    pub panes: [Entity<Pane>; 2],
    jobs: Entity<Jobs>,
    pub palette: Option<Palette>,
    /// Names of the commands run from the palette, most recent first.
    recent: Vec<&'static str>,
}

impl Workspace {
    /// Opens a pane on each of `dirs`, left then right, with the left one focused.
    pub fn new(dirs: [PathBuf; 2], window: &mut Window, cx: &mut Context<Self>) -> Self {
        let jobs = cx.new(Jobs::new);
        let panes = dirs.map(|dir| cx.new(|cx| Pane::new(dir, jobs.clone(), window, cx)));
        panes[0].focus_handle(cx).focus(window, cx);
        for pane in &panes {
            cx.subscribe(pane, Self::on_changed).detach();
        }
        cx.subscribe(&jobs, Self::on_job_done).detach();
        let closing = jobs.clone();
        window.on_window_should_close(cx, move |window, cx| {
            closing.update(cx, |jobs, cx| jobs.allow_close(window, cx))
        });
        Self {
            panes,
            jobs,
            palette: None,
            recent: Vec::new(),
        }
    }

    /// Opens the palette over the commands that apply where focus is.
    fn open_palette(&mut self, _: &OpenPalette, window: &mut Window, cx: &mut Context<Self>) {
        let Some(origin) = window.focused(cx) else {
            return;
        };
        let entries = if self.jobs.focus_handle(cx).is_focused(window) {
            palette::JOBS
        } else {
            palette::LIST
        };
        self.palette = Some(Palette::open(entries, origin, window, cx));
        cx.notify();
    }

    /// Closes the palette and runs the command in its `row` where focus was.
    pub fn run_command(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(palette) = self.palette.take() else {
            return;
        };
        let Some((name, action)) = palette.picked(row) else {
            return;
        };
        self.recent.retain(|r| *r != name);
        self.recent.insert(0, name);
        palette.origin.focus(window, cx);
        let action = action.boxed_clone();
        // Dispatched once focus is back, so the action starts where focus was.
        window.defer(cx, move |window, cx| window.dispatch_action(action, cx));
        cx.notify();
    }

    /// Closes the palette, leaving focus where it is.
    pub fn close_palette(&mut self, cx: &mut Context<Self>) {
        if self.palette.take().is_some() {
            cx.notify();
        }
    }

    /// Reloads the pane `from` didn't change if it shows one of the changed
    /// folders or a folder they're in.
    fn on_changed(&mut self, from: Entity<Pane>, Changed(dirs): &Changed, cx: &mut Context<Self>) {
        for pane in self.panes.iter().filter(|p| **p != from) {
            self.reload_if_shown(pane, dirs, cx);
        }
    }

    /// Unmarks what a job finished in the pane it came from, then reloads
    /// the panes that show folders it changed.
    fn on_job_done(&mut self, _: Entity<Jobs>, done: &JobDone, cx: &mut Context<Self>) {
        if let Some(origin) = done.origin.upgrade() {
            origin.update(cx, |pane, cx| {
                pane.unmark(&done.finished, cx);
                if let Some(message) = &done.message {
                    pane.set_note(message.clone(), cx);
                }
            });
        }
        for pane in &self.panes {
            self.reload_if_shown(pane, &done.changed, cx);
        }
    }

    fn reload_if_shown(&self, pane: &Entity<Pane>, dirs: &[PathBuf], cx: &mut Context<Self>) {
        let shown = pane.read(cx).dir();
        if dirs.iter().any(|d| d.starts_with(shown)) {
            pane.update(cx, Pane::reload);
        }
    }

    /// The focused pane and the other one.
    fn active_and_other(&self, window: &Window, cx: &App) -> (&Entity<Pane>, &Entity<Pane>) {
        let [left, right] = &self.panes;
        if left.focus_handle(cx).contains_focused(window, cx) {
            (left, right)
        } else {
            (right, left)
        }
    }

    fn transfer(&mut self, how: Transfer, window: &mut Window, cx: &mut Context<Self>) {
        let (active, other) = self.active_and_other(window, cx);
        let to = other.read(cx).dir().to_path_buf();
        active.update(cx, |pane, cx| pane.open_transfer(how, &to, window, cx));
    }

    fn copy_to(&mut self, _: &CopyTo, window: &mut Window, cx: &mut Context<Self>) {
        self.transfer(Transfer::Copy, window, cx);
    }

    fn move_to(&mut self, _: &MoveTo, window: &mut Window, cx: &mut Context<Self>) {
        self.transfer(Transfer::Move, window, cx);
    }

    fn switch_pane(&mut self, _: &SwitchPane, window: &mut Window, cx: &mut Context<Self>) {
        let (_, other) = self.active_and_other(window, cx);
        other.focus_handle(cx).focus(window, cx);
    }

    fn toggle_jobs(&mut self, _: &ToggleJobs, window: &mut Window, cx: &mut Context<Self>) {
        self.jobs.update(cx, |jobs, cx| jobs.toggle(window, cx));
    }

    /// Undoes the last file operation, saying how it went in the focused pane.
    fn undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        let (active, _) = self.active_and_other(window, cx);
        let active = active.clone();
        let origin = active.downgrade();
        if let Some(message) = self.jobs.update(cx, |jobs, cx| jobs.undo(origin, cx)) {
            active.update(cx, |pane, cx| pane.set_note(message, cx));
        }
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let recent = &self.recent;
        let palette = self
            .palette
            .as_mut()
            .map(|palette| palette.render(recent, window, cx));
        // Linux keeps the system frame where it couldn't get client decorations
        // (X11 without a compositor, or a compositor that insists on its own).
        let own_bar = !cfg!(target_os = "linux")
            || matches!(window.window_decorations(), Decorations::Client { .. });
        let jobs = self.jobs.clone();
        let theme = cx.theme();
        v_flex()
            .key_context(CONTEXT)
            .on_action(cx.listener(Self::switch_pane))
            .on_action(cx.listener(Self::copy_to))
            .on_action(cx.listener(Self::move_to))
            .on_action(cx.listener(Self::toggle_jobs))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::open_palette))
            .relative()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .when(own_bar, |this| {
                this.child(
                    TitleBar::new()
                        .h(px(28.))
                        .bg(theme.title_bar)
                        .child(
                            div()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child("spud.fm"),
                        )
                        // Its close button (drawn on Linux only) would remove the
                        // window outright; this asks first while jobs run, as the
                        // system's close does.
                        .on_close_window(move |_, window, cx| {
                            if jobs.update(cx, |jobs, cx| jobs.allow_close(window, cx)) {
                                window.remove_window();
                            }
                        }),
                )
            })
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .child(self.panes[0].clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .border_l_1()
                            .border_color(theme.border)
                            .child(self.panes[1].clone()),
                    ),
            )
            .child(self.jobs.clone())
            .children(palette)
    }
}
