//! The window's root view: spud's own title bar, then two panes side by side
//! above the jobs strip, or the viewer or the compare view over the whole window. It owns what
//! spans both panes: moving focus between them, copying and moving from one
//! to the other, the clipboard, undoing the last operation, the command
//! palette, the bookmark picker, the drive picker, the finder and the text search, keeping each pane
//! up to date with changes made from elsewhere, and remembering how the window was left for
//! the next launch.

use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    component::{ActiveTheme as _, TitleBar, h_flex, v_flex},
    *,
};

use spud_core::{
    archive,
    drives::{Details, Kind, Volume},
    i18n::error_text,
    settings::{MENU_BAR, SHOW_HIDDEN, TABS},
    state::{Place, Start, State},
    t,
    transfer::Transfer,
};

use crate::theme as ink;
use crate::{
    bookmarks::{self, Picker},
    clipboard,
    compare::{CloseCompare, Compare},
    drives,
    finder::{self, Finder},
    fonts,
    jobs::{self, JobDone, Jobs, ToggleJobs},
    key_menu, keys, menu,
    menu_bar::MenuBar,
    open_with,
    palette::{self, Palette},
    pane::{self, Changed, Moved, Pane, Then},
    rename_list::{self, RenameList},
    settings::Store,
    settings_screen::{Closed, OpenSettings, OpenSettingsFile, PickFont, SettingsScreen, ShowKeys},
    text_search::{self, Searcher},
    update::{self, CheckForUpdates, Updates},
    viewer::{CloseViewer, Viewer, file_name},
};

actions!(
    workspace,
    [
        SwitchPane,
        LeftPane,
        RightPane,
        CopyTo,
        MoveTo,
        Extract,
        Pack,
        Undo,
        OpenPalette,
        CopyFiles,
        CutFiles,
        PasteFiles,
        MoveHere,
        CopyPaths,
        OpenWith,
        QuickView,
        CompareFiles,
        GoToABookmark,
        GoToADrive,
        FindAFile,
        SearchInsideFiles,
        Quit
    ]
);

pub(crate) const CONTEXT: &str = "Workspace";
/// The key that copies full paths: Finder's on a Mac.
pub(crate) const COPY_PATHS: &str = if cfg!(target_os = "macos") {
    "cmd-alt-c"
} else {
    "ctrl-shift-c"
};
/// How often, at most, what spud remembers is written while things change.
const SAVE_EVERY: Duration = Duration::from_secs(1);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", SwitchPane, Some(CONTEXT)),
        KeyBinding::new("alt-c", CopyTo, Some(pane::LIST)),
        KeyBinding::new("alt-m", MoveTo, Some(pane::LIST)),
        KeyBinding::new("alt-x", Extract, Some(pane::LIST)),
        KeyBinding::new("alt-p", Pack, Some(pane::LIST)),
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
        KeyBinding::new(
            secondary!("enter"),
            bookmarks::GoInNewTab,
            Some(bookmarks::CONTEXT),
        ),
        KeyBinding::new(
            secondary!("enter"),
            drives::GoInNewTab,
            Some(drives::CONTEXT),
        ),
        KeyBinding::new(secondary!("e"), drives::Eject, Some(drives::CONTEXT)),
        KeyBinding::new(
            secondary!("enter"),
            finder::ShowInPane,
            Some(finder::CONTEXT),
        ),
        KeyBinding::new(secondary!("i"), finder::AllFiles, Some(finder::CONTEXT)),
        KeyBinding::new(secondary!(","), OpenSettings, Some(pane::LIST)),
        KeyBinding::new(secondary!(","), OpenSettings, Some(jobs::CONTEXT)),
        KeyBinding::new("f1", ShowKeys, Some(CONTEXT)),
        // ? needs no fn key on a Mac, unlike F1; bound last, the palette and the footer show it.
        KeyBinding::new("?", ShowKeys, Some(pane::LIST)),
    ]);
    text_search::bind_keys(cx);
    // Finder's key for moving what was copied.
    if cfg!(target_os = "macos") {
        cx.bind_keys([KeyBinding::new("cmd-alt-v", MoveHere, Some(pane::LIST))]);
    }
    // Windows closes a window on Alt+F4 by itself.
    if cfg!(target_os = "macos") {
        cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
    } else if cfg!(target_os = "linux") {
        cx.bind_keys([KeyBinding::new("ctrl-q", Quit, None)]);
    }
}

/// Files spud put on the clipboard.
struct Put {
    items: Vec<PathBuf>,
    /// How the clipboard lists them: on macOS and Linux with links resolved;
    /// empty for items inside an archive, which spud empties the clipboard for.
    listed: Vec<PathBuf>,
    cut: bool,
}

/// An eject under way.
struct Ejecting {
    /// The roots of the device's volumes, and their names for the note.
    roots: Vec<PathBuf>,
    names: String,
    /// Whether it's a disk, not a share.
    disk: bool,
    /// Where each pane's tabs were before they moved off the device.
    moved: [Vec<Moved>; 2],
    /// The pane its note goes to.
    pane: Entity<Pane>,
    _task: Task<()>,
}

pub struct Workspace {
    pub panes: [Entity<Pane>; 2],
    jobs: Entity<Jobs>,
    pub palette: Option<Palette>,
    pub picker: Option<Picker>,
    pub drives: Option<drives::Picker>,
    ejects: Vec<Ejecting>,
    /// Mounts the picked drive, then goes to it.
    _mounting: Task<()>,
    pub finder: Option<Finder>,
    pub searcher: Option<Searcher>,
    /// The last text search closed.
    kept_searcher: Option<Searcher>,
    pub fonts: Option<fonts::Picker>,
    pub open_with: Option<open_with::Picker>,
    /// The commands run from the palette, by their message ids, most recent first.
    recent: Vec<&'static str>,
    /// What spud last put on the clipboard, until it's moved or the
    /// clipboard holds something else; cut items show dimmed.
    put: Option<Put>,
    /// The open viewer and the pane it was opened from.
    pub(crate) viewer: Option<(Entity<Viewer>, Entity<Pane>)>,
    /// The open compare view and the pane it was opened from.
    compare: Option<(Entity<Compare>, Entity<Pane>)>,
    /// The open rename list and the pane whose items it names.
    rename_list: Option<(Entity<RenameList>, Entity<Pane>)>,
    /// The open settings screen and where the focus was before it opened.
    pub(crate) settings: Option<(Entity<SettingsScreen>, FocusHandle)>,
    /// Where what spud remembers between launches goes; `None` when the OS
    /// has no place for it.
    state_file: Option<PathBuf>,
    /// The pane that last had the focus: 0 left, 1 right.
    focused: usize,
    /// Every tab's place in both panes, the places each pane still needs
    /// passwords for (see [`Pane::password_places`]), and the sources of the
    /// extractions in the jobs drawer, when they last changed: to tell which
    /// archives they left (see [`archive::keep_passwords_for`]).
    places: Vec<PathBuf>,
    /// The releases the footer's update notice tells of.
    updates: Entity<Updates>,
    /// Whether a check for updates the palette asked for still runs.
    checking: bool,
    /// Whether a write of what spud remembers is waiting to happen.
    saving: bool,
    /// What the panes were last told is wrong with the settings file.
    told: Option<String>,
    /// The key popup while it shows: its title and rows.
    key_menu: Option<(String, Vec<key_menu::Entry>)>,
    /// Waits out [`key_menu::DELAY`] before the popup shows.
    _key_menu_wait: Task<()>,
    /// What the installed menus show; `None` has the next render install them.
    menus: Option<menu::Shown>,
    /// The menu bar the window draws where the OS has none of its own.
    menu_bar: Entity<MenuBar>,
    _save: Task<()>,
}

impl Workspace {
    /// Opens the left and right panes as `start` says, with the focus in
    /// its focused pane. What spud remembers for the next launch is written
    /// to `state_file` as it changes and when the window closes.
    pub fn new(
        start: Start,
        state_file: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let jobs = cx.new(Jobs::new);
        let panes = start
            .panes
            .map(|pane| cx.new(|cx| Pane::new(pane, jobs.clone(), window, cx)));
        let focused = start.focused.min(1);
        panes[focused].focus_handle(cx).focus(window, cx);
        let list = panes[0].focus_handle(cx);
        jobs.update(cx, |jobs, _| jobs.hint_keys_of(list));
        let words_of = panes.iter().map(Entity::downgrade).collect();
        jobs.update(cx, |jobs, cx| jobs.show_words_of(words_of, window, cx));
        let updates = cx.new(|cx| Updates::new(start.hidden_update.as_deref(), cx));
        jobs.update(cx, |jobs, cx| jobs.show_update(updates.clone(), cx));
        // Hiding the notice is remembered with the rest.
        cx.observe_in(&updates, window, |this, _, window, cx| {
            this.save_soon(window, cx)
        })
        .detach();
        for pane in &panes {
            cx.subscribe(pane, Self::on_changed).detach();
            cx.observe_in(pane, window, |this, _, window, cx| {
                this.save_soon(window, cx);
                Self::line_up_tab_rows(&this.panes, cx);
                this.keep_passwords(cx);
            })
            .detach();
        }
        cx.observe(&jobs, |this, _, cx| this.keep_passwords(cx))
            .detach();
        Self::line_up_tab_rows(&panes, cx);
        cx.observe_window_bounds(window, |this, window, cx| this.save_soon(window, cx))
            .detach();
        cx.observe_global_in::<Store>(window, Self::tell_settings_problem)
            .detach();
        // The menus show the keys the settings file gives.
        cx.observe_global::<Store>(|this, cx| {
            this.menus = None;
            cx.notify();
        })
        .detach();
        // A settings file that was already wrong at launch is told of too.
        cx.defer_in(window, Self::tell_settings_problem);
        cx.subscribe(&jobs, Self::on_job_done).detach();
        cx.observe_pending_input(window, Self::keys_waiting)
            .detach();
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            this.update(cx, |this, cx| {
                let close = this.allow_close(window, cx);
                if close {
                    this.save(window, cx);
                }
                close
            })
            .unwrap_or(true)
        });
        // shortcut: text copied inside spud, in a name field, leaves cut rows dimmed until
        // the window is next activated or something is pasted; poll the clipboard if it matters.
        cx.observe_window_activation(window, |this, window, cx| {
            // Back from another app, which may have changed the clipboard.
            if window.is_window_active()
                && let Some(put) = &this.put
                && clipboard::files().unwrap_or_default().0 != put.listed
            {
                this.set_put(None, cx);
            }
        })
        .detach();
        Self {
            panes,
            jobs,
            palette: None,
            picker: None,
            drives: None,
            ejects: Vec::new(),
            _mounting: Task::ready(()),
            finder: None,
            searcher: None,
            kept_searcher: None,
            fonts: None,
            open_with: None,
            recent: Vec::new(),
            put: None,
            viewer: None,
            compare: None,
            rename_list: None,
            settings: None,
            state_file,
            focused,
            places: Vec::new(),
            updates,
            checking: false,
            saving: false,
            told: None,
            key_menu: None,
            _key_menu_wait: Task::ready(()),
            menus: None,
            menu_bar: {
                let this = cx.entity().downgrade();
                cx.new(|_| {
                    MenuBar::new(move |window, cx| this.upgrade()?.read(cx).menu_target(window, cx))
                })
            },
            _save: Task::ready(()),
        }
    }

    /// Shows the key popup a moment after keys start a longer one, or at
    /// once while it already shows; hides it when no keys are waiting.
    fn keys_waiting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.pending_input_keystrokes().is_none() {
            self._key_menu_wait = Task::ready(());
            if self.key_menu.take().is_some() {
                cx.notify();
            }
        } else if self.key_menu.is_some() {
            self.show_key_menu(window, cx);
        } else {
            self._key_menu_wait = cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(key_menu::DELAY).await;
                this.update_in(cx, |this, window, cx| this.show_key_menu(window, cx))
                    .ok();
            });
        }
    }

    /// Shows the key popup for the keys waiting.
    fn show_key_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pending) = window.pending_input_keystrokes().map(<[_]>::to_vec) else {
            return;
        };
        let bindings = window.possible_bindings_for_input(&pending);
        let entries = key_menu::entries(&pending, &bindings);
        if entries.is_empty() {
            return;
        }
        // The keys wait however long the popup shows: GPUI only times out keys
        // also bound on their own and listed before the longer ones, which the
        // vim set never has.
        self.key_menu = Some((key_menu::title(&pending), entries));
        cx.notify();
    }

    /// Says in the focused pane's status line what's wrong with the settings
    /// file, once each time a reload finds something new wrong with it, and
    /// takes that note back once the file is fine again.
    fn tell_settings_problem(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let store = cx.global::<Store>();
        let problem = store
            .broken
            .clone()
            .or_else(|| store.problems.first().cloned());
        if problem == self.told {
            return;
        }
        let told = std::mem::replace(&mut self.told, problem.clone());
        if let Some(problem) = problem {
            let active = self.active_and_other(window, cx).0.clone();
            active.update(cx, |pane, cx| pane.set_note(problem, cx));
        } else if let Some(told) = told {
            for pane in &self.panes {
                pane.update(cx, |pane, cx| pane.take_back_note(&told, cx));
            }
        }
    }

    /// Has both panes draw their tab row while either has more than one tab,
    /// so the two lists start at the same height.
    fn line_up_tab_rows(panes: &[Entity<Pane>; 2], cx: &mut App) {
        let on = panes.iter().any(|p| p.read(cx).tab_count() > 1);
        for pane in panes {
            pane.update(cx, |pane, cx| pane.set_tab_row(on, cx));
        }
    }

    /// Writes what spud remembers in a moment, folding in whatever else
    /// changes meanwhile.
    fn save_soon(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        self.saving = true;
        self._save = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(SAVE_EVERY).await;
            this.update_in(cx, |this, window, cx| this.save(window, cx))
                .ok();
        });
    }

    /// Writes what spud remembers: the window's place, the focused pane,
    /// each pane's tabs, each with its folder, order and cursor item, and
    /// the release whose update notice was hidden.
    fn save(&mut self, window: &Window, cx: &App) {
        self.saving = false;
        let [left, right] = &self.panes;
        if left.focus_handle(cx).contains_focused(window, cx) {
            self.focused = 0;
        } else if right.focus_handle(cx).contains_focused(window, cx) {
            self.focused = 1;
        }
        let Some(file) = &self.state_file else {
            return;
        };
        let (bounds, maximized) = match window.window_bounds() {
            WindowBounds::Windowed(bounds) => (bounds, false),
            WindowBounds::Maximized(bounds) | WindowBounds::Fullscreen(bounds) => (bounds, true),
        };
        let state = State {
            window: Some(Place {
                x: f32::from(bounds.origin.x),
                y: f32::from(bounds.origin.y),
                width: f32::from(bounds.size.width),
                height: f32::from(bounds.size.height),
                maximized,
                display: window
                    .display(cx)
                    .and_then(|d| d.uuid().ok())
                    .map(|uuid| uuid.to_string()),
            }),
            focused: self.focused,
            panes: self
                .panes
                .each_ref()
                .map(|p| Some(p.read(cx).remembered(cx))),
            hidden_update: self.updates.read(cx).hidden().map(|v| v.to_string()),
        };
        // shortcut: a state file that can't be written isn't reported; the next launch
        // starts fresh.
        if let Some(dir) = file.parent() {
            fs::create_dir_all(dir).ok();
        }
        fs::write(file, state.write()).ok();
    }

    /// Asks for the latest release now, whatever the setting, and says in the
    /// focused pane's status line what came of it; opens the release's page
    /// when it's newer than the running spud, even if its notice was hidden.
    /// Does nothing while a check it started still runs.
    fn check_for_updates(
        &mut self,
        _: &CheckForUpdates,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.checking {
            return;
        }
        self.checking = true;
        let active = self.active_and_other(window, cx).0.clone();
        active.update(cx, |pane, cx| {
            pane.set_note(t!("note-checking-updates"), cx)
        });
        let check = self.updates.update(cx, |updates, cx| updates.check(cx));
        cx.spawn(async move |this, cx| {
            let result = check.await;
            this.update(cx, |this, cx| {
                this.checking = false;
                let note = match result {
                    Ok(latest) if latest.version > update::running() => {
                        cx.open_url(&latest.url);
                        t!("note-update-out", version = latest.version.to_string())
                    }
                    Ok(_) => t!(
                        "note-update-latest",
                        version = update::running().to_string()
                    ),
                    Err(reason) => t!("note-update-failed", reason = reason.to_string()),
                };
                active.update(cx, |pane, cx| pane.set_note(note, cx));
            })
            .ok();
        })
        .detach();
    }

    /// Opens the viewer on the focused pane's cursor item, unless Space is
    /// part of a name being typed there. Inside an archive, an item whose
    /// archive needs a password not given yet opens the password bar instead,
    /// and the viewer once it's given.
    fn quick_view(&mut self, _: &QuickView, window: &mut Window, cx: &mut Context<Self>) {
        let active = self.active_and_other(window, cx).0.clone();
        let Some((items, ix)) = active.read(cx).viewable(cx) else {
            cx.propagate();
            return;
        };
        let path = items[ix].clone();
        // `locked` would extract all of an archive inside the archive to look at its top.
        let nested =
            (path.file_name()).is_some_and(|n| archive::Format::of(&n.to_string_lossy()).is_some());
        if active.read(cx).archive().is_none() || nested {
            self.view(items, ix, active, window, cx);
            return;
        }
        let locked = cx
            .background_executor()
            .spawn(async move { archive::locked(&path) });
        cx.spawn_in(window, async move |this, cx| {
            let locked = locked.await;
            this.update_in(cx, |this, window, cx| match locked {
                Ok(Some(archive)) => active.update(cx, |pane, cx| {
                    pane.ask_password(archive, Then::Preview, window, cx);
                }),
                // The viewer tells what's wrong with an archive it can't read.
                _ => this.view(items, ix, active, window, cx),
            })
            .ok();
        })
        .detach();
    }

    /// Opens the viewer on `items[ix]`, from `pane`.
    fn view(
        &mut self,
        items: Vec<PathBuf>,
        ix: usize,
        pane: Entity<Pane>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let viewer = cx.new(|cx| Viewer::new(items, ix, window, cx));
        self.viewer = Some((viewer, pane));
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

    /// Compares the focused pane's two marked files, or else the file under
    /// each pane's cursor, the left one with the right; says what to do in the
    /// focused pane when those aren't two files, or when either is inside an
    /// archive.
    fn compare_files(&mut self, _: &CompareFiles, window: &mut Window, cx: &mut Context<Self>) {
        let active = self.active_and_other(window, cx).0.clone();
        let mut pair = active.read(cx).targets(cx);
        if pair.len() != 2 {
            pair = (self.panes.iter())
                .filter_map(|pane| {
                    let (items, row) = pane.read(cx).viewable(cx)?;
                    items.into_iter().nth(row)
                })
                .collect();
        }
        // An archive file itself is a file like any other.
        let inside = |path: &Path| {
            archive::boundary(path).is_some_and(|(_, inner)| !inner.as_os_str().is_empty())
        };
        match <[PathBuf; 2]>::try_from(pair) {
            Ok([a, b]) if inside(&a) || inside(&b) => active.update(cx, |pane, cx| {
                pane.set_note(t!("note-compare-in-archive"), cx);
            }),
            Ok([a, b]) if a.is_file() && b.is_file() => {
                let compare = cx.new(|cx| Compare::new(a, b, window, cx));
                self.compare = Some((compare, active));
                cx.notify();
            }
            _ => active.update(cx, |pane, cx| {
                pane.set_note(t!("note-compare-pick"), cx);
            }),
        }
    }

    /// Back to the pane the compare view was opened from.
    fn close_compare(&mut self, _: &CloseCompare, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, pane)) = self.compare.take() {
            pane.focus_handle(cx).focus(window, cx);
        }
        cx.notify();
    }

    /// Lists the names of the focused pane's marked items to rename them.
    fn list_names(&mut self, _: &pane::Rename, window: &mut Window, cx: &mut Context<Self>) {
        let pane = self.active_and_other(window, cx).0.clone();
        let paths = pane.read(cx).targets(cx);
        let list = cx.new(|cx| RenameList::new(paths, window, cx));
        cx.subscribe_in(&list, window, |this, _, closed, window, cx| {
            let rename_list::Closed(renames) = closed;
            if let Some((_, pane)) = this.rename_list.take() {
                pane.focus_handle(cx).focus(window, cx);
                if !renames.is_empty() {
                    pane.update(cx, |pane, cx| pane.rename_all(renames.clone(), window, cx));
                }
            }
            cx.notify();
        })
        .detach();
        self.rename_list = Some((list, pane));
        cx.notify();
    }

    /// Opens the settings screen over the whole window.
    fn open_settings(&mut self, _: &OpenSettings, window: &mut Window, cx: &mut Context<Self>) {
        // The Mac's menu offers this from anywhere, the settings screen included.
        if self.settings.is_some() {
            return;
        }
        let came_from = window
            .focused(cx)
            .unwrap_or_else(|| self.panes[self.focused].focus_handle(cx));
        let screen = cx.new(|cx| SettingsScreen::new(window, cx));
        cx.subscribe_in(&screen, window, |this, _, _: &Closed, window, cx| {
            if let Some((_, came_from)) = this.settings.take() {
                came_from.focus(window, cx);
            }
            cx.notify();
        })
        .detach();
        cx.subscribe_in(
            &screen,
            window,
            |this, _, &PickFont(setting), window, cx| {
                if let Some(origin) = window.focused(cx) {
                    this.fonts = Some(fonts::Picker::open(setting, origin, window, cx));
                    cx.notify();
                }
            },
        )
        .detach();
        self.settings = Some((screen, came_from));
        cx.notify();
    }

    /// Closes the font picker, drawing spud in the settings' fonts, and goes
    /// back to the settings screen unless that's closed too.
    pub fn close_fonts(&mut self, cx: &mut Context<Self>) {
        let Some(picker) = self.fonts.take() else {
            return;
        };
        ink::try_font(None, cx);
        if self.settings.is_some() {
            cx.defer(move |cx| {
                let (window, origin) = (picker.window, picker.origin);
                window
                    .update(cx, |_, window, cx| origin.focus(window, cx))
                    .ok();
            });
        }
        cx.notify();
    }

    /// Opens the settings on the Keys page, or turns to it if they're open.
    fn show_keys(&mut self, _: &ShowKeys, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.is_none() {
            self.open_settings(&OpenSettings, window, cx);
        }
        if let Some((screen, _)) = &self.settings {
            screen.update(cx, |screen, cx| screen.show_keys(window, cx));
        }
    }

    /// Opens the settings file in the OS's app for it, making it first if it isn't there.
    fn open_settings_file(
        &mut self,
        _: &OpenSettingsFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match Store::file_made(cx) {
            Ok(file) => cx.open_with_system(&file),
            Err(e) => {
                let active = self.active_and_other(window, cx).0.clone();
                active.update(cx, |pane, cx| {
                    pane.set_note(t!("note-settings-file-failed", error = error_text(&e)), cx)
                });
            }
        }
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
    /// moved when `cut`, and says so in that pane. Items copied inside an
    /// archive, which other apps can't read, empty the clipboard instead and
    /// are kept for spud's own paste, which extracts them; cutting them
    /// leaves the clipboard be and says the archive can't be changed.
    fn put_files(&mut self, cut: bool, window: &mut Window, cx: &mut Context<Self>) {
        let active = self.active_and_other(window, cx).0.clone();
        if cut && active.update(cx, |pane, cx| pane.refuse_in_archive(cx)) {
            return;
        }
        let paths = active.read(cx).targets(cx);
        if paths.is_empty() {
            return;
        }
        let what = pane::what(&paths);
        let count = paths.len();
        let put = if active.read(cx).archive().is_some() {
            clipboard::empty(cx);
            Ok(Put {
                items: paths,
                listed: Vec::new(),
                cut: false,
            })
        } else {
            clipboard::put_files(&paths, cut).map(|()| Put {
                listed: clipboard::files()
                    .map(|(listed, _)| listed)
                    .unwrap_or_default(),
                items: paths,
                cut,
            })
        };
        let note = match &put {
            Err(e) => t!("note-clipboard-failed", error = e.to_string()),
            Ok(_) if cut => match crate::keys::shown(&PasteFiles, cx) {
                Some(paste) => t!("note-cut-key", what = what, paste = paste, count = count),
                None => t!("note-cut", what = what),
            },
            Ok(_) => t!("note-copied", what = what),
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
    /// them when `how` says so or they were cut, copies them otherwise; items
    /// copied inside an archive are extracted (see [`Pane::paste`]) while
    /// nothing has been copied since.
    /// Inside an archive the clipboard is left as it is and the note says
    /// the archive can't be changed.
    fn paste_files(&mut self, how: Option<Transfer>, window: &mut Window, cx: &mut Context<Self>) {
        let active = self.active_and_other(window, cx).0.clone();
        if active.update(cx, |pane, cx| pane.refuse_in_archive(cx)) {
            return;
        }
        let (listed, cut) = clipboard::files().unwrap_or_default();
        // While the clipboard still lists what spud put there, spud pastes its own items,
        // links and all; items copied inside an archive, while nothing was copied since.
        let ours = self
            .put
            .as_ref()
            .filter(|p| p.listed == listed && (!listed.is_empty() || clipboard::holds_nothing(cx)));
        if ours.is_none() && listed.is_empty() {
            active.update(cx, |pane, cx| {
                pane.set_note(t!("note-nothing-to-paste"), cx);
            });
            self.set_put(None, cx);
            return;
        }
        let moving = how == Some(Transfer::Move) || cut || ours.is_some_and(|p| p.cut);
        let copying_ours = ours.is_some() && !moving;
        let sources = ours.map_or(listed, |p| p.items.clone());
        let how = if moving {
            Transfer::Move
        } else {
            Transfer::Copy
        };
        active.update(cx, |pane, cx| pane.paste(how, sources, window, cx));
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
            Err(e) => t!("note-clipboard-failed", error = e.to_string()),
            Ok(()) => {
                self.set_put(None, cx);
                match paths.len() {
                    1 => t!("note-copied-path", what = pane::what(&paths)),
                    count => t!("note-copied-paths", count = count),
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
            palette::JOBS.to_vec()
        } else {
            let tabs = if Store::get(cx).switch(&TABS) {
                palette::TABS
            } else {
                &[]
            };
            let vim = if keys::vim(cx) { palette::VIM } else { &[] };
            palette::LIST
                .iter()
                .chain(tabs)
                .chain(vim)
                .copied()
                .collect()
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

    /// Opens the bookmark picker for the focused pane.
    fn open_bookmarks(&mut self, _: &GoToABookmark, window: &mut Window, cx: &mut Context<Self>) {
        let active = self.active_and_other(window, cx).0.clone();
        let side = if active == self.panes[0] {
            "left"
        } else {
            "right"
        };
        self.picker = Some(Picker::open(active, side, window, cx));
        cx.notify();
    }

    /// Closes the picker and takes its pane to the bookmark in `row`, or in
    /// the highlighted row with `None`; with `new_tab`, in a new tab.
    pub fn go_to_bookmark(
        &mut self,
        row: Option<usize>,
        new_tab: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(bookmark) = self.picker.as_ref().and_then(|p| p.picked(row, cx)) else {
            return;
        };
        let Some(picker) = self.picker.take() else {
            return;
        };
        picker.pane.focus_handle(cx).focus(window, cx);
        picker
            .pane
            .update(cx, |pane, cx| pane.go_to_place(bookmark.path, new_tab, cx));
        cx.notify();
    }

    /// Takes the picker's highlighted bookmark off the list.
    pub fn remove_bookmark(&mut self, cx: &mut Context<Self>) {
        if let Some(bookmark) = self.picker.as_ref().and_then(|p| p.picked(None, cx)) {
            Store::set_bookmark(&bookmark.name, None, cx);
            cx.notify();
        }
    }

    /// Closes the bookmark picker, leaving focus where it is.
    pub fn close_picker(&mut self, cx: &mut Context<Self>) {
        if self.picker.take().is_some() {
            cx.notify();
        }
    }

    /// Opens the Open with picker for what the focused pane's commands act on.
    fn open_with(&mut self, _: &OpenWith, window: &mut Window, cx: &mut Context<Self>) {
        let active = self.active_and_other(window, cx).0.clone();
        let paths = active.read(cx).targets(cx);
        if paths.is_empty() {
            return;
        }
        self.open_with = Some(open_with::Picker::open(active, paths, window, cx));
        cx.notify();
    }

    /// Closes the Open with picker and opens its items in the app in `row`,
    /// or in the highlighted row with `None`, as [`open_in`] does.
    pub fn open_in_app(&mut self, row: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(choice) = self.open_with.as_ref().and_then(|p| p.picked(row, cx)) else {
            return;
        };
        let Some(picker) = self.open_with.take() else {
            return;
        };
        picker.pane.focus_handle(cx).focus(window, cx);
        cx.notify();
        open_in(picker.pane, picker.paths, choice, window, cx);
    }

    /// Closes the Open with picker, leaving focus where it is.
    pub fn close_open_with(&mut self, cx: &mut Context<Self>) {
        if self.open_with.take().is_some() {
            cx.notify();
        }
    }

    /// Opens the drive picker for the focused pane.
    fn open_drives(&mut self, _: &GoToADrive, window: &mut Window, cx: &mut Context<Self>) {
        let active = self.active_and_other(window, cx).0.clone();
        let side = if active == self.panes[0] {
            "left"
        } else {
            "right"
        };
        self.drives = Some(drives::Picker::open(active, side, window, cx));
        cx.notify();
    }

    /// Closes the drive picker and takes its pane to the drive in `row`, or
    /// in the highlighted row with `None`; with `new_tab`, in a new tab. A
    /// drive that isn't mounted is mounted first, and an offline mapped drive
    /// connected. A drive with no disc in it, or one that won't mount or
    /// connect, only gets a note; one being ejected does nothing.
    pub fn go_to_drive(
        &mut self,
        row: Option<usize>,
        new_tab: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((volume, details)) = self.drives.as_ref().and_then(|p| p.picked(row, cx)) else {
            return;
        };
        if self.ejecting().contains(&volume.root) {
            return;
        }
        let Some(picker) = self.drives.take() else {
            return;
        };
        picker.pane.focus_handle(cx).focus(window, cx);
        if !volume.mounted || volume.offline {
            let failed = if volume.offline {
                "note-connect-failed"
            } else {
                "note-mount-failed"
            };
            let names = drives::named(&[(volume.clone(), details)]);
            let mounting = drives::source::mount(&volume, cx);
            let pane = picker.pane;
            self._mounting = cx.spawn(async move |_, cx| {
                let mounted = mounting.await;
                pane.update(cx, |pane, cx| match mounted {
                    Ok(root) => pane.go_to_place(root, new_tab, cx),
                    Err(reason) => {
                        pane.set_note(t!(failed, names = names.as_str(), reason = reason), cx)
                    }
                });
            });
            cx.notify();
            return;
        }
        picker.pane.update(cx, |pane, cx| {
            if details == Some(Details::NoMedia) {
                let title = drives::row(&volume, details.as_ref()).title;
                pane.set_note(t!("note-no-disc", title = title), cx);
            } else {
                pane.go_to_place(volume.root, new_tab, cx);
            }
        });
        cx.notify();
    }

    /// Ejects the highlighted drive's whole device, unless a job is using it.
    /// Every tab showing a folder on it goes home first, and goes back if the
    /// OS refuses. An internal drive, the one the home folder is on, or a mapped
    /// drive that doesn't answer isn't ejected.
    pub fn eject_drive(&mut self, cx: &mut Context<Self>) {
        let Some(picker) = &self.drives else {
            return;
        };
        let Some((volume, details)) = picker.picked(None, cx) else {
            return;
        };
        if self.ejecting().contains(&volume.root) {
            return;
        }
        let pane = picker.pane.clone();
        let group: Vec<(Volume, Option<Details>)> = picker.on_device(&volume);
        let roots: Vec<PathBuf> = group.iter().map(|(v, _)| v.root.clone()).collect();
        let holds_home = std::env::home_dir()
            .is_some_and(|home| roots.iter().any(|root| home.starts_with(root)));
        // Its mapping would only stay, disconnected; elsewhere a dead share can be unmounted.
        let dead_mapping = volume.kind == Kind::Network
            && volume.letter.is_some()
            && details == Some(Details::Unreachable);
        let refusal = if volume.kind == Kind::Internal || holds_home {
            Some("note-cant-eject")
        } else if volume.offline || dead_mapping {
            Some("note-not-connected")
        } else {
            None
        };
        if let Some(why) = refusal {
            let note = t!(why, names = drives::named(&[(volume, details)]));
            pane.update(cx, |pane, cx| pane.set_note(note, cx));
            return;
        }
        let names = drives::named(&group);
        let jobs = self.jobs.read(cx).using(&roots);
        if jobs > 0 {
            let drives = group.len();
            let note = match crate::keys::shown(&ToggleJobs, cx) {
                Some(key) => t!(
                    "note-drive-in-use-key",
                    names = names,
                    drives = drives,
                    jobs = jobs,
                    key = key
                ),
                None => t!(
                    "note-drive-in-use",
                    names = names,
                    drives = drives,
                    jobs = jobs
                ),
            };
            pane.update(cx, |pane, cx| pane.set_note(note, cx));
            return;
        }
        let moved =
            (self.panes.clone()).map(|pane| pane.update(cx, |pane, cx| pane.move_off(&roots, cx)));
        let ejected = drives::source::eject(&volume, cx);
        let task = cx.spawn({
            let roots = roots.clone();
            async move |this, cx| {
                let result = ejected.await;
                this.update(cx, |this, cx| this.ejected(&roots, result, cx))
                    .ok();
            }
        });
        self.ejects.push(Ejecting {
            roots,
            names,
            disk: volume.kind != Kind::Network,
            moved,
            pane,
            _task: task,
        });
        cx.notify();
    }

    /// Takes in how the eject of the device with the volumes at `roots` went:
    /// drops them from the picker and says so, or puts the tabs back and says
    /// why not.
    fn ejected(&mut self, roots: &[PathBuf], result: Result<(), String>, cx: &mut Context<Self>) {
        let Some(ix) = self.ejects.iter().position(|e| e.roots == roots) else {
            return;
        };
        let eject = self.ejects.swap_remove(ix);
        let note = match result {
            Ok(()) => {
                if let Some(picker) = &mut self.drives {
                    picker.forget(roots, cx);
                }
                t!("note-ejected", names = eject.names.as_str())
            }
            Err(reason) => {
                for (pane, moved) in self.panes.clone().into_iter().zip(eject.moved) {
                    pane.update(cx, |pane, cx| pane.move_back(moved, cx));
                }
                t!(
                    "note-eject-failed",
                    names = eject.names.as_str(),
                    reason = reason
                )
            }
        };
        eject.pane.update(cx, |pane, cx| pane.set_note(note, cx));
        cx.notify();
    }

    /// The roots of every volume an eject is under way for.
    pub fn ejecting(&self) -> Vec<PathBuf> {
        self.ejects.iter().flat_map(|e| e.roots.clone()).collect()
    }

    /// Whether an eject of a disk is under way, not only of shares.
    pub fn ejecting_a_disk(&self) -> bool {
        self.ejects.iter().any(|e| e.disk)
    }

    /// Closes the drive picker, leaving focus where it is.
    pub fn close_drives(&mut self, cx: &mut Context<Self>) {
        if self.drives.take().is_some() {
            cx.notify();
        }
    }

    /// Opens the finder over the focused pane's folder.
    fn open_finder(&mut self, _: &FindAFile, window: &mut Window, cx: &mut Context<Self>) {
        let active = self.active_and_other(window, cx).0.clone();
        self.finder = Some(Finder::open(active, window, cx));
        cx.notify();
    }

    /// Closes the finder and acts on the match in `row`, or in the
    /// highlighted row with `None`, in the finder's pane: see
    /// [`Pane::go_to_found`].
    pub fn pick_found(
        &mut self,
        row: Option<usize>,
        show: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(found) = self.finder.as_ref().and_then(|f| f.picked(row, cx)) else {
            return;
        };
        let Some(finder) = self.finder.take() else {
            return;
        };
        finder.pane.focus_handle(cx).focus(window, cx);
        finder.pane.update(cx, |pane, cx| {
            pane.go_to_found(found.path, found.shown, show, cx)
        });
        cx.notify();
    }

    /// Closes the finder, leaving focus where it is; its walk stops.
    pub fn close_finder(&mut self, cx: &mut Context<Self>) {
        if self.finder.take().is_some() {
            cx.notify();
        }
    }

    /// Opens a search inside the files under the focused pane's folder, or the
    /// last one again if it belongs there.
    fn open_searcher(
        &mut self,
        _: &SearchInsideFiles,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let active = self.active_and_other(window, cx).0.clone();
        if active.read(cx).archive().is_some() {
            active.update(cx, |pane, cx| {
                pane.set_note(t!("note-search-in-archive"), cx)
            });
            return;
        }
        let kept = self.kept_searcher.take();
        self.searcher = Some(match kept.filter(|kept| kept.belongs_to(&active, cx)) {
            Some(kept) => {
                kept.focus_text(window, cx);
                kept
            }
            None => Searcher::open(active, window, cx),
        });
        cx.notify();
    }

    /// Closes the text search and puts its pane's cursor on the file of the
    /// line in `row`, or in the highlighted row with `None`.
    pub fn pick_line(&mut self, row: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(searcher) = &mut self.searcher else {
            return;
        };
        let Some(hit) = searcher.pick(row, cx) else {
            return;
        };
        let pane = searcher.pane.clone();
        self.close_searcher(cx);
        pane.focus_handle(cx).focus(window, cx);
        pane.update(cx, |pane, cx| {
            pane.go_to_found(hit.path().to_path_buf(), hit.shown().to_string(), true, cx)
        });
    }

    /// Closes the text search, leaving focus where it is, and keeps it.
    pub fn close_searcher(&mut self, cx: &mut Context<Self>) {
        if let Some(mut searcher) = self.searcher.take() {
            searcher.stop();
            self.kept_searcher = Some(searcher);
            cx.notify();
        }
    }

    /// Closes the text search if the focus has left it.
    pub fn close_left_searcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if (self.searcher.as_ref()).is_some_and(|searcher| !searcher.focused(window, cx)) {
            self.close_searcher(cx);
        }
    }

    /// Calls `close` once focus leaves the overlay whose query field is
    /// `field` for somewhere outside it. It stays open while the window is in
    /// the back.
    pub fn close_on_focus_out(
        field: &FocusHandle,
        close: fn(&mut Self, &mut Context<Self>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Subscription {
        let stay_or_close = {
            let field = field.clone();
            move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                // A press on a row focuses the list holding the field; focus goes
                // back to the field and the overlay stays, so the press lands as a click.
                // A window going to the back leaves focus where it is, on the field.
                if field.within_focused(window, cx) {
                    field.focus(window, cx);
                } else {
                    close(this, cx);
                }
            }
        };
        let left = cx.on_focus_out(field, window, {
            let stay_or_close = stay_or_close.clone();
            move |this, _, window, cx| stay_or_close(this, window, cx)
        });
        // A click that brings the window back can move focus before a frame is drawn, which
        // isn't a focus-out.
        let back = cx.observe_window_activation(window, move |_, window, cx| {
            cx.on_next_frame(window, stay_or_close.clone());
        });
        Subscription::join(left, back)
    }

    /// Reloads the pane `from` didn't change if it shows one of the changed
    /// folders or a folder they're in.
    fn on_changed(&mut self, from: Entity<Pane>, Changed(dirs): &Changed, cx: &mut Context<Self>) {
        for pane in self.panes.iter().filter(|p| **p != from) {
            self.reload_if_shown(pane, dirs, cx);
        }
    }

    /// Forgets the passwords of the archives that nothing needs any more. A
    /// password is kept while some tab is inside its archive, a password bar
    /// asks on the way to a place inside it, an extraction waits on its
    /// password checks or bar, or a job in the drawer reads it (queued,
    /// running, or finished with conflicts left).
    fn keep_passwords(&mut self, cx: &App) {
        let places: Vec<PathBuf> = (self.panes.iter())
            .flat_map(|pane| {
                let pane = pane.read(cx);
                let asking: Vec<PathBuf> = pane.password_places().cloned().collect();
                pane.remembered(cx)
                    .tabs
                    .into_iter()
                    .map(|tab| tab.dir)
                    .chain(asking)
            })
            .chain(self.jobs.read(cx).reading())
            .collect();
        archive::keep_passwords_for(&self.places, &places);
        self.places = places;
    }

    /// Unmarks what a job finished in the pane it came from, then reloads
    /// the panes that show folders it changed.
    fn on_job_done(&mut self, _: Entity<Jobs>, done: &JobDone, cx: &mut Context<Self>) {
        if let Some(origin) = done.origin.pane.upgrade() {
            origin.update(cx, |pane, cx| {
                pane.unmark(&done.finished, done.origin.tab, cx);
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

    /// Where a command picked from the menu bar runs: where focus is, unless
    /// that closes as the menu takes focus. From an overlay it runs in the
    /// pane the overlay is for, or for the palette where the palette opened;
    /// from a pane's name field or prompt, in that pane.
    fn menu_target(&self, window: &Window, cx: &App) -> Option<FocusHandle> {
        if let Some(palette) = &self.palette {
            return Some(palette.origin.clone());
        }
        let overlay = (self.finder.as_ref().map(|f| &f.pane))
            .or(self.searcher.as_ref().map(|s| &s.pane))
            .or(self.picker.as_ref().map(|p| &p.pane))
            .or(self.drives.as_ref().map(|p| &p.pane))
            .or(self.open_with.as_ref().map(|p| &p.pane));
        let pane = overlay.or_else(|| {
            (self.panes.iter()).find(|p| p.focus_handle(cx).contains_focused(window, cx))
        });
        pane.map(|p| p.focus_handle(cx))
            .or_else(|| window.focused(cx))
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

    /// Opens the focused pane's bar for copying, moving or extracting its
    /// targets to the other pane, or packing them into an archive there; a
    /// copy inside an archive extracts. When the other pane is inside an
    /// archive, or the focused one is and it's a move, the focused pane's note
    /// says that archive can't be changed instead.
    fn transfer(&mut self, how: Transfer, window: &mut Window, cx: &mut Context<Self>) {
        let (active, other) = self.active_and_other(window, cx);
        let (active, other) = (active.clone(), other.read(cx));
        let to = other.dir().to_path_buf();
        let into_archive = other.archive().map(archive::read_only);
        active.update(cx, |pane, cx| {
            if matches!(how, Transfer::Move | Transfer::Pack) && pane.refuse_in_archive(cx) {
                return;
            }
            let how = match how {
                Transfer::Copy if pane.archive().is_some() => Transfer::Extract,
                how => how,
            };
            match into_archive {
                Some(note) => pane.set_note(note, cx),
                None if how == Transfer::Pack => pane.open_pack(&to, window, cx),
                None => pane.open_transfer(how, &to, window, cx),
            }
        });
    }

    fn copy_to(&mut self, _: &CopyTo, window: &mut Window, cx: &mut Context<Self>) {
        self.transfer(Transfer::Copy, window, cx);
    }

    fn move_to(&mut self, _: &MoveTo, window: &mut Window, cx: &mut Context<Self>) {
        self.transfer(Transfer::Move, window, cx);
    }

    fn extract(&mut self, _: &Extract, window: &mut Window, cx: &mut Context<Self>) {
        self.transfer(Transfer::Extract, window, cx);
    }

    fn pack(&mut self, _: &Pack, window: &mut Window, cx: &mut Context<Self>) {
        self.transfer(Transfer::Pack, window, cx);
    }

    fn switch_pane(&mut self, _: &SwitchPane, window: &mut Window, cx: &mut Context<Self>) {
        let (_, other) = self.active_and_other(window, cx);
        other.focus_handle(cx).focus(window, cx);
    }

    fn left_pane(&mut self, _: &LeftPane, window: &mut Window, cx: &mut Context<Self>) {
        self.panes[0].focus_handle(cx).focus(window, cx);
    }

    fn right_pane(&mut self, _: &RightPane, window: &mut Window, cx: &mut Context<Self>) {
        self.panes[1].focus_handle(cx).focus(window, cx);
    }

    /// Whether the window can close now. While jobs run it can't: the jobs
    /// strip asks first, and whatever is open over it closes.
    fn allow_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.jobs.read(cx).active() > 0 {
            if let Some((_, came_from)) = self.settings.take() {
                came_from.focus(window, cx);
            }
            self.close_viewer(&CloseViewer, window, cx);
            self.close_compare(&CloseCompare, window, cx);
            if let Some((_, pane)) = self.rename_list.take() {
                pane.focus_handle(cx).focus(window, cx);
            }
            cx.notify();
        }
        self.jobs
            .update(cx, |jobs, cx| jobs.allow_close(window, cx))
    }

    /// Closes the window, and with it spud, as the system's close does.
    pub fn quit(&mut self, _: &Quit, window: &mut Window, cx: &mut Context<Self>) {
        if self.allow_close(window, cx) {
            self.save(window, cx);
            window.remove_window();
        }
    }

    fn toggle_jobs(&mut self, _: &ToggleJobs, window: &mut Window, cx: &mut Context<Self>) {
        // The drawer isn't drawn behind these, so it would take the keyboard unseen.
        if self.settings.is_some()
            || self.viewer.is_some()
            || self.compare.is_some()
            || self.rename_list.is_some()
        {
            return;
        }
        self.jobs.update(cx, |jobs, cx| jobs.toggle(window, cx));
    }

    /// Undoes the last file operation, saying how it went in the focused pane.
    fn undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        let (active, _) = self.active_and_other(window, cx);
        let active = active.clone();
        let origin = pane::Origin {
            pane: active.downgrade(),
            tab: active.read(cx).shown_tab(),
        };
        if let Some(message) = self.jobs.update(cx, |jobs, cx| jobs.undo(origin, cx)) {
            active.update(cx, |pane, cx| pane.set_note(message, cx));
        }
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(ix) =
            (0..2).find(|&ix| self.panes[ix].focus_handle(cx).contains_focused(window, cx))
        {
            self.focused = ix;
        }
        let in_archive = self.panes[self.focused].read(cx).archive().is_some();
        let shown = menu::Shown {
            tabs: Store::get(cx).switch(&TABS),
            vim: keys::vim(cx),
            sort: self.panes[self.focused].read(cx).sort(cx),
            hidden: Store::get(cx).switch(&SHOW_HIDDEN),
            language: spud_core::i18n::language(),
            in_archive,
        };
        if self.menus != Some(shown) {
            self.menus = Some(shown);
            let bar = self.menu_bar.clone();
            // The platform's menus can't change while a window draws.
            cx.defer(move |cx| {
                menu::install(shown, cx);
                bar.update(cx, |bar, cx| bar.reload(cx));
            });
        }
        let tones = ink::tones(cx);
        let recent = &self.recent;
        let palette = self
            .palette
            .as_mut()
            .map(|palette| palette.render(recent, in_archive, window, cx));
        let picker = self.picker.as_mut().map(|picker| picker.render(window, cx));
        let ejecting = self.ejecting();
        let drives = (self.drives.as_mut()).map(|drives| drives.render(&ejecting, window, cx));
        let finder = self.finder.as_mut().map(|finder| finder.render(window, cx));
        let searcher = (self.searcher.as_mut()).map(|searcher| searcher.render(window, cx));
        let fonts = self.fonts.as_mut().map(|fonts| fonts.render(window, cx));
        let open_with = (self.open_with.as_mut()).map(|picker| picker.render(window, cx));
        // Linux keeps the system frame where it couldn't get client decorations
        // (X11 without a compositor, or a compositor that insists on its own).
        let own_bar = !cfg!(target_os = "linux")
            || matches!(window.window_decorations(), Decorations::Client { .. });
        let menu_bar =
            (menu::IN_WINDOW && Store::get(cx).switch(&MENU_BAR)).then(|| self.menu_bar.clone());
        let workspace = cx.weak_entity();
        let theme = cx.theme();
        // The settings screen opens over the others, and gives way to the font picker so that
        // what's under it shows the highlighted font.
        let margin = crate::layout::margin(window);
        let over_panes = (self.settings.as_ref())
            .filter(|_| self.fonts.is_none())
            .map(|(screen, _)| AnyView::from(screen.clone()))
            .or_else(|| Some(self.viewer.as_ref()?.0.clone().into()))
            .or_else(|| Some(self.compare.as_ref()?.0.clone().into()))
            .or_else(|| Some(self.rename_list.as_ref()?.0.clone().into()));
        v_flex()
            .key_context(CONTEXT)
            .on_action(cx.listener(Self::switch_pane))
            .on_action(cx.listener(Self::left_pane))
            .on_action(cx.listener(Self::right_pane))
            .on_action(cx.listener(Self::copy_to))
            .on_action(cx.listener(Self::move_to))
            .on_action(cx.listener(Self::extract))
            .on_action(cx.listener(Self::pack))
            .on_action(cx.listener(Self::toggle_jobs))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::open_palette))
            .on_action(cx.listener(Self::open_bookmarks))
            .on_action(cx.listener(Self::open_drives))
            .on_action(cx.listener(Self::open_finder))
            .on_action(cx.listener(Self::open_searcher))
            .on_action(cx.listener(Self::open_with))
            .on_action(cx.listener(Self::copy_files))
            .on_action(cx.listener(Self::cut_files))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::move_here))
            .on_action(cx.listener(Self::copy_paths))
            .on_action(cx.listener(Self::quick_view))
            .on_action(cx.listener(Self::close_viewer))
            .on_action(cx.listener(Self::compare_files))
            .on_action(cx.listener(Self::close_compare))
            .on_action(cx.listener(Self::list_names))
            .on_action(cx.listener(Self::open_settings))
            .on_action(cx.listener(Self::open_settings_file))
            .on_action(cx.listener(Self::check_for_updates))
            .on_action(cx.listener(Self::show_keys))
            .on_action(cx.listener(Self::quit))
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
                            h_flex()
                                .h_full()
                                .gap_3()
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(tones.faint))
                                        .child("SPUD"),
                                )
                                .children(menu_bar.clone()),
                        )
                        // Its close button (drawn on Linux only) would remove the
                        // window outright; this asks first while jobs run, as the
                        // system's close does.
                        .on_close_window(move |_, window, cx| {
                            let close =
                                workspace.update(cx, |this, cx| this.allow_close(window, cx));
                            if close.unwrap_or(true) {
                                window.remove_window();
                            }
                        }),
                )
            })
            // Without spud's own title bar the menus get a row of their own.
            .when(!own_bar, |this| {
                this.children(menu_bar.map(|bar| {
                    h_flex()
                        .h(px(26.))
                        .px(margin)
                        .bg(theme.title_bar)
                        .child(bar)
                }))
            })
            .map(|this| match over_panes {
                Some(view) => this.child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .px(margin)
                        .pt(ink::scaled(2.))
                        .child(view),
                ),
                None => this
                    .child(
                        h_flex()
                            .flex_1()
                            .min_h_0()
                            .px(margin)
                            .pt(ink::scaled(2.))
                            .gap(margin)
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
            .children(picker)
            .children(drives)
            .children(finder)
            .children(searcher)
            .children(fonts)
            .children(open_with)
            .children(self.key_menu.as_ref().map(|(title, entries)| {
                div()
                    .absolute()
                    .right(margin)
                    .bottom(ink::scaled(34.))
                    .child(key_menu::view(title, entries, cx))
            }))
    }
}

/// Opens `paths`, items of `pane`, in the app `choice` stands for; the
/// pane's note says why when the app couldn't be started. "Other app…" asks
/// for the app first. Items inside an archive are extracted to the temporary
/// folder first (see [`Pane::copy_out`]) and their copies opened, which the
/// note says; while any of them is still being extracted, nothing happens. An
/// archive that needs a password not given yet opens the pane's password bar,
/// which opens them once it's given; any other extraction error opens
/// nothing, and the note says why.
pub(crate) fn open_in(
    pane: Entity<Pane>,
    paths: Vec<PathBuf>,
    choice: open_with::Choice,
    window: &mut Window,
    cx: &mut App,
) {
    let in_archive = pane.read(cx).archive().map(file_name);
    let copies = match in_archive {
        Some(_) => match pane.update(cx, |pane, cx| pane.copy_out(paths.clone(), cx)) {
            Some(copies) => copies,
            None => return,
        },
        None => Task::ready(Ok(paths.clone())),
    };
    let pane = pane.downgrade();
    window
        .spawn(cx, async move |cx| {
            let copies = match copies.await {
                Ok(copies) => copies,
                Err(e) => {
                    let asked = pane.update_in(cx, |pane, window, cx| match archive::problem(&e) {
                        Some(archive::Problem::NeedsPassword(archive)) => {
                            let then = Then::OpenWith { paths, choice };
                            pane.ask_password(archive.clone(), then, window, cx);
                        }
                        _ => pane.set_note(error_text(&e), cx),
                    });
                    asked.ok();
                    return;
                }
            };
            let app = match choice {
                open_with::Choice::App(app) => Task::ready(Some(app.id)),
                open_with::Choice::Other => cx
                    .update(|window, cx| other_app(&copies, window, cx))
                    .unwrap_or_else(|_| Task::ready(None)),
            };
            let Some(app) = app.await else {
                return;
            };
            let Ok(opened) = cx.update(|_, cx| crate::opener::open_with(copies, app, cx)) else {
                return;
            };
            let note = match (opened.await, in_archive) {
                (Err(e), _) => t!("note-open-with-failed", error = e.to_string()),
                (Ok(()), Some(name)) => t!("note-opened-copy", name = name),
                (Ok(()), None) => return,
            };
            pane.update(cx, |pane, cx| pane.set_note(note, cx)).ok();
        })
        .detach();
}

/// Asks for an app the system doesn't list for `paths`: in a file dialog on
/// macOS and Linux, where the task gives the app or program picked. On
/// Windows, its own "Open with" dialog opens the first of `paths` in the app
/// picked there, and the task gives nothing more to open.
fn other_app(paths: &[PathBuf], window: &mut Window, cx: &mut App) -> Task<Option<String>> {
    #[cfg(windows)]
    {
        use raw_window_handle::{HasWindowHandle as _, RawWindowHandle};
        let Ok(RawWindowHandle::Win32(handle)) = window.window_handle().map(|h| h.as_raw()) else {
            return Task::ready(None);
        };
        let path = paths[0].clone();
        // The dialog is modal, so it opens from a task that runs after GPUI's
        // dispatch returns rather than nested inside it, as a drag out does.
        cx.spawn(async move |_| {
            spud_platform::open_with::choose_and_open(&path, handle.hwnd.get()).ok();
            None
        })
    }
    #[cfg(not(windows))]
    {
        let _ = (paths, window);
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t!("open-with-choose").into()),
        });
        cx.spawn(async move |_| {
            let path = picked.await.ok()?.ok()??.into_iter().next()?;
            Some(path.to_string_lossy().into_owned())
        })
    }
}
