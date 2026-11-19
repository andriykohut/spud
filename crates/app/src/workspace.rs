//! The window's root view: spud's own title bar, then two panes side by side
//! above the jobs strip, or the viewer over the whole window. It owns what
//! spans both panes: moving focus between them, copying and moving from one
//! to the other, the clipboard, undoing the last operation, the command
//! palette, and keeping each pane up to date with changes made from elsewhere.

use std::path::PathBuf;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    component::{ActiveTheme as _, TitleBar, h_flex, v_flex},
    *,
};

use spud_core::transfer::Transfer;

use crate::theme as ink;
use crate::{
    clipboard,
    jobs::{self, JobDone, Jobs, ToggleJobs},
    palette::{self, Palette},
    pane::{self, Changed, Pane},
    viewer::{CloseViewer, Viewer},
};

actions!(
    workspace,
    [
        SwitchPane,
        CopyTo,
        MoveTo,
        Undo,
        OpenPalette,
        CopyFiles,
        CutFiles,
        PasteFiles,
        MoveHere,
        CopyPaths,
        QuickView
    ]
);

pub(crate) const CONTEXT: &str = "Workspace";
/// The key that copies full paths: Finder's on a Mac.
pub(crate) const COPY_PATHS: &str = if cfg!(target_os = "macos") {
    "cmd-alt-c"
} else {
    "ctrl-shift-c"
};
/// How notes name the paste key.
const PASTE: &str = if cfg!(target_os = "macos") {
    "⌘V"
} else {
    "Ctrl+V"
};

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", SwitchPane, Some(CONTEXT)),
        KeyBinding::new("alt-c", CopyTo, Some(pane::LIST)),
        KeyBinding::new("alt-m", MoveTo, Some(pane::LIST)),
        // Text fields bind Ctrl+Z deeper, so typing undoes text, not files.
        KeyBinding::new(secondary!("z"), Undo, Some(CONTEXT)),
        KeyBinding::new(secondary!("shift-p"), OpenPalette, Some(pane::LIST)),
        KeyBinding::new(secondary!("shift-p"), OpenPalette, Some(jobs::CONTEXT)),
        // Text fields bind these deeper, so in a field they copy and paste text.
        KeyBinding::new(secondary!("c"), CopyFiles, Some(pane::LIST)),
        KeyBinding::new(secondary!("x"), CutFiles, Some(pane::LIST)),
        KeyBinding::new(secondary!("v"), PasteFiles, Some(pane::LIST)),
        KeyBinding::new(COPY_PATHS, CopyPaths, Some(pane::LIST)),
        KeyBinding::new("space", QuickView, Some(pane::LIST)),
    ]);
    // Finder's key for moving what was copied.
    if cfg!(target_os = "macos") {
        cx.bind_keys([KeyBinding::new("cmd-alt-v", MoveHere, Some(pane::LIST))]);
    }
}

/// Files spud put on the clipboard.
struct Put {
    items: Vec<PathBuf>,
    /// How the clipboard lists them: on macOS and Linux with links resolved.
    listed: Vec<PathBuf>,
    cut: bool,
}

pub struct Workspace {
    pub panes: [Entity<Pane>; 2],
    jobs: Entity<Jobs>,
    pub palette: Option<Palette>,
    /// Names of the commands run from the palette, most recent first.
    recent: Vec<&'static str>,
    /// What spud last put on the clipboard, until it's moved or the
    /// clipboard holds something else; cut items show dimmed.
    put: Option<Put>,
    /// The open viewer and the pane it was opened from.
    viewer: Option<(Entity<Viewer>, Entity<Pane>)>,
}

impl Workspace {
    /// Opens a pane on each of `dirs`, left then right, with the left one focused.
    pub fn new(dirs: [PathBuf; 2], window: &mut Window, cx: &mut Context<Self>) -> Self {
        let jobs = cx.new(Jobs::new);
        let panes = dirs.map(|dir| cx.new(|cx| Pane::new(dir, jobs.clone(), window, cx)));
        panes[0].focus_handle(cx).focus(window, cx);
        let list = panes[0].focus_handle(cx);
        jobs.update(cx, |jobs, _| jobs.hint_keys_of(list));
        for pane in &panes {
            cx.subscribe(pane, Self::on_changed).detach();
        }
        cx.subscribe(&jobs, Self::on_job_done).detach();
        let closing = jobs.clone();
        window.on_window_should_close(cx, move |window, cx| {
            closing.update(cx, |jobs, cx| jobs.allow_close(window, cx))
        });
        // shortcut: text copied inside spud, in a name field, leaves cut rows dimmed until
        // the window is next activated or something is pasted; poll the clipboard if it matters.
        cx.observe_window_activation(window, |this, window, cx| {
            // Back from another app, which may have changed the clipboard.
            if window.is_window_active()
                && let Some(put) = &this.put
                && clipboard::files().is_none_or(|(listed, _)| listed != put.listed)
            {
                this.set_put(None, cx);
            }
        })
        .detach();
        Self {
            panes,
            jobs,
            palette: None,
            recent: Vec::new(),
            put: None,
            viewer: None,
        }
    }

    /// Opens the viewer on the focused pane's cursor item, unless Space is
    /// part of a name being typed there.
    fn quick_view(&mut self, _: &QuickView, window: &mut Window, cx: &mut Context<Self>) {
        let active = self.active_and_other(window, cx).0.clone();
        let Some((items, ix)) = active.read(cx).viewable(cx) else {
            cx.propagate();
            return;
        };
        let viewer = cx.new(|cx| Viewer::new(items, ix, window, cx));
        self.viewer = Some((viewer, active));
        cx.notify();
    }

    /// Back to the pane the viewer was opened from, with the cursor on the item it showed last.
    fn close_viewer(&mut self, _: &CloseViewer, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((viewer, pane)) = self.viewer.take() {
            let shown = viewer.read(cx).path().to_path_buf();
            pane.update(cx, |pane, cx| pane.put_cursor_on(&shown, cx));
            pane.focus_handle(cx).focus(window, cx);
        }
        cx.notify();
    }

    /// Remembers `put` as what spud has on the clipboard, dimming its items
    /// in both panes when they were cut and undimming what was cut before.
    fn set_put(&mut self, put: Option<Put>, cx: &mut Context<Self>) {
        let cut = put.as_ref().filter(|p| p.cut).map_or(&[][..], |p| &p.items);
        for pane in &self.panes {
            pane.update(cx, |pane, cx| pane.set_cut(cut, cx));
        }
        self.put = put;
    }

    fn copy_files(&mut self, _: &CopyFiles, window: &mut Window, cx: &mut Context<Self>) {
        self.put_files(false, window, cx);
    }

    fn cut_files(&mut self, _: &CutFiles, window: &mut Window, cx: &mut Context<Self>) {
        self.put_files(true, window, cx);
    }

    /// Puts the focused pane's targets on the clipboard to be copied, or
    /// moved when `cut`, and says so in that pane.
    fn put_files(&mut self, cut: bool, window: &mut Window, cx: &mut Context<Self>) {
        let active = self.active_and_other(window, cx).0.clone();
        let paths = active.read(cx).targets(cx);
        if paths.is_empty() {
            return;
        }
        let what = pane::what(&paths);
        let them = if paths.len() == 1 { "it" } else { "them" };
        let put = clipboard::put_files(&paths, cut).map(|()| Put {
            listed: clipboard::files()
                .map(|(listed, _)| listed)
                .unwrap_or_default(),
            items: paths,
            cut,
        });
        let note = match &put {
            Err(e) => format!("Couldn't use the clipboard: {e}"),
            Ok(_) if cut => format!("Cut {what} · {PASTE} in another folder moves {them}"),
            Ok(_) => format!("Copied {what}"),
        };
        self.set_put(put.ok(), cx);
        active.update(cx, |pane, cx| pane.set_note(note, cx));
    }

    fn paste(&mut self, _: &PasteFiles, window: &mut Window, cx: &mut Context<Self>) {
        self.paste_files(None, window, cx);
    }

    fn move_here(&mut self, _: &MoveHere, window: &mut Window, cx: &mut Context<Self>) {
        self.paste_files(Some(Transfer::Move), window, cx);
    }

    /// Pastes the clipboard's files into the focused pane's folder: moves
    /// them when `how` says so or they were cut, copies them otherwise.
    fn paste_files(&mut self, how: Option<Transfer>, window: &mut Window, cx: &mut Context<Self>) {
        let active = self.active_and_other(window, cx).0.clone();
        let Some((listed, cut)) = clipboard::files() else {
            active.update(cx, |pane, cx| {
                pane.set_note("Nothing to paste: the clipboard holds no files".into(), cx);
            });
            self.set_put(None, cx);
            return;
        };
        // While the clipboard still lists what spud put there, spud pastes its own items,
        // links and all.
        let ours = self.put.as_ref().filter(|p| p.listed == listed);
        let moving = how == Some(Transfer::Move) || cut || ours.is_some_and(|p| p.cut);
        let copying_ours = ours.is_some() && !moving;
        let sources = ours.map_or(listed, |p| p.items.clone());
        let how = if moving {
            Transfer::Move
        } else {
            Transfer::Copy
        };
        active.update(cx, |pane, cx| pane.paste(how, sources, cx));
        // Moved items aren't there to paste again, so the clipboard lets them go, as in Explorer.
        if moving {
            clipboard::clear();
        }
        if !copying_ours {
            self.set_put(None, cx);
        }
    }

    /// Puts the full paths of the focused pane's targets on the clipboard as
    /// text, one per line.
    fn copy_paths(&mut self, _: &CopyPaths, window: &mut Window, cx: &mut Context<Self>) {
        let active = self.active_and_other(window, cx).0.clone();
        let paths = active.read(cx).targets(cx);
        if paths.is_empty() {
            return;
        }
        let line = if cfg!(windows) { "\r\n" } else { "\n" };
        let text: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
        let note = match clipboard::put_text(&text.join(line)) {
            Err(e) => format!("Couldn't use the clipboard: {e}"),
            Ok(()) => {
                self.set_put(None, cx);
                match paths.len() {
                    1 => format!("Copied the path of {}", pane::what(&paths)),
                    count => format!("Copied {count} paths"),
                }
            }
        };
        active.update(cx, |pane, cx| pane.set_note(note, cx));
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
            .on_action(cx.listener(Self::copy_files))
            .on_action(cx.listener(Self::cut_files))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::move_here))
            .on_action(cx.listener(Self::copy_paths))
            .on_action(cx.listener(Self::quick_view))
            .on_action(cx.listener(Self::close_viewer))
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
                                .text_size(px(11.))
                                .text_color(rgb(ink::FAINT))
                                .child("SPUD.FM"),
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
            .map(|this| match &self.viewer {
                Some((viewer, _)) => {
                    this.child(div().flex_1().min_h_0().px(px(6.)).child(viewer.clone()))
                }
                None => this
                    .child(
                        h_flex()
                            .flex_1()
                            .min_h_0()
                            .px(px(6.))
                            .gap(px(1.))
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
                                    .child(self.panes[1].clone()),
                            ),
                    )
                    .child(self.jobs.clone()),
            })
            .children(palette)
    }
}
