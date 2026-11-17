//! The window's root view: two panes side by side. It owns what spans both
//! panes: moving focus between them, copying and moving from one to the
//! other, and keeping one up to date with changes made from the other.

use std::path::PathBuf;

use gpui_kit::{
    component::{ActiveTheme as _, h_flex},
    *,
};

use spud_core::transfer::Transfer;

use crate::pane::{self, Changed, Pane};

actions!(workspace, [SwitchPane, CopyTo, MoveTo]);

const CONTEXT: &str = "Workspace";

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", SwitchPane, Some(CONTEXT)),
        KeyBinding::new("alt-c", CopyTo, Some(pane::LIST)),
        KeyBinding::new("alt-m", MoveTo, Some(pane::LIST)),
    ]);
}

pub struct Workspace {
    pub panes: [Entity<Pane>; 2],
}

impl Workspace {
    /// Opens a pane on each of `dirs`, left then right, with the left one focused.
    pub fn new(dirs: [PathBuf; 2], window: &mut Window, cx: &mut Context<Self>) -> Self {
        let panes = dirs.map(|dir| cx.new(|cx| Pane::new(dir, window, cx)));
        panes[0].focus_handle(cx).focus(window, cx);
        for pane in &panes {
            cx.subscribe(pane, Self::on_changed).detach();
        }
        Self { panes }
    }

    /// Reloads the pane `from` didn't change if it shows one of the changed
    /// folders or a folder they're in.
    fn on_changed(&mut self, from: Entity<Pane>, Changed(dirs): &Changed, cx: &mut Context<Self>) {
        for pane in self.panes.iter().filter(|p| **p != from) {
            let shown = pane.read(cx).dir();
            if dirs.iter().any(|d| d.starts_with(shown)) {
                pane.update(cx, Pane::reload);
            }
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
}

impl Render for Workspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        h_flex()
            .key_context(CONTEXT)
            .on_action(cx.listener(Self::switch_pane))
            .on_action(cx.listener(Self::copy_to))
            .on_action(cx.listener(Self::move_to))
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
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
            )
    }
}
