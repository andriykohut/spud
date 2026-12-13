//! What spud remembers between launches, so it can reopen as it was left:
//! the window's place, which pane had the focus, and each pane's tabs, each
//! with its folder, order and cursor item; and the release whose update
//! notice the user hid, which holds even when spud doesn't reopen as it was
//! left. It lives in its own file, apart from the settings,
//! because it's spud's to write and nobody's to edit. A state file that
//! can't be read counts as none: spud starts fresh.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use toml_edit::{ArrayOfTables, DocumentMut, Item, Table, TableLike};

use crate::{Sort, archive::Format};

/// Everything remembered.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct State {
    pub window: Option<Place>,
    /// 0 for the left pane, 1 for the right.
    pub focused: usize,
    pub panes: [Option<PaneTabs>; 2],
    /// The release whose update notice the user hid (`0.3.0`, without the
    /// tag's `v`); `None` when none is hidden.
    pub hidden_update: Option<String>,
}

/// One pane's tabs as they were left: never empty, and `shown` is one of them.
#[derive(Debug, Clone, PartialEq)]
pub struct PaneTabs {
    pub tabs: Vec<PaneState>,
    pub shown: usize,
}

/// Where the window was, in the coordinates GPUI gives.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub maximized: bool,
    /// The screen it was on, by the id the OS gives it.
    pub display: Option<String>,
}

/// One tab of a pane as it was left.
#[derive(Debug, Clone, PartialEq)]
pub struct PaneState {
    pub dir: PathBuf,
    pub sort: Sort,
    pub cursor: Option<Cursor>,
}

/// The cursor's item: its name, and its row for when that name is gone.
#[derive(Debug, Clone, PartialEq)]
pub struct Cursor {
    pub name: String,
    pub row: usize,
}

impl State {
    /// The state written as `text`, or `None` when it can't be read.
    pub fn read(text: &str) -> Option<State> {
        let doc: DocumentMut = text.parse().ok()?;
        let window = match doc.get("window") {
            None => None,
            Some(item) => {
                let number = |key| {
                    let item = item.get(key)?;
                    item.as_float()
                        .or_else(|| item.as_integer().map(|n| n as f64))
                };
                Some(Place {
                    x: number("x")? as f32,
                    y: number("y")? as f32,
                    width: number("width")? as f32,
                    height: number("height")? as f32,
                    maximized: item.get("maximized")?.as_bool()?,
                    display: match item.get("display") {
                        Some(display) => Some(display.as_str()?.to_owned()),
                        None => None,
                    },
                })
            }
        };
        let tab = |table: &dyn TableLike| -> Option<PaneState> {
            let cursor = match (table.get("cursor"), table.get("cursor_row")) {
                (Some(name), Some(row)) => Some(Cursor {
                    name: name.as_str()?.to_owned(),
                    row: usize::try_from(row.as_integer()?).ok()?,
                }),
                _ => None,
            };
            Some(PaneState {
                dir: PathBuf::from(table.get("dir")?.as_str()?),
                sort: Sort::from_name(table.get("sort")?.as_str()?)?,
                cursor,
            })
        };
        let pane = |key| -> Option<Option<PaneTabs>> {
            let Some(item) = doc.get(key) else {
                return Some(None);
            };
            // A file written before tabs holds the pane's one folder in the pane's own table.
            if item.get("dir").is_some() {
                return Some(Some(PaneTabs {
                    tabs: vec![tab(item.as_table_like()?)?],
                    shown: 0,
                }));
            }
            let tabs = item
                .get("tabs")?
                .as_array_of_tables()?
                .iter()
                .map(|table| tab(table))
                .collect::<Option<Vec<_>>>()?;
            let shown = usize::try_from(item.get("shown")?.as_integer()?).ok()?;
            (shown < tabs.len()).then_some(Some(PaneTabs { tabs, shown }))
        };
        let focused = match doc.get("focused") {
            Some(item) => usize::try_from(item.as_integer()?).ok()?.min(1),
            None => 0,
        };
        // A value that isn't text hides nothing rather than losing the rest of the state.
        let hidden_update = doc
            .get("hidden_update")
            .and_then(|item| Some(item.as_str()?.to_owned()));
        Some(State {
            window,
            focused,
            panes: [pane("left")?, pane("right")?],
            hidden_update,
        })
    }

    /// The state as the state file holds it.
    pub fn write(&self) -> String {
        let mut doc = DocumentMut::new();
        doc.insert("focused", toml_edit::value(self.focused as i64));
        if let Some(version) = &self.hidden_update {
            doc.insert("hidden_update", toml_edit::value(version.as_str()));
        }
        if let Some(place) = &self.window {
            let mut table = Table::new();
            table.insert("x", toml_edit::value(f64::from(place.x)));
            table.insert("y", toml_edit::value(f64::from(place.y)));
            table.insert("width", toml_edit::value(f64::from(place.width)));
            table.insert("height", toml_edit::value(f64::from(place.height)));
            table.insert("maximized", toml_edit::value(place.maximized));
            if let Some(display) = &place.display {
                table.insert("display", toml_edit::value(display.as_str()));
            }
            doc.insert("window", Item::Table(table));
        }
        for (key, pane) in ["left", "right"].into_iter().zip(&self.panes) {
            let Some(pane) = pane else {
                continue;
            };
            let mut tabs = ArrayOfTables::new();
            for tab in &pane.tabs {
                let mut table = Table::new();
                // shortcut: a folder whose name isn't valid UTF-8 is written mangled and reopens
                // at its nearest parent that is.
                table.insert("dir", toml_edit::value(tab.dir.to_string_lossy().as_ref()));
                table.insert("sort", toml_edit::value(tab.sort.name()));
                if let Some(cursor) = &tab.cursor {
                    table.insert("cursor", toml_edit::value(cursor.name.as_str()));
                    table.insert("cursor_row", toml_edit::value(cursor.row as i64));
                }
                tabs.push(table);
            }
            let mut table = Table::new();
            table.insert("shown", toml_edit::value(pane.shown as i64));
            table.insert("tabs", Item::ArrayOfTables(tabs));
            doc.insert(key, Item::Table(table));
        }
        doc.to_string()
    }
}

/// How spud starts: each pane's tabs, each with its folder, order and cursor
/// item, the pane with the focus, the window's place and the release whose
/// update notice is hidden.
#[derive(Debug, Clone, PartialEq)]
pub struct Start {
    pub panes: [PaneTabs; 2],
    pub focused: usize,
    pub window: Option<Place>,
    /// As [`State::hidden_update`].
    pub hidden_update: Option<String>,
}

/// The folder spud counts as the one it was started in: `cwd`, or the home
/// folder when `cwd` is the root `/`, which is where macOS starts an app
/// opened from Finder, the Dock or Launchpad. A terminal started in `/` gets
/// the home folder too. Returns `cwd` when the home folder is unknown.
pub fn launch_folder(cwd: PathBuf) -> PathBuf {
    if cwd == Path::new("/") {
        return std::env::home_dir().unwrap_or(cwd);
    }
    cwd
}

/// The arguments that name folders, from `args` without the program's name:
/// all of them, but on macOS the `-psn_…` process serial number that Launch
/// Services can add when it starts an app, as on the first launch of a
/// downloaded app the user has let open.
pub fn folder_args(args: impl IntoIterator<Item = OsString>) -> Vec<OsString> {
    args.into_iter()
        .filter(|arg| {
            !(cfg!(target_os = "macos") && arg.to_str().is_some_and(|a| a.starts_with("-psn_")))
        })
        .collect()
}

/// How spud starts from the folders given on the command line, `args`, and
/// what it `remembered` (`None` when it shouldn't reopen where it was left),
/// with `tabs` on or off.
///
/// An empty argument, as a script's unset variable gives, names no folder;
/// one folder given counts for the left pane, and the right pane shows it too
/// only when it remembers nothing. With tabs on, a pane keeps its remembered
/// tabs and shows the folder given for it: the tab already on that folder, or
/// a new last tab. With tabs off, a pane reopens with only the tab it showed,
/// and a folder given takes that tab's place. A folder given keeps the order
/// of the tab that was shown. Only the tab shown at launch is looked for:
/// when its folder is gone it opens at its nearest existing parent, or the
/// home folder, without its cursor item; the other tabs are kept as they
/// were and looked for when shown. Without either, a pane starts in `cwd`.
/// Panes start in `default_sort` unless they remember theirs, which takes
/// the default's folders-first. Every tab left inside an archive, as told by
/// the names along its folder's path, reopens in the folder holding the
/// outermost archive, with the cursor on that archive.
pub fn start(
    args: &[PathBuf],
    remembered: Option<State>,
    default_sort: Sort,
    cwd: &Path,
    tabs: bool,
) -> Start {
    let state = remembered.unwrap_or_default();
    let [left, right] = state.panes;
    let given =
        [args.first(), args.get(1)].map(|arg| arg.filter(|dir| !dir.as_os_str().is_empty()));
    // The right pane follows a lone folder given only when it remembers nothing of its own.
    let fallback = [
        cwd.to_path_buf(),
        given[0].map_or_else(|| cwd.to_path_buf(), Clone::clone),
    ];
    let panes = [(left, 0), (right, 1)].map(|(remembered, ix)| {
        let Some(mut pane) = remembered else {
            return PaneTabs {
                tabs: vec![PaneState {
                    dir: given[ix].unwrap_or(&fallback[ix]).clone(),
                    sort: default_sort,
                    cursor: None,
                }],
                shown: 0,
            };
        };
        if !tabs {
            pane.tabs = vec![pane.tabs.swap_remove(pane.shown)];
            pane.shown = 0;
        }
        for tab in &mut pane.tabs {
            tab.sort = tab.sort.with_folders_first(default_sort.folders_first);
            // A tab inside an archive is told by its folder's names alone, so launch never reads
            // an archive, asks for its password or waits on a drive.
            // shortcut: a real folder named like an archive reopens a level up, on that folder;
            // look at the disk here if that bothers anyone.
            let archive = tab.dir.ancestors().filter(|part| {
                part.file_name()
                    .is_some_and(|name| Format::of(&name.to_string_lossy()).is_some())
            });
            if let Some(archive) = archive.last()
                && let (Some(folder), Some(name)) = (archive.parent(), archive.file_name())
            {
                tab.cursor = Some(Cursor {
                    name: name.to_string_lossy().into_owned(),
                    row: 0,
                });
                tab.dir = folder.to_path_buf();
            }
        }
        let Some(dir) = given[ix] else {
            // Only the shown tab's folder is looked for now, so a drive that's gone holds up
            // the launch once; the others are looked for when they're shown.
            let tab = &mut pane.tabs[pane.shown];
            let dir = existing(&tab.dir, cwd);
            if dir != tab.dir {
                (tab.dir, tab.cursor) = (dir, None);
            }
            return pane;
        };
        let new = PaneState {
            dir: dir.clone(),
            sort: pane.tabs[pane.shown].sort,
            cursor: None,
        };
        if !tabs {
            pane.tabs = vec![new];
        } else if let Some(on_it) = pane.tabs.iter().position(|t| same_folder(&t.dir, dir)) {
            pane.shown = on_it;
        } else {
            pane.tabs.push(new);
            pane.shown = pane.tabs.len() - 1;
        }
        pane
    });
    Start {
        panes,
        focused: state.focused,
        window: state.window,
        hidden_update: state.hidden_update,
    }
}

/// Whether `a` and `b` name the same folder: on Windows, whatever the case of
/// their letters.
fn same_folder(a: &Path, b: &Path) -> bool {
    if !cfg!(windows) {
        return a == b;
    }
    // shortcut: a Windows folder marked case-sensitive (as WSL can) that holds two names
    // differing only in case counts them as one; read the folder's flag if that matters.
    let folded = |path: &Path| {
        path.components()
            .map(|part| part.as_os_str().to_string_lossy().to_uppercase())
            .collect::<Vec<_>>()
    };
    folded(a) == folded(b)
}

/// `dir`, or its nearest parent that exists, or the home folder, or `cwd`.
fn existing(dir: &Path, cwd: &Path) -> PathBuf {
    dir.ancestors()
        .find(|a| a.is_dir())
        .map(Path::to_path_buf)
        .or_else(std::env::home_dir)
        .unwrap_or_else(|| cwd.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SortBy;
    use std::fs;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("spud-state-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("a")).unwrap();
        fs::create_dir_all(dir.join("b")).unwrap();
        dir
    }

    fn pane(dir: &Path, sort: Sort, cursor: Option<(&str, usize)>) -> PaneState {
        PaneState {
            dir: dir.to_path_buf(),
            sort,
            cursor: cursor.map(|(name, row)| Cursor {
                name: name.into(),
                row,
            }),
        }
    }

    fn one(pane: PaneState) -> PaneTabs {
        PaneTabs {
            tabs: vec![pane],
            shown: 0,
        }
    }

    /// A state whose left pane remembers a tab on each of `dirs` in size
    /// order, showing `shown`, and whose right pane remembers `/right`.
    fn remembered_tabs(dirs: &[&Path], shown: usize) -> State {
        State {
            window: None,
            focused: 0,
            panes: [
                Some(PaneTabs {
                    tabs: dirs
                        .iter()
                        .map(|dir| pane(dir, Sort::by(SortBy::Size), None))
                        .collect(),
                    shown,
                }),
                Some(one(pane(Path::new("/right"), Sort::default(), None))),
            ],
            hidden_update: None,
        }
    }

    fn dirs(pane: &PaneTabs) -> Vec<PathBuf> {
        pane.tabs.iter().map(|t| t.dir.clone()).collect()
    }

    fn remembered(dir: &Path) -> State {
        State {
            window: Some(Place {
                x: 10.0,
                y: 20.5,
                width: 1000.0,
                height: 700.0,
                maximized: true,
                display: Some("ABC-123".into()),
            }),
            focused: 1,
            panes: [
                Some(one(pane(
                    &dir.join("a"),
                    Sort::by(SortBy::Size),
                    Some(("x.txt", 3)),
                ))),
                Some(one(pane(
                    &dir.join("b"),
                    Sort::default().reversed(),
                    Some(("y.txt", 0)),
                ))),
            ],
            hidden_update: None,
        }
    }

    #[test]
    fn state_reads_back_as_it_was_written() {
        let state = remembered(Path::new("/some/where"));

        assert_eq!(State::read(&state.write()), Some(state));
    }

    #[test]
    fn a_state_without_window_or_cursors_reads_back_too() {
        let state = State {
            window: None,
            focused: 0,
            panes: [
                Some(one(pane(Path::new("/x"), Sort::default(), None))),
                None,
            ],
            hidden_update: None,
        };

        assert_eq!(State::read(&state.write()), Some(state));
    }

    #[test]
    fn a_hidden_update_reads_back_as_it_was_written() {
        let state = State {
            hidden_update: Some("0.3.0".into()),
            ..remembered(Path::new("/some/where"))
        };

        assert!(state.write().contains("hidden_update = \"0.3.0\""));
        assert_eq!(State::read(&state.write()), Some(state));
    }

    #[test]
    fn a_hidden_update_that_isnt_text_hides_nothing() {
        let state = remembered(Path::new("/some/where"));

        // Top-level keys come before the tables.
        assert_eq!(
            State::read(&format!("hidden_update = 5\n{}", state.write())),
            Some(state)
        );
    }

    #[test]
    fn start_carries_the_hidden_update() {
        let state = State {
            hidden_update: Some("0.3.0".into()),
            ..remembered(Path::new("/some/where"))
        };

        let start = start(&[], Some(state), Sort::default(), Path::new("/"), true);

        assert_eq!(start.hidden_update.as_deref(), Some("0.3.0"));
    }

    #[test]
    fn a_state_file_that_cant_be_read_counts_as_none() {
        assert_eq!(State::read("[left\n"), None);
        assert_eq!(State::read("[left]\ndir = 3\n"), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn launch_services_process_numbers_are_not_folders() {
        let args = ["-psn_0_1234567", "/Users/a b"].map(OsString::from);
        assert_eq!(folder_args(args), [OsString::from("/Users/a b")]);
    }

    #[test]
    fn every_other_argument_names_a_folder() {
        let args = ["-psn", "", "/tmp"].map(OsString::from);
        assert_eq!(folder_args(args.clone()), args);
    }

    #[test]
    fn a_start_at_the_root_opens_the_home_folder() {
        assert_eq!(
            launch_folder(PathBuf::from("/")),
            std::env::home_dir().unwrap()
        );
    }

    #[test]
    fn a_start_anywhere_else_keeps_its_folder() {
        let dir = std::env::temp_dir();
        assert_eq!(launch_folder(dir.clone()), dir);
    }

    #[test]
    fn with_nothing_remembered_both_panes_start_in_the_launch_folder() {
        let cwd = Path::new("/launched/here");
        let sort = Sort::by(SortBy::Modified);

        let start = start(&[], None, sort, cwd, true);

        assert_eq!(
            start.panes,
            [one(pane(cwd, sort, None)), one(pane(cwd, sort, None))]
        );
        assert_eq!((start.focused, start.window), (0, None));
    }

    #[test]
    fn spud_reopens_as_it_was_left() {
        let dir = scratch("reopen");
        let state = remembered(&dir);

        let start = start(
            &[],
            Some(state.clone()),
            Sort::default(),
            Path::new("/elsewhere"),
            true,
        );

        assert_eq!(start.panes, state.panes.map(Option::unwrap));
        assert_eq!(start.focused, 1);
        assert_eq!(start.window, state.window);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn one_folder_given_opens_the_left_pane_there_in_its_remembered_order() {
        let dir = scratch("one-arg");
        let given = dir.join("given");

        let start = start(
            std::slice::from_ref(&given),
            Some(remembered(&dir)),
            Sort::default(),
            &dir,
            false,
        );

        assert_eq!(
            start.panes[0],
            one(pane(&given, Sort::by(SortBy::Size), None))
        );
        assert_eq!(start.panes[1], remembered(&dir).panes[1].clone().unwrap());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn one_folder_given_with_nothing_remembered_opens_both_panes_there() {
        let given = PathBuf::from("/given");

        let start = start(
            std::slice::from_ref(&given),
            None,
            Sort::default(),
            Path::new("/cwd"),
            true,
        );

        assert_eq!(dirs(&start.panes[0]), std::slice::from_ref(&given));
        assert_eq!(dirs(&start.panes[1]), [given]);
    }

    #[test]
    fn an_empty_argument_names_no_folder() {
        let cwd = Path::new("/cwd");
        let args = [PathBuf::new(), PathBuf::from("/two")];

        let both = start(&args, None, Sort::default(), cwd, true);
        let only_empty = start(&args[..1], None, Sort::default(), cwd, true);

        assert_eq!(dirs(&both.panes[0]), [cwd]);
        assert_eq!(dirs(&both.panes[1]), [args[1].clone()]);
        assert_eq!(only_empty.panes.map(|p| dirs(&p)), [[cwd], [cwd]]);
    }

    #[test]
    fn two_folders_given_win_for_both_panes() {
        let dir = scratch("two-args");
        let args = [PathBuf::from("/one"), PathBuf::from("/two")];

        let start = start(&args, Some(remembered(&dir)), Sort::default(), &dir, false);

        assert_eq!(
            start.panes[0],
            one(pane(&args[0], Sort::by(SortBy::Size), None))
        );
        assert_eq!(
            start.panes[1],
            one(pane(&args[1], Sort::default().reversed(), None))
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_remembered_folder_thats_gone_reopens_at_its_nearest_parent() {
        let dir = scratch("gone");
        let mut state = remembered(&dir);
        state.panes[0].as_mut().unwrap().tabs[0].dir = dir.join("a").join("gone").join("deeper");

        let start = start(&[], Some(state), Sort::default(), Path::new("/cwd"), true);

        assert_eq!(dirs(&start.panes[0]), [dir.join("a")]);
        assert_eq!(
            start.panes[0].tabs[0].cursor, None,
            "the cursor item was in the gone folder"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_remembered_order_takes_the_folders_first_setting() {
        let dir = scratch("folders-first");

        let mixed = Sort::default().with_folders_first(false);
        let start = start(&[], Some(remembered(&dir)), mixed, Path::new("/cwd"), true);

        assert!(!start.panes[0].tabs[0].sort.folders_first);
        assert_eq!(start.panes[0].tabs[0].sort.by, SortBy::Size);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn tabs_read_back_as_they_were_written() {
        let state = State {
            window: None,
            focused: 1,
            panes: [
                Some(PaneTabs {
                    tabs: vec![
                        pane(Path::new("/a"), Sort::default(), Some(("x.txt", 3))),
                        pane(Path::new("/b"), Sort::by(SortBy::Size), None),
                    ],
                    shown: 1,
                }),
                Some(one(pane(Path::new("/c"), Sort::default(), None))),
            ],
            hidden_update: None,
        };

        assert_eq!(State::read(&state.write()), Some(state));
    }

    #[test]
    fn an_old_state_file_reads_as_one_tab_per_pane() {
        let text = r#"
            focused = 0
            [left]
            dir = '/a'
            sort = "name"
            cursor = "x"
            cursor_row = 2
            [right]
            dir = '/b'
            sort = "name"
        "#;

        let state = State::read(text).unwrap();

        assert_eq!(
            state.panes,
            [
                Some(one(pane(Path::new("/a"), Sort::default(), Some(("x", 2))))),
                Some(one(pane(Path::new("/b"), Sort::default(), None))),
            ]
        );
    }

    #[test]
    fn a_broken_tab_list_counts_as_nothing_remembered() {
        for text in [
            "[left]\nshown = 2\n[[left.tabs]]\ndir = '/a'\nsort = \"name\"\n",
            "[left]\nshown = 0\ntabs = []\n",
            "[left]\nshown = 0\n[[left.tabs]]\nsort = \"name\"\n",
            "[left]\n[[left.tabs]]\ndir = '/a'\nsort = \"name\"\n",
        ] {
            assert_eq!(State::read(text), None, "{text}");
        }
    }

    #[test]
    fn a_folder_given_opens_in_a_new_tab_after_the_remembered_ones() {
        let dir = scratch("given-tab");
        let (a, b, c) = (dir.join("a"), dir.join("b"), dir.join("c"));
        let remembered = remembered_tabs(&[&a, &b], 0);

        let start = start(
            std::slice::from_ref(&c),
            Some(remembered),
            Sort::default(),
            &dir,
            true,
        );

        assert_eq!(dirs(&start.panes[0]), [a, b, c.clone()]);
        assert_eq!(start.panes[0].shown, 2);
        assert_eq!(
            start.panes[0].tabs[2],
            pane(&c, Sort::by(SortBy::Size), None),
            "the new tab takes the shown tab's order"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_folder_given_that_a_tab_is_on_shows_that_tab() {
        let dir = scratch("given-shown");
        let (a, b) = (dir.join("a"), dir.join("b"));
        let remembered = remembered_tabs(&[&a, &b], 0);

        let start = start(
            std::slice::from_ref(&b),
            Some(remembered),
            Sort::default(),
            &dir,
            true,
        );

        assert_eq!(dirs(&start.panes[0]), [a, b]);
        assert_eq!(start.panes[0].shown, 1);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_folder_given_in_other_letter_case_shows_the_tab_already_on_it() {
        let dir = scratch("given-case");
        let (a, b) = (dir.join("a"), dir.join("b"));
        let remembered = remembered_tabs(&[&a, &b], 0);
        let shouted = PathBuf::from(b.to_string_lossy().to_uppercase());

        let start = start(
            std::slice::from_ref(&shouted),
            Some(remembered),
            Sort::default(),
            &dir,
            true,
        );

        assert_eq!(dirs(&start.panes[0]), [a, b]);
        assert_eq!(start.panes[0].shown, 1);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn with_tabs_off_only_the_shown_tab_reopens_and_a_folder_given_replaces_it() {
        let dir = scratch("tabs-off");
        let (a, b, c) = (dir.join("a"), dir.join("b"), dir.join("c"));
        let remembered = remembered_tabs(&[&a, &b], 1);

        let reopened = start(&[], Some(remembered.clone()), Sort::default(), &dir, false);
        let given = start(
            std::slice::from_ref(&c),
            Some(remembered),
            Sort::default(),
            &dir,
            false,
        );

        assert_eq!(dirs(&reopened.panes[0]), [b]);
        assert_eq!(dirs(&given.panes[0]), [c]);
        assert_eq!((reopened.panes[0].shown, given.panes[0].shown), (0, 0));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_the_shown_tab_reopens_at_its_nearest_parent_when_its_folder_is_gone() {
        let dir = scratch("tabs-gone");
        let (a, b) = (dir.join("a"), dir.join("b"));
        let gone = a.join("gone").join("deeper");
        let x = Some(Cursor {
            name: "x".into(),
            row: 1,
        });
        let mut hidden_gone = remembered_tabs(&[&gone, &b], 1);
        hidden_gone.panes[0].as_mut().unwrap().tabs[0].cursor = x.clone();
        let mut shown_gone = remembered_tabs(&[&gone, &b], 0);
        shown_gone.panes[0].as_mut().unwrap().tabs[0].cursor = x.clone();

        let hidden_gone = start(&[], Some(hidden_gone), Sort::default(), &dir, true);
        let shown_gone = start(&[], Some(shown_gone), Sort::default(), &dir, true);

        // A hidden tab's folder is looked for when the tab is shown, not at launch.
        assert_eq!(dirs(&hidden_gone.panes[0]), [gone.clone(), b.clone()]);
        assert_eq!(hidden_gone.panes[0].tabs[0].cursor, x);
        assert_eq!(dirs(&shown_gone.panes[0]), [a, b]);
        assert_eq!(shown_gone.panes[0].tabs[0].cursor, None);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn tabs_left_inside_an_archive_reopen_on_the_archive_shown_or_not() {
        let dir = scratch("in-archive");
        let shown = dir.join("a.zip").join("docs");
        let hidden = dir
            .join("b")
            .join("outer.zip")
            .join("inner.zip")
            .join("docs");
        let mut remembered = remembered_tabs(&[&shown, &hidden], 0);
        remembered.panes[0].as_mut().unwrap().tabs[0].cursor = Some(Cursor {
            name: "x".into(),
            row: 4,
        });

        let start = start(&[], Some(remembered), Sort::default(), &dir, true);

        assert_eq!(
            start.panes[0].tabs,
            [
                pane(&dir, Sort::by(SortBy::Size), Some(("a.zip", 0))),
                pane(
                    &dir.join("b"),
                    Sort::by(SortBy::Size),
                    Some(("outer.zip", 0))
                ),
            ]
        );
        fs::remove_dir_all(&dir).unwrap();
    }
}
