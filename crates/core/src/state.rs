//! What spud remembers between launches, so it can reopen as it was left:
//! the window's place, which pane had the focus, and each pane's folder,
//! order and cursor item. It lives in its own file, apart from the settings,
//! because it's spud's to write and nobody's to edit. A state file that
//! can't be read counts as none: spud starts fresh.

use std::path::{Path, PathBuf};

use toml_edit::{DocumentMut, Item, Table};

use crate::Sort;

/// Everything remembered.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct State {
    pub window: Option<Place>,
    /// 0 for the left pane, 1 for the right.
    pub focused: usize,
    pub panes: [Option<PaneState>; 2],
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

/// One pane as it was left.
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
        let pane = |key| -> Option<Option<PaneState>> {
            let Some(item) = doc.get(key) else {
                return Some(None);
            };
            let cursor = match (item.get("cursor"), item.get("cursor_row")) {
                (Some(name), Some(row)) => Some(Cursor {
                    name: name.as_str()?.to_owned(),
                    row: usize::try_from(row.as_integer()?).ok()?,
                }),
                _ => None,
            };
            Some(Some(PaneState {
                dir: PathBuf::from(item.get("dir")?.as_str()?),
                sort: Sort::from_name(item.get("sort")?.as_str()?)?,
                cursor,
            }))
        };
        let focused = match doc.get("focused") {
            Some(item) => usize::try_from(item.as_integer()?).ok()?.min(1),
            None => 0,
        };
        Some(State {
            window,
            focused,
            panes: [pane("left")?, pane("right")?],
        })
    }

    /// The state as the state file holds it.
    pub fn write(&self) -> String {
        let mut doc = DocumentMut::new();
        doc.insert("focused", toml_edit::value(self.focused as i64));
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
            let mut table = Table::new();
            // shortcut: a folder whose name isn't valid UTF-8 is written mangled and reopens
            // at its nearest parent that is.
            table.insert("dir", toml_edit::value(pane.dir.to_string_lossy().as_ref()));
            table.insert("sort", toml_edit::value(pane.sort.name()));
            if let Some(cursor) = &pane.cursor {
                table.insert("cursor", toml_edit::value(cursor.name.as_str()));
                table.insert("cursor_row", toml_edit::value(cursor.row as i64));
            }
            doc.insert(key, Item::Table(table));
        }
        doc.to_string()
    }
}

/// How spud starts: each pane's folder, order and cursor item, the pane
/// with the focus and the window's place.
#[derive(Debug, Clone, PartialEq)]
pub struct Start {
    pub panes: [PaneState; 2],
    pub focused: usize,
    pub window: Option<Place>,
}

/// How spud starts from the folders given on the command line, `args`, and
/// what it `remembered` (`None` when it shouldn't reopen where it was left).
///
/// A folder given wins over the remembered one for its pane, and an empty
/// argument, as a script's unset variable gives, names none; one folder
/// given counts for the left pane, and the right pane shows it too only when
/// it remembers nothing. A pane keeps its remembered order even in a folder
/// given, and its cursor item only in its remembered folder. A remembered
/// folder that's gone gives its nearest existing parent, or the home folder.
/// Without either, a pane starts in `cwd`. Panes start in `default_sort`
/// unless they remember theirs, which takes the default's folders-first.
pub fn start(args: &[PathBuf], remembered: Option<State>, default_sort: Sort, cwd: &Path) -> Start {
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
        let sort = remembered.as_ref().map_or(default_sort, |p| {
            p.sort.with_folders_first(default_sort.folders_first)
        });
        match (given[ix], remembered) {
            (Some(dir), _) => PaneState {
                dir: dir.clone(),
                sort,
                cursor: None,
            },
            (None, Some(pane)) => {
                let dir = existing(&pane.dir, cwd);
                PaneState {
                    cursor: pane.cursor.filter(|_| dir == pane.dir),
                    dir,
                    sort,
                }
            }
            (None, None) => PaneState {
                dir: fallback[ix].clone(),
                sort,
                cursor: None,
            },
        }
    });
    Start {
        panes,
        focused: state.focused,
        window: state.window,
    }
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
                Some(pane(
                    &dir.join("a"),
                    Sort::by(SortBy::Size),
                    Some(("x.txt", 3)),
                )),
                Some(pane(
                    &dir.join("b"),
                    Sort::default().reversed(),
                    Some(("y.txt", 0)),
                )),
            ],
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
            panes: [Some(pane(Path::new("/x"), Sort::default(), None)), None],
        };

        assert_eq!(State::read(&state.write()), Some(state));
    }

    #[test]
    fn a_state_file_that_cant_be_read_counts_as_none() {
        assert_eq!(State::read("[left\n"), None);
        assert_eq!(State::read("[left]\ndir = 3\n"), None);
    }

    #[test]
    fn with_nothing_remembered_both_panes_start_in_the_launch_folder() {
        let cwd = Path::new("/launched/here");
        let sort = Sort::by(SortBy::Modified);

        let start = start(&[], None, sort, cwd);

        assert_eq!(start.panes, [pane(cwd, sort, None), pane(cwd, sort, None)]);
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
        );

        assert_eq!(start.panes[0], pane(&given, Sort::by(SortBy::Size), None));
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
        );

        assert_eq!(start.panes[0].dir, given);
        assert_eq!(start.panes[1].dir, given);
    }

    #[test]
    fn an_empty_argument_names_no_folder() {
        let cwd = Path::new("/cwd");
        let args = [PathBuf::new(), PathBuf::from("/two")];

        let both = start(&args, None, Sort::default(), cwd);
        let only_empty = start(&args[..1], None, Sort::default(), cwd);

        assert_eq!(both.panes[0].dir, cwd);
        assert_eq!(both.panes[1].dir, args[1]);
        assert_eq!(only_empty.panes.map(|p| p.dir), [cwd, cwd]);
    }

    #[test]
    fn two_folders_given_win_for_both_panes() {
        let dir = scratch("two-args");
        let args = [PathBuf::from("/one"), PathBuf::from("/two")];

        let start = start(&args, Some(remembered(&dir)), Sort::default(), &dir);

        assert_eq!(start.panes[0], pane(&args[0], Sort::by(SortBy::Size), None));
        assert_eq!(
            start.panes[1],
            pane(&args[1], Sort::default().reversed(), None)
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_remembered_folder_thats_gone_reopens_at_its_nearest_parent() {
        let dir = scratch("gone");
        let mut state = remembered(&dir);
        state.panes[0].as_mut().unwrap().dir = dir.join("a").join("gone").join("deeper");

        let start = start(&[], Some(state), Sort::default(), Path::new("/cwd"));

        assert_eq!(start.panes[0].dir, dir.join("a"));
        assert_eq!(
            start.panes[0].cursor, None,
            "the cursor item was in the gone folder"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_remembered_order_takes_the_folders_first_setting() {
        let dir = scratch("folders-first");

        let mixed = Sort::default().with_folders_first(false);
        let start = start(&[], Some(remembered(&dir)), mixed, Path::new("/cwd"));

        assert!(!start.panes[0].sort.folders_first);
        assert_eq!(start.panes[0].sort.by, SortBy::Size);
        fs::remove_dir_all(&dir).unwrap();
    }
}
