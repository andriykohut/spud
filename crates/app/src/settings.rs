//! The settings spud runs with. They're read from the settings file at
//! start and again whenever anything changes that file, so a hand edit
//! applies at once; the settings screen changes them through [`Store::set`],
//! which writes the file. Views read them from the [`Store`] global and
//! observe it to follow changes.

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::mpsc,
    time::Duration,
};

use futures::StreamExt as _;
use gpui_kit::*;
use spud_core::{
    Sort,
    i18n::error_text,
    settings::{
        self as core, DEFAULT_SORT, FOLDERS_ON_TOP, KeySet, Problem, REOPEN, Setting, Settings,
        TABS, Value,
    },
    state::{self, Start, State},
    t,
};

/// How long the store waits after the file changes, for the rest of an
/// editor's save, before reading it.
const SETTLE: Duration = Duration::from_millis(100);

/// The file's name in the settings folder.
pub const FILE: &str = "settings.toml";

/// The settings and what's wrong with their file.
pub struct Store {
    pub settings: Settings,
    /// The settings file; `None` when the OS has no place for it.
    pub file: Option<PathBuf>,
    /// Why the file can't be read or written. Until it's fixed nothing in
    /// it applies and nothing writes it; changes made in spud apply unsaved.
    pub broken: Option<String>,
    /// Lines of the file that didn't apply, and why.
    pub problems: Vec<String>,
    /// Keeps the threads watching the settings folders running.
    _watches: Vec<mpsc::Sender<PathBuf>>,
    _reload: Task<()>,
}

impl Global for Store {}

impl Store {
    /// Reads the settings file in `dir` into the app's global store and
    /// keeps reading it whenever anything in `dir`, or in the folder a linked
    /// settings file is in, changes; they're watched as a pane's folder is.
    /// Creates `dir` if it's missing, so a file made there later is noticed;
    /// when `dir` is `None` or can't be made, the settings stay as read.
    pub fn init(dir: Option<PathBuf>, cx: &mut App) {
        let file = dir.as_ref().map(|d| d.join(FILE));
        let (changed, mut changes) = futures::channel::mpsc::unbounded();
        let mut folders = Vec::new();
        if let Some(dir) = dir.as_ref().filter(|dir| fs::create_dir_all(dir).is_ok()) {
            folders.push(dir.clone());
            // A settings file linked from a dotfiles folder changes over there.
            let linked = dir.join(FILE).canonicalize().ok();
            if let Some(linked) = linked.as_ref().and_then(|t| t.parent())
                && dir.canonicalize().is_ok_and(|dir| linked != dir)
            {
                folders.push(linked.to_path_buf());
            }
        }
        let watches = folders
            .into_iter()
            .map(|folder| {
                let (watching, dirs) = mpsc::channel();
                watching.send(folder).ok();
                let changed = changed.clone();
                std::thread::spawn(move || crate::watch::watch(dirs, changed));
                watching
            })
            .collect();
        let reload = cx.spawn(async move |cx| {
            while changes.next().await.is_some() {
                cx.background_executor().timer(SETTLE).await;
                while changes.try_recv().is_ok() {}
                cx.update(|cx| cx.update_global::<Store, _>(|store, cx| store.read(cx)));
            }
        });
        let mut store = Store {
            settings: Settings::default(),
            file,
            broken: None,
            problems: Vec::new(),
            _watches: watches,
            _reload: reload,
        };
        store.read(cx);
        cx.set_global(store);
    }

    /// The settings spud runs with.
    pub fn get(cx: &App) -> &Settings {
        &cx.global::<Store>().settings
    }

    /// Reads the file again; a missing file means every setting at its default.
    pub(crate) fn read(&mut self, cx: &App) {
        let Some(file) = &self.file else {
            return;
        };
        let text = match fs::read_to_string(file) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
            Err(e) => {
                self.broken = Some(format!("{FILE}: {}", error_text(&e)));
                return;
            }
        };
        let installed = |font: &str| crate::fonts::installed(font, cx.text_system());
        match Settings::load(&text, &self.settings, &installed) {
            Ok((settings, mut problems)) => {
                for set in [KeySet::Default, KeySet::Vim] {
                    for unknown in settings
                        .keys_in(set)
                        .iter()
                        .filter(|k| crate::keys::command(set, &k.command).is_none())
                    {
                        problems.push(Problem {
                            line: unknown.line,
                            message: t!(
                                "setting-not-command",
                                name = format!("{}.{}", set.table(), unknown.command)
                            ),
                        });
                    }
                }
                problems.sort_by_key(|p| p.line);
                self.settings = settings;
                self.problems = problems.iter().map(|p| format!("{FILE} {p}")).collect();
                self.broken = None;
            }
            Err(problem) => self.broken = Some(format!("{FILE} {problem}")),
        }
    }

    /// Sets `setting` to `value` and writes it to the file, unless the file
    /// is broken, in which case it applies unsaved.
    pub fn set(setting: &Setting, value: Value, cx: &mut App) {
        cx.update_global::<Store, _>(|store, _| {
            store.settings.set(setting, value.clone());
            store.save(|text| core::write(text, setting, value));
        });
    }

    /// Gives `command` the keys `written` in the set of keys that's on, as
    /// the file writes them, or with `None` its default keys back, and
    /// writes that to the file, unless the file is broken, in which case it
    /// applies unsaved.
    pub fn set_keys(command: &str, written: Option<&[String]>, cx: &mut App) {
        cx.update_global::<Store, _>(|store, _| {
            store.settings.set_keys(command, written);
            let set = store.settings.key_set();
            store.save(|text| core::write_keys(text, set, command, written));
        });
    }

    /// Lists `dir` as bookmark `name` after the others, or with `None` takes
    /// bookmark `name` out, and writes that to the file, unless the file is
    /// broken, in which case it applies unsaved. Whether it was written.
    pub fn set_bookmark(name: &str, dir: Option<&Path>, cx: &mut App) -> bool {
        cx.update_global::<Store, _>(|store, _| {
            store.settings.set_bookmark(name, dir);
            store.save(|text| core::write_bookmark(text, name, dir));
            store.broken.is_none()
        })
    }

    /// Writes the file as `edit` changes its text, unless it's broken;
    /// a file that can't be changed or written is broken from then on.
    fn save(&mut self, edit: impl FnOnce(&str) -> Result<String, Problem>) {
        if self.broken.is_some() {
            return;
        }
        let Some(file) = &self.file else {
            return;
        };
        let text = fs::read_to_string(file).unwrap_or_default();
        let written = edit(&text)
            .map_err(|problem| format!("{FILE} {problem}"))
            .and_then(|text| {
                fs::write(file, text).map_err(|e| format!("{FILE}: {}", error_text(&e)))
            });
        if let Err(why) = written {
            self.broken = Some(why);
        }
    }

    /// The settings file, made with its header line first if it isn't there yet.
    ///
    /// # Errors
    ///
    /// When the OS has no place for it or it can't be made.
    pub fn file_made(cx: &App) -> io::Result<PathBuf> {
        let file =
            cx.global::<Store>().file.clone().ok_or_else(|| {
                io::Error::new(io::ErrorKind::NotFound, t!("settings-os-no-place"))
            })?;
        if !file.exists() {
            fs::write(&file, core::HEADER)?;
        }
        Ok(file)
    }
}

/// How spud starts with the folders given on the command line, `args`: as
/// it was left, from `state_file`, when the settings say to reopen, else in
/// `cwd` with the default sort. The hidden update notice comes from
/// `state_file` either way. A state file that's missing or can't be read
/// counts as nothing remembered.
pub fn start(args: &[PathBuf], cwd: &Path, state_file: Option<&Path>, cx: &App) -> Start {
    let settings = Store::get(cx);
    let saved = state_file
        .and_then(|file| fs::read_to_string(file).ok())
        .and_then(|text| State::read(&text));
    let hidden_update = saved.as_ref().and_then(|state| state.hidden_update.clone());
    let remembered = saved.filter(|_| settings.switch(&REOPEN));
    let default_sort = Sort::from_name(settings.choice(&DEFAULT_SORT))
        .unwrap_or_default()
        .with_folders_first(settings.switch(&FOLDERS_ON_TOP));
    Start {
        hidden_update,
        ..state::start(args, remembered, default_sort, cwd, settings.switch(&TABS))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;
    // `gpui_kit::*` brings GPUI's `test` macro into scope; the expansion of
    // `#[gpui_kit::test]` needs the built-in `#[test]` instead.
    use ::core::prelude::v1::test;

    #[gpui_kit::test]
    fn the_folders_above_the_settings_folder_can_be_renamed(cx: &mut TestAppContext) {
        // The watch threads wake the store from outside the test's scheduler.
        cx.executor().allow_parking();
        let root = std::env::temp_dir().join(format!("spud-settings-{}-above", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let dir = root.join("a").join("spud");
        cx.update(|cx| Store::init(Some(dir.clone()), cx));
        // A hand edit that applies shows the folder is being watched.
        fs::write(dir.join(FILE), "[files]\nfolders_on_top = false\n").unwrap();
        let start = Instant::now();
        while cx.read(|cx| Store::get(cx).switch(&FOLDERS_ON_TOP)) {
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "the edit never applied"
            );
            cx.executor().advance_clock(SETTLE);
            cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(20));
        }
        fs::rename(root.join("a"), root.join("b")).unwrap();
        fs::remove_dir_all(root).unwrap();
    }
}
