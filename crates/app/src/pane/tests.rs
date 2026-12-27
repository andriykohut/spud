//! The pane as someone using spud meets it, driven in a test window through
//! [`Ui`]. The harness and the fixtures most topics share are here; the tests
//! are in one file per topic.

use super::*;
// `gpui_kit::*` brings GPUI's `test` macro into scope; the expansion of
// `#[gpui_kit::test]` needs the built-in `#[test]` instead.
use crate::{clipboard::Held, fonts::tests::with_fonts, workspace::Workspace};
use core::prelude::v1::test;
use gpui_kit::test::{TestQueryExt, TestWindowExt};
use spud_core::settings::{BUNDLED_FONT, LINE_NUMBERS};
use spud_core::{
    drives::{Details, Kind, Space, Volume},
    settings::{Settings, short_path},
    state::{Start, State},
};
use std::{collections::HashMap, fs};

mod archives;
mod bookmarks;
mod clipboard;
mod compare;
mod conflicts;
mod copy_move;
mod deleting;
mod drag;
mod drives;
mod finder;
mod fitting;
mod hidden;
mod history;
mod key_bindings;
mod language;
mod listing;
mod look;
mod menu;
mod naming;
mod pack;
mod palette;
mod path_bar;
mod reopen;
mod rows;
mod settings;
mod sorting;
mod tabs;
mod text_search;
mod text_size;
mod undo;
mod update;
mod viewer;
mod vim;

/// The General page's rows: `rows`, then the menu bar's switch where the
/// window draws the menu bar (not on the Mac, whose menu bar is the system's),
/// then the language.
fn general(rows: [&'static str; 3]) -> Vec<&'static str> {
    let mut rows = rows.to_vec();
    if !cfg!(target_os = "macos") {
        rows.push("Show the menu bar: on");
    }
    rows.push("Language: System");
    rows
}

/// What the UI should call the place deleted items go to here.
#[cfg(any(windows, target_os = "linux"))]
const BIN: &str = if cfg!(windows) {
    "Recycle Bin"
} else {
    "Trash"
};

/// A folder whose listing is `dir`, `a.txt` .. `e.txt` (rows 0..=5); `dir` holds `inner.txt`.
fn sample_dir(name: &str) -> PathBuf {
    sample_dir_in(&std::env::temp_dir(), name)
}

/// A fresh [`sample_dir`] in `parent`.
fn sample_dir_in(parent: &Path, name: &str) -> PathBuf {
    let root = parent.join(format!("spud-pane-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("dir")).unwrap();
    fs::write(root.join("dir").join("inner.txt"), "").unwrap();
    for file in ["a", "b", "c", "d", "e"] {
        fs::write(root.join(format!("{file}.txt")), "").unwrap();
    }
    root
}

/// A tab on `dir` in the default order, with no cursor item.
fn tab_state(dir: &Path) -> PaneState {
    PaneState {
        dir: dir.to_path_buf(),
        sort: Sort::default(),
        cursor: None,
    }
}

/// A pane's only tab, `tab`.
fn one(tab: PaneState) -> PaneTabs {
    PaneTabs {
        tabs: vec![tab],
        shown: 0,
    }
}

/// A workspace whose left pane has a tab on each of `count` folders with
/// 40-letter names, made in a fresh sample folder, showing the first.
fn open_long_tabs<'a>(cx: &'a mut TestAppContext, name: &str, count: usize) -> Ui<'a> {
    let dir = sample_dir(name);
    let tabs: Vec<PaneState> = (0..count)
        .map(|ix| {
            let folder = dir.join(format!("{ix:02}-a-folder-name-forty-letters-long-xxxxx"));
            fs::create_dir(&folder).unwrap();
            tab_state(&folder)
        })
        .collect();
    let mut other = dir.clone().into_os_string();
    other.push("-to");
    let other = PathBuf::from(other);
    let _ = fs::remove_dir_all(&other);
    fs::create_dir_all(&other).unwrap();
    let start = Start {
        panes: [PaneTabs { tabs, shown: 0 }, one(tab_state(&other))],
        focused: 0,
        window: None,
        hidden_update: None,
    };
    Ui::open_started(cx, dir, other, start, false, "")
}

/// A workspace window whose left pane, focused, is the one under test.
/// Both panes' folders are removed when it's dropped.
struct Ui<'a> {
    cx: &'a mut TestAppContext,
    window: AnyWindowHandle,
    pane: Entity<Pane>,
    dir: PathBuf,
    /// The right pane, the default destination of copies and moves.
    other_pane: Entity<Pane>,
    other: PathBuf,
    /// The settings folder, a scratch one next to `dir`.
    config: PathBuf,
    workspace: Entity<crate::workspace::Workspace>,
}

impl Drop for Ui<'_> {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
        let _ = fs::remove_dir_all(&self.other);
        let _ = fs::remove_dir_all(&self.config);
    }
}

/// A fresh [`sample_dir`] on a drive without a Recycle Bin: the temp
/// folder reached through its drive's admin share, a network path.
#[cfg(windows)]
fn without_bin(name: &str) -> PathBuf {
    let path = sample_dir(name);
    let path = path.to_str().unwrap();
    PathBuf::from(format!(r"\\localhost\{}${}", &path[..1], &path[2..]))
}

/// A fresh [`sample_dir`] on a mount without a trash of its own.
#[cfg(target_os = "linux")]
fn without_bin(name: &str) -> PathBuf {
    sample_dir_in(&no_trash_scratch(), name)
}

/// A folder the user owns on a mount whose root only root can write, so
/// it has no trash of its own; the tests that need it fail without it.
#[cfg(target_os = "linux")]
fn no_trash_scratch() -> PathBuf {
    let mounts = fs::read_to_string("/proc/mounts").unwrap_or_default();
    let scratch = PathBuf::from("/srv/spud-notrash/scratch");
    assert!(
        mounts.contains(" /srv/spud-notrash ") && scratch.is_dir(),
        "missing test fixture /srv/spud-notrash, a mount without a trash; make it once with:\n\
         sudo mkdir -p /srv/spud-notrash/scratch && sudo chown $USER: /srv/spud-notrash/scratch \
         && echo '/srv/spud-notrash /srv/spud-notrash none bind 0 0' | sudo tee -a /etc/fstab \
         && sudo systemctl daemon-reload && sudo mount /srv/spud-notrash"
    );
    scratch
}

/// An empty sparse file of 15 TiB at `path`: bigger than any Recycle Bin
/// on a drive up to that size, yet taking no space.
#[cfg(windows)]
fn huge_file(path: &Path) {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::{System::IO::DeviceIoControl, System::Ioctl::FSCTL_SET_SPARSE};
    let file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .share_mode(0)
        .open(path)
        .unwrap();
    let ok = unsafe {
        DeviceIoControl(
            file.as_raw_handle(),
            FSCTL_SET_SPARSE,
            std::ptr::null(),
            0,
            std::ptr::null_mut(),
            0,
            &mut 0,
            std::ptr::null_mut(),
        )
    };
    assert_ne!(ok, 0, "{}", std::io::Error::last_os_error());
    file.set_len(15 << 40).unwrap();
}

/// Empties the Recycle Bin of items deleted from one test folder, even when the test fails.
struct BinCleanup(PathBuf);

#[cfg(not(target_os = "macos"))]
impl Drop for BinCleanup {
    fn drop(&mut self) {
        let _ = trash::os_limited::purge_all(binned_items(&self.0));
    }
}

#[cfg(target_os = "macos")]
impl Drop for BinCleanup {
    fn drop(&mut self) {
        for (_, at) in binned_items(&self.0) {
            let _ = fs::remove_dir_all(&at).or_else(|_| fs::remove_file(&at));
        }
    }
}

/// The bin's items deleted from a folder named like `dir`.
#[cfg(not(target_os = "macos"))]
fn binned_items(dir: &Path) -> Vec<trash::TrashItem> {
    trash::os_limited::list()
        .unwrap()
        .into_iter()
        .filter(|item| item.original_parent.file_name() == dir.file_name())
        .collect()
}

/// The Trash's items deleted from a folder named like `dir`, by this
/// process (macOS has no API to list the Trash): each one's old path and
/// its path in the Trash.
#[cfg(target_os = "macos")]
fn binned_items(dir: &Path) -> Vec<(PathBuf, PathBuf)> {
    spud_core::recycle::trashed()
        .into_iter()
        .filter(|(from, _)| from.parent().and_then(Path::file_name) == dir.file_name())
        .collect()
}

/// The names of the bin's items deleted from a folder named like `dir`, sorted.
fn binned_names(dir: &Path) -> Vec<String> {
    #[cfg(not(target_os = "macos"))]
    let names = binned_items(dir).into_iter().map(|item| item.name);
    #[cfg(target_os = "macos")]
    let names = binned_items(dir)
        .into_iter()
        .filter_map(|(from, _)| from.file_name().map(ToOwned::to_owned));
    let mut names: Vec<String> = names
        .map(|name| name.to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// The text in the field that has the focus; empty if none has it.
fn field_text(ui: &mut Ui) -> String {
    ui.cx
        .update_window(ui.window, |_, window, cx| {
            window.render_frame(cx);
            let elements = window.elements();
            let field = elements
                .iter()
                .find(|e| e.role().is_some() && e.focused() == Some(true))?;
            Some(field.value()?.to_owned())
        })
        .unwrap()
        .unwrap_or_default()
}

impl<'a> Ui<'a> {
    /// Opens a focused pane on a fresh sample folder and waits for its listing.
    fn open(cx: &'a mut TestAppContext, name: &str) -> Self {
        Self::open_in(cx, sample_dir(name))
    }

    /// Opens a focused pane on `dir` and waits for its listing.
    /// Opens a focused pane on `dir`, with an empty folder in the right pane.
    fn open_in(cx: &'a mut TestAppContext, dir: PathBuf) -> Self {
        Self::open_in_set(cx, dir, "")
    }

    /// [`Ui::open_in`] with the settings file holding `settings` from the start.
    fn open_in_set(cx: &'a mut TestAppContext, dir: PathBuf, settings: &str) -> Self {
        let mut other = dir.clone().into_os_string();
        other.push("-to");
        let other = PathBuf::from(other);
        let _ = fs::remove_dir_all(&other);
        fs::create_dir_all(&other).unwrap();
        Self::open_pair_set(cx, dir, other, settings)
    }

    /// Opens a workspace on `dir` and `other`, focuses `dir`'s pane and waits for the listings.
    fn open_pair(cx: &'a mut TestAppContext, dir: PathBuf, other: PathBuf) -> Self {
        Self::open_pair_set(cx, dir, other, "")
    }

    /// [`Ui::open_pair`] with the settings file holding `settings` from the start.
    fn open_pair_set(
        cx: &'a mut TestAppContext,
        dir: PathBuf,
        other: PathBuf,
        settings: &str,
    ) -> Self {
        let start = Start {
            panes: [dir.clone(), other.clone()].map(|dir| one(tab_state(&dir))),
            focused: 0,
            window: None,
            hidden_update: None,
        };
        Self::open_started(cx, dir, other, start, false, settings)
    }

    /// Opens a workspace on `dir` and `other` as `start` says; with
    /// `remembering`, what spud remembers goes to `state.toml` in the
    /// scratch settings folder. The settings file there holds `settings`,
    /// or is missing when that's empty.
    fn open_started(
        cx: &'a mut TestAppContext,
        dir: PathBuf,
        other: PathBuf,
        start: Start,
        remembering: bool,
        settings: &str,
    ) -> Self {
        // Copies extracted from archives go to a scratch folder rather than the user's cache
        // folder; what earlier runs left there is cleared once per process.
        static SESSION_ROOT: std::sync::Once = std::sync::Once::new();
        SESSION_ROOT.call_once(|| {
            archive::set_session_root(std::env::temp_dir().join("spud-tests"));
            archive::clear_stale_temp();
        });
        // The panes' watch threads wake them from outside the test's scheduler.
        cx.executor().allow_parking();
        let mut config = dir.clone().into_os_string();
        config.push("-config");
        let config = PathBuf::from(config);
        let _ = fs::remove_dir_all(&config);
        if !settings.is_empty() {
            fs::create_dir_all(&config).unwrap();
            fs::write(config.join("settings.toml"), settings).unwrap();
        }
        let state_file = remembering.then(|| config.join("state.toml"));
        let opened = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
            Store::init(Some(config.clone()), cx);
            crate::language::follow(cx);
            crate::theme::follow_settings(cx);
            crate::settings_screen::bind_keys(cx);
            bind_keys(cx);
            crate::workspace::bind_keys(cx);
            crate::jobs::bind_keys(cx);
            crate::viewer::bind_keys(cx);
            crate::compare::bind_keys(cx);
            crate::rename_list::bind_keys(cx);
            crate::keys::follow(cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(1000.), px(400.)),
                })),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| Workspace::new(start, state_file, window, cx))
            })
        });
        let (window, workspace) = cx.foreground_executor().block_test(opened).unwrap();
        cx.run_until_parked();
        let [pane, other_pane] = cx.read(|cx| workspace.read(cx).panes.clone());
        Self {
            cx,
            window,
            pane,
            dir,
            other_pane,
            other,
            config,
            workspace,
        }
    }

    fn exists(&self, name: &str) -> bool {
        self.dir.join(name).exists()
    }

    /// Names of the items from this folder that are in the Recycle Bin, sorted.
    fn binned(&self) -> Vec<String> {
        binned_names(&self.dir)
    }

    /// Presses each space-separated key in turn.
    fn press(&mut self, keys: &str) -> &mut Self {
        self.cx
            .update_window(self.window, |_, window, cx| {
                for key in keys.split_whitespace() {
                    window.press(key, cx);
                }
            })
            .unwrap();
        self.cx.run_until_parked();
        self
    }

    /// Presses each space-separated key in turn without letting background
    /// work run, so jobs started by the keys haven't run yet afterwards.
    fn press_now(&mut self, keys: &str) -> &mut Self {
        self.cx
            .update_window(self.window, |_, window, cx| {
                for key in keys.split_whitespace() {
                    window.press(key, cx);
                }
            })
            .unwrap();
        self
    }

    /// Lets background work, such as jobs, run until nothing is left to do.
    fn wait(&mut self) -> &mut Self {
        self.cx.run_until_parked();
        self
    }

    /// Gives the panes' watches time to start, so a change made next
    /// reaches them as a change, not as part of their first listing.
    fn watching(&mut self) -> &mut Self {
        for _ in 0..25 {
            self.cx.executor().advance_clock(BATCH);
            self.cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(20));
        }
        self
    }

    /// Lets the panes hear of changes made to their folders from outside
    /// spud, until `done` holds or 5 s pass; whether it came to hold.
    fn until(&mut self, done: impl FnMut(&mut Self) -> bool) -> bool {
        self.until_within(Duration::from_secs(5), done)
    }

    /// [`Ui::until`], giving up after `limit`.
    fn until_within(&mut self, limit: Duration, mut done: impl FnMut(&mut Self) -> bool) -> bool {
        let start = Instant::now();
        while start.elapsed() < limit {
            self.cx.executor().advance_clock(BATCH);
            self.cx.run_until_parked();
            if done(self) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }

    /// Whether the element with `id` is on screen.
    fn shows(&mut self, id: &'static str) -> bool {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                window.try_find(id).is_some()
            })
            .unwrap()
    }

    /// What the jobs drawer's row `ix` says about its job.
    fn job(&mut self, ix: usize) -> String {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                let row = window.find(("job", ix));
                row.label().unwrap_or_default().to_string()
            })
            .unwrap()
    }

    /// What row `ix` of the open command palette says, if it shows.
    fn command(&mut self, ix: usize) -> Option<String> {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                let row = window.try_find(("command", ix))?;
                Some(row.label().unwrap_or_default().to_string())
            })
            .unwrap()
    }

    /// What line `ix` of the failures listed under the selected job says, if it shows.
    fn failure(&mut self, ix: usize) -> Option<String> {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                let row = window.try_find(("failure", ix))?;
                Some(row.label().unwrap_or_default().to_string())
            })
            .unwrap()
    }

    /// What row `ix` of the open conflict list says, if it shows.
    fn conflict(&mut self, ix: usize) -> Option<String> {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                let row = window.try_find(("conflict", ix))?;
                Some(row.label().unwrap_or_default().to_string())
            })
            .unwrap()
    }

    /// The text of `name` in the right pane's folder; empty if it isn't there.
    fn other_says(&self, name: &str) -> String {
        fs::read_to_string(self.other.join(name)).unwrap_or_default()
    }

    /// What the status bar says about the last thing done; empty if nothing.
    fn note(&mut self) -> String {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                let note = window.try_find("pane-note")?;
                Some(note.label().unwrap_or_default().to_string())
            })
            .unwrap()
            .unwrap_or_default()
    }

    /// The question in the pane's bottom bar; empty if there is none.
    fn prompt(&mut self) -> String {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                let prompt = window.try_find("pane-prompt")?;
                Some(prompt.label().unwrap_or_default().to_string())
            })
            .unwrap()
            .unwrap_or_default()
    }

    /// What the clipboard holds.
    fn clipboard(&self) -> Held {
        crate::clipboard::HELD.with_borrow(Held::clone)
    }

    /// Puts `held` on the clipboard, as another app would.
    fn set_clipboard(&self, held: Held) {
        crate::clipboard::HELD.set(held);
    }

    /// What a screen reader says for the row the left pane's cursor is on.
    fn spoken_row(&mut self) -> String {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                let rows = window.find_all_by_role(Role::Row);
                let row = rows.iter().find(|row| row.selected() == Some(true));
                row.and_then(|row| row.label())
                    .unwrap_or_default()
                    .to_owned()
            })
            .unwrap()
    }

    /// The names of the rows, in either pane, that say they are `state`.
    fn rows_saying(&mut self, state: &str) -> Vec<String> {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                window
                    .find_all_by_role(Role::Row)
                    .iter()
                    .filter_map(|row| {
                        let (name, states) = row.label()?.split_once(" (")?;
                        let said = states
                            .trim_end_matches(')')
                            .split(") (")
                            .any(|s| s == state);
                        said.then(|| name.to_owned())
                    })
                    .collect()
            })
            .unwrap()
    }

    /// The names of the rows shown dimmed as cut, in either pane.
    fn cut_rows(&mut self) -> Vec<String> {
        self.rows_saying("cut")
    }

    /// Where the element with `id` is drawn, in whichever view drew it first.
    fn bounds_of(&mut self, id: impl Into<ElementId>) -> Option<Bounds<Pixels>> {
        let id = id.into();
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                window
                    .elements()
                    .iter()
                    .find(|e| e.path().last() == Some(&id))
                    .map(|e| e.bounds())
            })
            .unwrap()
    }

    /// Where the bar's field draws `name`, the end of its text, and the field itself.
    fn bar_name_bounds(&mut self, name: &str) -> (Bounds<Pixels>, Bounds<Pixels>) {
        let pane = self.pane.clone();
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                let (_, input) = pane.read(cx).bar.as_ref().expect("a bar is open");
                let input = input.read(cx);
                let text = input.value();
                assert!(text.ends_with(name), "{text}");
                let name = text.len() - name.len()..text.len();
                (input.range_to_bounds(&name).unwrap(), input.input_bounds())
            })
            .unwrap()
    }

    /// Which of the footer's hints are shown, by their place in its list.
    fn hints(&mut self) -> Vec<usize> {
        (0..5)
            .filter(|&n| self.bounds_of(("hint", n)).is_some())
            .collect()
    }

    /// Which of the left pane's columns are shown: 0 Name, 1 Size, 2 Modified.
    fn columns(&mut self) -> Vec<usize> {
        (0..3)
            .filter(|&n| self.left_bounds(("sort-by", n)).is_some())
            .collect()
    }

    /// Makes the window `width` wide, keeping its height.
    fn resize(&mut self, width: f32) -> &mut Self {
        let cx = VisualTestContext::from_window(self.window, self.cx);
        cx.simulate_resize(size(px(width), px(400.)));
        self.cx.run_until_parked();
        self
    }

    /// Sends the window to the back and brings it to the front again, as
    /// switching to another app and back does.
    fn switch_away_and_back(&mut self) -> &mut Self {
        self.switch_away().activate()
    }

    /// Sends the window to the back, as switching to another app does.
    fn switch_away(&mut self) -> &mut Self {
        let mut cx = VisualTestContext::from_window(self.window, self.cx);
        cx.deactivate_window();
        self
    }

    /// Runs Compare files from the palette: it has no key.
    fn compare(&mut self) -> &mut Self {
        self.press("secondary-shift-p")
            .type_text("compare files")
            .press("enter")
    }

    /// The line of the second file at the top of the compare view.
    fn top_compared_line(&mut self) -> Option<usize> {
        let top = self.bounds_of("compare-title")?.bottom();
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                let elements = window.elements();
                let lines = elements.iter().filter_map(|e| {
                    let line = e.label()?.strip_prefix("Select Modified line ")?;
                    Some((e.bounds().top(), line.parse().ok()?))
                });
                let shown = lines.filter(|(y, _)| *y >= top);
                shown
                    .min_by(|a, b| a.0.partial_cmp(&b.0).unwrap())
                    .map(|(_, line)| line)
            })
            .unwrap()
    }

    /// What the viewer's header says; empty while it's closed.
    fn viewer_title(&mut self) -> String {
        self.label_of("viewer-title")
    }

    /// The accessible label of the left pane's element with `id`, which both
    /// panes draw; empty if it isn't shown.
    fn left(&mut self, id: impl Into<ElementId>) -> String {
        let id = id.into();
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                let elements = window.elements();
                let drawn = elements.iter().filter(|e| e.path().last() == Some(&id));
                let left = drawn.min_by(|a, b| {
                    let x = |e: &gpui_kit::test::ElementSnapshot| e.bounds().origin.x;
                    x(a).partial_cmp(&x(b)).unwrap()
                })?;
                Some(left.label().unwrap_or_default().to_string())
            })
            .unwrap()
            .unwrap_or_default()
    }

    /// The accessible label of the element with `id`; empty if it isn't shown.
    fn label_of(&mut self, id: &'static str) -> String {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                let found = window.try_find(id)?;
                Some(found.label().unwrap_or_default().to_string())
            })
            .unwrap()
            .unwrap_or_default()
    }

    /// The text the viewer shows of `name`, if it shows it as text.
    fn viewer_text(&mut self, name: &str) -> Option<String> {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                let text = window.try_find_by_label(&format!("Text of {name}"))?;
                Some(text.value().unwrap_or_default().to_string())
            })
            .unwrap()
    }

    /// How far from its left edge the viewer's text starts, past its line numbers if any.
    fn text_start(&mut self) -> Option<Pixels> {
        let workspace = self.workspace.clone();
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                let (viewer, _) = workspace.read(cx).viewer.clone()?;
                viewer.read(cx).text_start(cx)
            })
            .unwrap()
    }

    /// The rows of the viewer's card, as "Key: value", then its note.
    fn card(&mut self) -> Vec<String> {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                let rows = (0usize..).map_while(|ix| window.try_find(("card", ix)));
                rows.chain(window.try_find("card-note"))
                    .map(|e| e.label().unwrap_or_default().to_string())
                    .collect()
            })
            .unwrap()
    }

    /// The text drawn on screen.
    fn painted(&mut self) -> Vec<String> {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                gpui_kit::base::test_support::texts(window)
                    .into_iter()
                    .filter(|t| t.visible())
                    .map(|t| t.text().to_owned())
                    .collect()
            })
            .unwrap()
    }

    /// Clicks the window's close button; true if the window closed.
    fn close_window(&mut self) -> bool {
        VisualTestContext::from_window(self.window, self.cx).simulate_close()
    }

    /// Types `text` into whatever has focus.
    fn type_text(&mut self, text: &str) -> &mut Self {
        self.cx
            .update_window(self.window, |_, window, cx| window.input(text, cx))
            .unwrap();
        self.cx.run_until_parked();
        self
    }

    /// The names in the rename list; empty while it's closed.
    fn names(&mut self) -> String {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                let list = window.try_find_by_label("New names")?;
                Some(list.value().unwrap_or_default().to_string())
            })
            .unwrap()
            .unwrap_or_default()
    }

    /// Whether a name field is showing why the typed name can't be used.
    fn shows_problem(&mut self) -> bool {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                window.try_find("name-problem").is_some()
            })
            .unwrap()
    }

    /// Whether a name field is showing a note about what Enter will do.
    fn shows_note(&mut self) -> bool {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                window.try_find("field-note").is_some()
            })
            .unwrap()
    }

    /// File names an operation in the right pane would act on right now.
    fn other_targets(&mut self) -> Vec<String> {
        self.cx.update(|cx| {
            self.other_pane
                .read(cx)
                .targets(cx)
                .iter()
                .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
                .collect()
        })
    }

    /// `parts` joined into a path inside the right pane's folder, ending in a separator.
    fn other_folder(&self, parts: &[&str]) -> String {
        let path = parts
            .iter()
            .fold(self.other.clone(), |p, part| p.join(part));
        format!("{}{}", path.display(), std::path::MAIN_SEPARATOR)
    }

    /// Names in the pane's folder as they are on disk, sorted.
    fn names_on_disk(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&self.dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// Where the left pane's element with `id` is drawn, if it is.
    fn left_bounds(&mut self, id: impl Into<ElementId>) -> Option<Bounds<Pixels>> {
        let pane = self.pane.entity_id();
        self.bounds_in(pane, id)
    }

    /// Where the element with `id` drawn by the pane `pane` is.
    fn bounds_in(&mut self, pane: EntityId, id: impl Into<ElementId>) -> Option<Bounds<Pixels>> {
        let id = id.into();
        // An element's id path runs through the view that drew it.
        let pane = ElementId::View(pane);
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                window
                    .elements()
                    .iter()
                    .find(|e| e.path().last() == Some(&id) && e.path().contains(&pane))
                    .map(|e| e.bounds())
            })
            .unwrap()
    }

    /// Clicks the left mouse button at `at`.
    fn click_at(&mut self, at: Point<Pixels>) -> &mut Self {
        self.click_button_at(at, MouseButton::Left)
    }

    /// Clicks the middle mouse button at `at`.
    fn middle_click_at(&mut self, at: Point<Pixels>) -> &mut Self {
        self.click_button_at(at, MouseButton::Middle)
    }

    /// Right-clicks at `at` and gives the items of the menu that opens.
    fn menu_at(&mut self, at: Point<Pixels>) -> Vec<String> {
        self.click_button_at(at, MouseButton::Right);
        self.menu_items()
    }

    /// The items of the open menu.
    fn menu_items(&mut self) -> Vec<String> {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                let items = window.within("popup-menu").find_all_by_role(Role::MenuItem);
                items
                    .iter()
                    .filter_map(|item| item.label().map(str::to_owned))
                    .collect()
            })
            .unwrap()
    }

    /// The items of the open menu that are greyed out.
    fn disabled_items(&mut self) -> Vec<String> {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                let items = window.within("popup-menu").find_all_by_role(Role::MenuItem);
                items
                    .iter()
                    .filter(|item| item.disabled() == Some(true))
                    .filter_map(|item| item.label().map(str::to_owned))
                    .collect()
            })
            .unwrap()
    }

    /// Right-clicks row `ix` and gives the items of the menu that opens.
    fn menu_on(&mut self, ix: usize) -> Vec<String> {
        let row = self.left_bounds(("row", ix)).unwrap();
        self.menu_at(row.center())
    }

    /// Picks `label` in the open right-click menu.
    fn pick(&mut self, label: &str) -> &mut Self {
        let at = self
            .cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                window
                    .within("popup-menu")
                    .find_by_label(label)
                    .bounds()
                    .center()
            })
            .unwrap();
        self.click_at(at)
    }

    /// Clicks `button` at `at`.
    fn click_button_at(&mut self, at: Point<Pixels>, button: MouseButton) -> &mut Self {
        self.cx
            .update_window(self.window, |_, window, cx| {
                let none = Modifiers::default();
                window.dispatch_event(
                    PlatformInput::MouseDown(MouseDownEvent {
                        button,
                        position: at,
                        modifiers: none,
                        click_count: 1,
                        first_mouse: false,
                    }),
                    cx,
                );
                window.dispatch_event(
                    PlatformInput::MouseUp(MouseUpEvent {
                        button,
                        position: at,
                        modifiers: none,
                        click_count: 1,
                    }),
                    cx,
                );
            })
            .unwrap();
        self.cx.run_until_parked();
        self
    }

    /// The labels of the tabs the pane `pane` draws, in order; empty
    /// when it draws no tab row.
    fn tabs_in(&mut self, pane: EntityId) -> Vec<String> {
        let view = ElementId::View(pane);
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                let elements = window.elements();
                (0usize..)
                    .map_while(|ix| {
                        let id = ElementId::from(("tab", ix));
                        let tab = elements
                            .iter()
                            .find(|e| e.path().last() == Some(&id) && e.path().contains(&view))?;
                        Some(tab.label().unwrap_or_default().to_string())
                    })
                    .collect()
            })
            .unwrap()
    }

    /// The left pane's tabs, as [`Ui::tabs_in`] gives them.
    fn tabs(&mut self) -> Vec<String> {
        let pane = self.pane.entity_id();
        self.tabs_in(pane)
    }

    /// The right pane's tabs, as [`Ui::tabs_in`] gives them.
    fn other_tabs(&mut self) -> Vec<String> {
        let pane = self.other_pane.entity_id();
        self.tabs_in(pane)
    }

    /// Clicks tab `ix` of the pane `pane`.
    fn click_tab(&mut self, pane: EntityId, ix: usize) -> &mut Self {
        let tab = self.bounds_in(pane, ("tab", ix)).expect("tab shown");
        self.click_at(tab.center())
    }

    /// The name of the left pane's folder.
    fn name(&self) -> String {
        file_name(&self.dir)
    }

    /// Files `names` made in the right pane's folder, for a test to drag
    /// in as if from another app.
    fn files_elsewhere(&self, names: &[&str]) -> Vec<PathBuf> {
        names
            .iter()
            .map(|name| {
                let path = self.other.join(name);
                fs::write(&path, *name).unwrap();
                path
            })
            .collect()
    }

    /// A spot on the left pane's row `ix`.
    fn on_row(&mut self, ix: usize) -> Point<Pixels> {
        self.left_bounds(("row", ix)).unwrap().center()
    }

    /// A spot in the left pane's empty space, below its rows.
    fn below_rows(&mut self) -> Point<Pixels> {
        let left = self.pane.entity_id();
        self.below_rows_in(left)
    }

    /// A spot in the right pane's empty space, below its rows.
    fn below_other_rows(&mut self) -> Point<Pixels> {
        let right = self.other_pane.entity_id();
        self.below_rows_in(right)
    }

    fn below_rows_in(&mut self, pane: EntityId) -> Point<Pixels> {
        let status = self.bounds_in(pane, "pane-status").unwrap();
        point(status.center().x, status.top() - px(20.))
    }

    /// Hands the window file drag events one after another, as the OS
    /// does, then lets what they started run.
    fn file_drags(&mut self, events: impl IntoIterator<Item = FileDropEvent>) -> &mut Self {
        self.cx
            .update_window(self.window, |_, window, cx| {
                for event in events {
                    window.dispatch_event(PlatformInput::FileDrop(event), cx);
                }
            })
            .unwrap();
        self.cx.run_until_parked();
        self
    }

    fn file_drag(&mut self, event: FileDropEvent) -> &mut Self {
        self.file_drags([event])
    }

    /// Drags the files at `paths` in from another app and holds them at `at`.
    fn hover_files(&mut self, paths: &[PathBuf], at: Point<Pixels>) -> &mut Self {
        self.file_drags(hovering(paths, at))
    }

    /// Drags the files at `paths` in from another app and lets go at `at`.
    fn drop_files(&mut self, paths: &[PathBuf], at: Point<Pixels>) -> &mut Self {
        self.file_drags(dropping(paths, at))
    }

    /// What the left pane's status line says while files are dragged
    /// over it; empty when it says nothing about a drop.
    fn drop_hint(&mut self) -> String {
        let left = self.pane.entity_id();
        self.label_in(left, "pane-drop")
    }

    /// The accessible label of the element with `id` drawn by the pane
    /// `pane`; empty if it isn't shown.
    fn label_in(&mut self, pane: EntityId, id: impl Into<ElementId>) -> String {
        let id = id.into();
        let pane = ElementId::View(pane);
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                let elements = window.elements();
                let found = elements
                    .iter()
                    .find(|e| e.path().last() == Some(&id) && e.path().contains(&pane))?;
                Some(found.label().unwrap_or_default().to_string())
            })
            .unwrap()
            .unwrap_or_default()
    }

    /// The left pane's cursor row.
    fn cursor_row(&mut self) -> Option<usize> {
        self.cx
            .update(|cx| self.pane.read(cx).viewable(cx).map(|(_, row)| row))
    }

    /// Drags with the mouse from `from` to `to`, holding the button.
    fn drag_mouse(&mut self, from: Point<Pixels>, to: Point<Pixels>) -> &mut Self {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                let none = Modifiers::default();
                window.dispatch_event(
                    PlatformInput::MouseDown(MouseDownEvent {
                        button: MouseButton::Left,
                        position: from,
                        modifiers: none,
                        click_count: 1,
                        first_mouse: false,
                    }),
                    cx,
                );
                for at in [from + point(px(0.), px(8.)), to] {
                    window.dispatch_event(
                        PlatformInput::MouseMove(MouseMoveEvent {
                            position: at,
                            pressed_button: Some(MouseButton::Left),
                            modifiers: none,
                        }),
                        cx,
                    );
                    window.render_frame(cx);
                }
            })
            .unwrap();
        self.cx.run_until_parked();
        self
    }

    /// Brings the window to the front, as it is while in use: only then
    /// does focus leaving a field close what it belongs to.
    fn activate(&mut self) -> &mut Self {
        self.cx
            .update_window(self.window, |_, window, _| window.activate_window())
            .unwrap();
        self.cx.run_until_parked();
        self
    }

    /// Presses the left mouse button at `at` and draws a frame, as the
    /// app does before the button is let go.
    fn press_mouse(&mut self, at: Point<Pixels>) -> &mut Self {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.dispatch_event(
                    PlatformInput::MouseDown(MouseDownEvent {
                        button: MouseButton::Left,
                        position: at,
                        modifiers: Modifiers::default(),
                        click_count: 1,
                        first_mouse: false,
                    }),
                    cx,
                );
                window.render_frame(cx);
            })
            .unwrap();
        self.cx.run_until_parked();
        self
    }

    /// Lets go of the mouse button at `at`.
    fn release_mouse(&mut self, at: Point<Pixels>) -> &mut Self {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.dispatch_event(
                    PlatformInput::MouseUp(MouseUpEvent {
                        button: MouseButton::Left,
                        position: at,
                        modifiers: Modifiers::default(),
                        click_count: 1,
                    }),
                    cx,
                );
            })
            .unwrap();
        self.cx.run_until_parked();
        self
    }

    /// Whether the left pane is outlined for files dragged over it.
    fn outlined(&mut self) -> bool {
        self.left_bounds("drop-outline").is_some()
    }

    /// The left pane's rows lit for files dragged over them.
    fn lit_for_drop(&mut self) -> Vec<usize> {
        (0..self.listed().len())
            .filter(|&ix| self.left_bounds(("drop-row", ix)).is_some())
            .collect()
    }

    /// Clicks row `ix` while holding `modifiers`.
    fn click(&mut self, ix: usize, modifiers: Modifiers) -> &mut Self {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.click_with_modifiers(("row", ix), modifiers, cx);
            })
            .unwrap();
        self.cx.run_until_parked();
        self
    }

    /// Starts dragging row `ix` with the mouse and returns the label the
    /// drag shows at the pointer; then lets go, inside the window.
    #[cfg(not(windows))]
    fn drag_label(&mut self, ix: usize) -> String {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                let at = window.find(("row", ix)).bounds().center();
                let to = at + point(px(40.), px(0.));
                let none = Modifiers::default();
                window.dispatch_event(
                    PlatformInput::MouseDown(MouseDownEvent {
                        button: MouseButton::Left,
                        position: at,
                        modifiers: none,
                        click_count: 1,
                        first_mouse: false,
                    }),
                    cx,
                );
                window.dispatch_event(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position: to,
                        pressed_button: Some(MouseButton::Left),
                        modifiers: none,
                    }),
                    cx,
                );
                window.render_frame(cx);
                let label = window
                    .try_find("drag-label")
                    .and_then(|l| l.label().map(str::to_owned))
                    .unwrap_or_default();
                window.dispatch_event(
                    PlatformInput::MouseUp(MouseUpEvent {
                        button: MouseButton::Left,
                        position: to,
                        modifiers: none,
                        click_count: 1,
                    }),
                    cx,
                );
                window.render_frame(cx);
                label
            })
            .unwrap()
    }

    /// The settings screen's rows as their labels say them, `Folders on top: on`.
    fn settings_rows(&mut self) -> Vec<String> {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                (0usize..)
                    .map_while(|ix| window.try_find(("setting", ix)))
                    .map(|row| row.label().unwrap_or_default().to_string())
                    .collect()
            })
            .unwrap()
    }

    /// The settings file's text; empty when there's none.
    fn settings_file(&self) -> String {
        fs::read_to_string(self.config.join("settings.toml")).unwrap_or_default()
    }

    /// Writes the settings file by hand, as an editor would.
    fn edit_settings(&self, text: &str) {
        fs::write(self.config.join("settings.toml"), text).unwrap();
    }

    /// Where the element with `id` is drawn; it must be.
    fn label_bounds(&mut self, id: impl Into<ElementId>) -> Bounds<Pixels> {
        let id = id.into();
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                window.find(id).bounds()
            })
            .unwrap()
    }

    /// What the shown commands' rows say, in order.
    fn key_rows(&mut self) -> Vec<String> {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                (0usize..200)
                    .filter_map(|ix| window.try_find(("key", ix)))
                    .map(|row| row.label().unwrap_or_default().to_string())
                    .collect()
            })
            .unwrap()
    }

    /// What the Keys page's fixed keys say, in order.
    fn fixed_rows(&mut self) -> Vec<String> {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                (0usize..300)
                    .filter_map(|ix| window.try_find(("fixed", ix)))
                    .map(|row| row.label().unwrap_or_default().to_string())
                    .collect()
            })
            .unwrap()
    }

    /// What the row of the command labelled `label` says; it must be shown.
    fn key_row(&mut self, label: &str) -> String {
        let rows = self.key_rows();
        rows.iter()
            .find(|row| row.starts_with(&format!("{label}: ")))
            .unwrap_or_else(|| panic!("no {label} in {rows:?}"))
            .clone()
    }

    /// The settings screen's hint at its keys; empty when there's none.
    fn settings_hint(&mut self) -> String {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                let hint = window.try_find("settings-hint")?;
                Some(hint.label().unwrap_or_default().to_string())
            })
            .unwrap()
            .unwrap_or_default()
    }

    /// How many commands the settings give their own keys.
    fn own_keys(&mut self) -> usize {
        self.cx.update(|cx| Store::get(cx).keys().len())
    }

    /// Clicks the left pane's header of column `col`: 0 Name, 1 Size, 2 Modified.
    fn click_header(&mut self, col: usize) -> &mut Self {
        let header = self.left_bounds(("sort-by", col)).expect("header shown");
        self.click_at(header.center())
    }

    /// What the left pane's header of column `col` says.
    fn header(&mut self, col: usize) -> String {
        self.left(("sort-by", col))
    }

    /// The left pane's item names in the order it lists them.
    fn listed(&mut self) -> Vec<String> {
        self.cx.update(|cx| {
            let (items, _) = self.pane.read(cx).viewable(cx).unwrap_or_default();
            items
                .iter()
                .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
                .collect()
        })
    }

    /// Every element with an id drawn in the window, by its id path, and
    /// where it's drawn. The paths read like `pane-note` or
    /// `settings/setting#0`, with the pane's view as `@7` where it matters.
    fn drawn(&mut self) -> HashMap<String, Bounds<Pixels>> {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                window
                    .elements()
                    .iter()
                    .map(|e| {
                        let path: Vec<String> = e
                            .path()
                            .iter()
                            .map(|id| match id {
                                ElementId::Name(name) => name.to_string(),
                                ElementId::NamedInteger(name, ix) => format!("{name}#{ix}"),
                                ElementId::Integer(ix) => ix.to_string(),
                                ElementId::View(view) => format!("@{}", view.as_u64()),
                                other => format!("{other:?}"),
                            })
                            // The window's frame, around everything.
                            .skip_while(|id| id != "root")
                            .skip(1)
                            .collect();
                        (path.join("/"), e.bounds())
                    })
                    .collect()
            })
            .unwrap()
    }

    /// The right pane's item names in the order it lists them.
    fn other_listed(&mut self) -> Vec<String> {
        self.cx.update(|cx| {
            let (items, _) = self.other_pane.read(cx).viewable(cx).unwrap_or_default();
            items
                .iter()
                .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
                .collect()
        })
    }

    /// The names of the rows shown as hidden items, in either pane.
    fn hidden_rows(&mut self) -> Vec<String> {
        self.rows_saying("hidden")
    }

    /// File names an operation would act on right now.
    fn targets(&mut self) -> Vec<String> {
        self.cx.update(|cx| {
            self.pane
                .read(cx)
                .targets(cx)
                .iter()
                .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
                .collect()
        })
    }
}

/// The events of the files at `paths` dragged in from another app to `at`.
fn hovering(paths: &[PathBuf], at: Point<Pixels>) -> [FileDropEvent; 2] {
    let paths = ExternalPaths(paths.iter().cloned().collect());
    [
        FileDropEvent::Entered {
            position: at,
            paths,
        },
        FileDropEvent::Pending { position: at },
    ]
}

/// The events of the files at `paths` dragged in from another app and dropped at `at`.
fn dropping(paths: &[PathBuf], at: Point<Pixels>) -> [FileDropEvent; 3] {
    let [entered, pending] = hovering(paths, at);
    [entered, pending, FileDropEvent::Submit { position: at }]
}

/// Cmd on a Mac, Ctrl elsewhere.
const SECONDARY: Modifiers = Modifiers {
    control: !cfg!(target_os = "macos"),
    alt: false,
    shift: false,
    platform: cfg!(target_os = "macos"),
    function: false,
};
const SHIFT: Modifiers = Modifiers {
    control: false,
    alt: false,
    shift: true,
    platform: false,
    function: false,
};
const NONE: Modifiers = Modifiers {
    control: false,
    alt: false,
    shift: false,
    platform: false,
    function: false,
};

/// The keys that go back and forward through a tab's history here.
const BACK: &str = if cfg!(target_os = "macos") {
    "cmd-["
} else {
    "alt-left"
};

const FORWARD: &str = if cfg!(target_os = "macos") {
    "cmd-]"
} else {
    "alt-right"
};

fn program(name: &str, default: bool) -> spud_platform::open_with::App {
    spud_platform::open_with::App {
        name: name.into(),
        id: format!("/Apps/{name}"),
        default,
    }
}

/// The bytes of a zip holding `items`, each a path inside it and its bytes.
fn zipped(items: &[(&str, &[u8])]) -> Vec<u8> {
    use std::io::Write as _;
    let mut zip = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
    for (name, data) in items {
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file(*name, options).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// Writes `dir/name`, a zip holding `items`, each a path inside it and its bytes.
fn zip_in(dir: &Path, name: &str, items: &[(&str, &[u8])]) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, zipped(items)).unwrap();
    path
}

/// A fresh empty folder.
fn empty_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("spud-pane-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// A focused pane inside `photos.zip`, which holds `a.txt` and `b.txt`,
/// with the cursor on `a.txt`.
fn inside_photos<'a>(cx: &'a mut TestAppContext, name: &str) -> Ui<'a> {
    let dir = empty_dir(name);
    zip_in(&dir, "photos.zip", &[("a.txt", b"a"), ("b.txt", b"b")]);
    let mut ui = Ui::open_in(cx, dir);
    ui.press("enter");
    ui
}

/// A pane whose `a.txt` says "new", with an `a.txt` saying "old file" in the right pane.
fn clash<'a>(cx: &'a mut TestAppContext, name: &str) -> Ui<'a> {
    let ui = Ui::open(cx, name);
    fs::write(ui.dir.join("a.txt"), "new").unwrap();
    fs::write(ui.other.join("a.txt"), "old file").unwrap();
    ui
}

fn set_modified(path: &Path, time: std::time::SystemTime) {
    let file = fs::File::options().write(true).open(path).unwrap();
    file.set_modified(time).unwrap();
}

/// A [`sample_dir`] whose files differ in size: `b.txt` 3 bytes, `c.txt` 2,
/// `a.txt` 1, `d.txt` and `e.txt` empty.
fn sized_dir(name: &str) -> PathBuf {
    let dir = sample_dir(name);
    for (file, size) in [("a.txt", 1), ("b.txt", 3), ("c.txt", 2)] {
        fs::write(dir.join(file), "x".repeat(size)).unwrap();
    }
    dir
}

/// `key`, in GPUI's spelling, as spud shows it.
fn shown_key(key: &'static str) -> String {
    gpui_kit::component::kbd::Kbd::format(&Keystroke::parse(key).unwrap())
}

/// The left pane on a fresh sample folder, with `keys` as the settings file's [keys] table.
fn with_keys<'a>(cx: &'a mut TestAppContext, name: &str, keys: &str) -> Ui<'a> {
    Ui::open_in_set(cx, sample_dir(name), &format!("[keys]\n{keys}\n"))
}

/// The elements drawn now whose height doesn't grow by 20/12 when the
/// text size goes from 12 to 20 with the zoom keys, with their heights.
fn unscaled(ui: &mut Ui) -> Vec<String> {
    let before = ui.press("secondary-0").drawn();
    ui.press(
        "secondary-= secondary-= secondary-= secondary-= secondary-= secondary-= secondary-= \
         secondary-=",
    );
    assert!(ui.settings_file().contains("text_size = 20"));
    let after = ui.drawn();
    assert!(
        after.len() >= before.len() * 2 / 3,
        "{} drawn of {}",
        after.len(),
        before.len()
    );
    let mut unscaled: Vec<String> = before
        .iter()
        // The title bar stays the height of the window's own buttons, and what fills the
        // window's height (the lists, the viewer) is as tall as the window, not the text.
        .filter(|(path, b)| {
            b.size.height > px(0.) && b.size.height < px(120.) && !path.contains("title-bar")
        })
        .filter_map(|(path, b)| {
            let a = after.get(path)?;
            let wanted = b.size.height * (20. / 12.);
            let tail = path.rsplit('/').take(3).collect::<Vec<_>>();
            // Layout snaps to whole pixels, so a row far down can be a pixel and a bit off.
            ((a.size.height - wanted).abs() > px(2.)).then(|| {
                format!(
                    "{}: {} -> {}",
                    tail.join(" < "),
                    b.size.height,
                    a.size.height
                )
            })
        })
        .collect();
    unscaled.sort();
    unscaled
}

/// Stand-in drives at folders called `names` in `dir`, made for the
/// test, so going to one really goes there.
fn drives_in(dir: &Path, names: &[&str]) -> Vec<Volume> {
    names
        .iter()
        .map(|name| {
            let root = dir.join(name);
            fs::create_dir_all(&root).unwrap();
            Volume {
                root,
                letter: None,
                name: (*name).into(),
                kind: Kind::External,
                file_system: Some("exfat".into()),
                offline: false,
                device: None,
                mounted: true,
            }
        })
        .collect()
}

/// A `[bookmarks]` table listing each `(name, folder)`.
fn bookmarks_table(bookmarks: &[(&str, &Path)]) -> String {
    let lines: String = bookmarks
        .iter()
        .map(|(name, dir)| format!("\"{name}\" = {}\n", toml_path(dir)))
        .collect();
    format!("[bookmarks]\n{lines}")
}

impl Ui<'_> {
    /// The rows of the open Open with picker.
    fn app_rows(&mut self) -> Vec<String> {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                (0usize..)
                    .map_while(|ix| window.try_find(("app", ix)))
                    .map(|row| row.label().unwrap_or_default().to_string())
                    .collect()
            })
            .unwrap()
    }

    /// The rows of the open drive picker.
    fn drive_rows(&mut self) -> Vec<String> {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                (0usize..)
                    .map_while(|ix| window.try_find(("drive", ix)))
                    .map(|row| row.label().unwrap_or_default().to_string())
                    .collect()
            })
            .unwrap()
    }

    /// Lets a second pass, the drive picker's wait between listings.
    fn tick(&mut self) -> &mut Self {
        self.cx.executor().advance_clock(Duration::from_secs(1));
        self.cx.run_until_parked();
        self
    }

    /// What the icons before the left pane's first eight names say they are; empty
    /// for a row without one.
    fn icons(&mut self) -> Vec<String> {
        (0..8usize).map(|row| self.left(("icon", row))).collect()
    }

    /// Goes to `dir` in the left pane, as a step in its history.
    fn go(&mut self, dir: &Path) -> &mut Self {
        let dir = dir.to_path_buf();
        self.pane
            .update(self.cx, |pane, cx| pane.go_to_place(dir, false, cx));
        self.wait()
    }

    /// Waits until the finder's count line reads `count`.
    fn counts(&mut self, count: &str) -> bool {
        self.until(|ui| ui.label_of("finder-count") == count)
    }
}

/// `path` as a settings file can give it on any OS: a literal string.
fn toml_path(path: &Path) -> String {
    format!("'{}'", path.display())
}
