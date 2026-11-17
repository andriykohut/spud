//! One file pane: a table over a directory listing with keyboard navigation,
//! type-to-find, and dragging files out to other apps.

use std::{
    collections::HashSet,
    ops::Range,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    component::{
        ActiveTheme as _, Sizable as _, h_flex,
        input::{Input, InputEvent, InputState},
        table::{Column, DataTable, TableDelegate, TableEvent, TableState},
        v_flex,
    },
    *,
};
use raw_window_handle::HasWindowHandle as _;
use spud_core::{Entry, Marks, find_prefix, format_size, list_dir, ops};

actions!(
    pane,
    [
        Open,
        Parent,
        ToggleMark,
        MarkUp,
        MarkDown,
        MarkToStart,
        MarkToEnd,
        MarkAll,
        InvertMarks,
        ClearMarks,
        Delete,
        DeletePermanently,
        ConfirmPrompt,
        CancelPrompt,
        Rename,
        NewFolder,
        ConfirmField,
        CancelField
    ]
);

const CONTEXT: &str = "Pane";
/// File-list keys apply only while the list itself has focus, not the pane's prompt.
/// Bound at the table's depth, they also take precedence over the table's own Escape,
/// which would clear the cursor row.
const LIST: &str = "Pane > DataTable";
const PROMPT: &str = "Prompt";
/// A text field for a file or folder name: the rename field in a row, or the new-folder bar.
const FIELD: &str = "NameField";
/// Characters typed within this gap extend the type-to-find prefix; a longer pause starts a new one.
const FIND_RESET: Duration = Duration::from_millis(800);
/// Distance in pixels the mouse must travel with the button held before a press becomes a drag.
const DRAG_THRESHOLD: f32 = 6.;

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("enter", Open, Some(LIST)),
        KeyBinding::new("backspace", Parent, Some(LIST)),
        KeyBinding::new("insert", ToggleMark, Some(LIST)),
        KeyBinding::new("shift-up", MarkUp, Some(LIST)),
        KeyBinding::new("shift-down", MarkDown, Some(LIST)),
        KeyBinding::new("shift-home", MarkToStart, Some(LIST)),
        KeyBinding::new("shift-end", MarkToEnd, Some(LIST)),
        KeyBinding::new("ctrl-a", MarkAll, Some(LIST)),
        KeyBinding::new("*", InvertMarks, Some(LIST)),
        KeyBinding::new("escape", ClearMarks, Some(LIST)),
        KeyBinding::new("delete", Delete, Some(LIST)),
        KeyBinding::new("shift-delete", DeletePermanently, Some(LIST)),
        KeyBinding::new("enter", ConfirmPrompt, Some(PROMPT)),
        KeyBinding::new("escape", CancelPrompt, Some(PROMPT)),
        // While a prompt is open, Tab must not move focus to the other pane and leave it dangling.
        KeyBinding::new("tab", NoAction, Some(PROMPT)),
        KeyBinding::new("f2", Rename, Some(LIST)),
        KeyBinding::new("ctrl-shift-n", NewFolder, Some(LIST)),
        KeyBinding::new("enter", ConfirmField, Some(FIELD)),
        KeyBinding::new("escape", CancelField, Some(FIELD)),
        // The text field passes on keys it has no use for, such as Backspace at the start of the
        // text; they would reach the file list and the workspace, so they stop here.
        KeyBinding::new("tab", NoAction, Some(FIELD)),
        KeyBinding::new("backspace", NoAction, Some(FIELD)),
        KeyBinding::new("left", NoAction, Some(FIELD)),
        KeyBinding::new("right", NoAction, Some(FIELD)),
        KeyBinding::new("insert", NoAction, Some(FIELD)),
        KeyBinding::new("*", NoAction, Some(FIELD)),
        KeyBinding::new("f2", NoAction, Some(FIELD)),
        KeyBinding::new("ctrl-shift-n", NoAction, Some(FIELD)),
    ]);
}

struct Files {
    entries: Vec<Entry>,
    marks: Marks,
    loading: bool,
    /// Row and position of a left-button press that may turn into a drag out of the window.
    press: Option<(usize, Point<Pixels>)>,
    last_drag: SharedString,
    /// The row being renamed and the field holding its new name.
    rename: Option<(usize, Entity<InputState>)>,
}

impl TableDelegate for Files {
    fn columns_count(&self, _: &App) -> usize {
        2
    }

    fn rows_count(&self, _: &App) -> usize {
        self.entries.len()
    }

    fn column(&self, col_ix: usize, _: &App) -> Column {
        match col_ix {
            0 => Column::new("name", "Name").width(px(360.)),
            _ => Column::new("size", "Size").width(px(110.)).text_right(),
        }
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let e = &self.entries[row_ix];
        match (col_ix, &self.rename) {
            (0, Some((row, input))) if *row == row_ix => {
                let problem = problem(input, cx, |name| ops::rename_problem(&e.path, name));
                name_field(input, problem, cx).into_any_element()
            }
            (0, _) => SharedString::from(e.name.clone()).into_any_element(),
            _ if e.is_dir => "<DIR>".into_any_element(),
            _ => format_size(e.size).into_any_element(),
        }
    }

    fn render_tr(
        &mut self,
        row_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        let accent = cx.theme().blue;
        let renaming = self.rename.as_ref().is_some_and(|(row, _)| *row == row_ix);
        let row = div()
            .id(("row", row_ix))
            .when(self.marks.is_marked(row_ix), |row| {
                row.relative().bg(accent.opacity(0.12)).child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .bottom_0()
                        .w(px(2.))
                        .bg(accent),
                )
            });
        // Clicks and drags in the rename field edit the name, not the marks.
        if renaming {
            return row;
        }
        row.on_mouse_down(
            MouseButton::Left,
            cx.listener(move |table, ev: &MouseDownEvent, _, cx| {
                // The table moves the cursor on mouse up, so here it is still the Shift+click anchor.
                let anchor = table.selected_row().unwrap_or(row_ix);
                let files = table.delegate_mut();
                files.press = Some((row_ix, ev.position));
                if ev.modifiers.secondary(cx) {
                    files.marks.toggle(row_ix);
                } else if ev.modifiers.shift {
                    files
                        .marks
                        .set_range(anchor.min(row_ix)..=anchor.max(row_ix), true);
                } else if !files.marks.is_marked(row_ix) {
                    files.marks.set_all(false);
                }
                cx.notify();
            }),
        )
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|table, ev: &MouseUpEvent, _, cx| {
                // A plain click on a marked row keeps the marks until release, so they can be
                // dragged; released without dragging, it leaves only the cursor row, as in Explorer.
                let files = table.delegate_mut();
                if files.press.take().is_some()
                    && !ev.modifiers.secondary(cx)
                    && !ev.modifiers.shift
                {
                    files.marks.set_all(false);
                    cx.notify();
                }
            }),
        )
        .on_mouse_move(cx.listener(|table, ev: &MouseMoveEvent, window, cx| {
            let Some((row, start)) = table.delegate().press else {
                return;
            };
            if ev.pressed_button != Some(MouseButton::Left) {
                table.delegate_mut().press = None;
                return;
            }
            let moved = ev.position - start;
            if moved.x.abs() + moved.y.abs() < px(DRAG_THRESHOLD) {
                return;
            }
            table.delegate_mut().press = None;
            let files = table.delegate();
            let paths = if files.marks.is_marked(row) {
                files
                    .marks
                    .marked()
                    .map(|ix| files.entries[ix].path.clone())
                    .collect()
            } else {
                vec![files.entries[row].path.clone()]
            };
            start_drag_out(paths, window, cx);
        }))
    }

    fn loading(&self, _: &App) -> bool {
        self.loading
    }
}

/// Drags `paths` out of the window and records the outcome in `Files::last_drag`.
fn start_drag_out(paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<TableState<Files>>) {
    let Ok(raw) = window.window_handle().map(|h| h.as_raw()) else {
        return;
    };
    // The drag blocks in a modal loop, so it starts from a task that runs
    // after GPUI's mouse dispatch returns rather than nested inside it (see zed#66635).
    cx.spawn(async move |table, cx| {
        let count = paths.len();
        let msg = match spud_platform::drag_files_out(raw, paths) {
            Ok(outcome) => format!("{outcome:?} ({count} items)"),
            Err(e) => format!("failed: {e}"),
        };
        table
            .update(cx, |table, cx| {
                table.delegate_mut().last_drag = msg.into();
                cx.notify();
            })
            .ok();
    })
    .detach();
}

/// A question in the bar at the bottom of the pane, answered with Enter or Esc.
enum Prompt {
    DeletePermanently(Vec<PathBuf>),
}

pub struct Pane {
    dir: PathBuf,
    table: Entity<TableState<Files>>,
    listed_in: Option<Duration>,
    /// Why the folder couldn't be listed.
    error: Option<SharedString>,
    /// Why the last file operation failed; cleared when the next one starts.
    op_error: Option<SharedString>,
    /// What a running file operation is doing, shown in the status bar.
    busy: Option<SharedString>,
    find: String,
    last_key: Instant,
    prompt: Option<Prompt>,
    prompt_focus: FocusHandle,
    /// The field in the bottom bar holding the name of a folder to create.
    new_folder: Option<Entity<InputState>>,
    _load: Task<()>,
    _prompt_blur: Subscription,
}

impl Pane {
    pub fn new(dir: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let files = Files {
            entries: Vec::new(),
            marks: Marks::default(),
            loading: true,
            press: None,
            last_drag: "-".into(),
            rename: None,
        };
        let table = cx.new(|cx| TableState::new(files, window, cx));
        cx.subscribe_in(
            &table,
            window,
            |this, table, ev: &TableEvent, window, cx| {
                if let TableEvent::DoubleClickedRow(_) = ev
                    && table.read(cx).delegate().rename.is_none()
                {
                    this.open(&Open, window, cx);
                }
            },
        )
        .detach();
        cx.observe(&table, |_, _, cx| cx.notify()).detach();
        let prompt_focus = cx.focus_handle();
        // Clicking elsewhere answers a prompt with "no".
        let prompt_blur = cx.on_blur(&prompt_focus, window, |this, _, cx| {
            this.prompt = None;
            cx.notify();
        });

        let mut this = Self {
            dir: dir.clone(),
            table,
            listed_in: None,
            error: None,
            op_error: None,
            busy: None,
            find: String::new(),
            last_key: Instant::now(),
            prompt: None,
            prompt_focus,
            new_folder: None,
            _load: Task::ready(()),
            _prompt_blur: prompt_blur,
        };
        this.navigate(dir, None, cx);
        this
    }

    /// Lists `dir` on a background thread, then selects the entry at `select`
    /// (or the first row) once the listing arrives.
    fn navigate(&mut self, dir: PathBuf, select: Option<PathBuf>, cx: &mut Context<Self>) {
        self.dir = dir.clone();
        self.find.clear();
        self.listed_in = None;
        self.table.update(cx, |t, cx| {
            t.delegate_mut().loading = true;
            cx.notify();
        });
        let listing = cx.background_executor().spawn(async move {
            let started = Instant::now();
            let result = list_dir(&dir);
            (result, started.elapsed())
        });
        // Replacing the task drops (cancels) any listing still in flight.
        self._load = cx.spawn(async move |this, cx| {
            let (result, elapsed) = listing.await;
            this.update(cx, |this, cx| {
                this.listed_in = Some(elapsed);
                let entries = match result {
                    Ok(entries) => {
                        this.error = None;
                        entries
                    }
                    Err(e) => {
                        this.error = Some(e.to_string().into());
                        Vec::new()
                    }
                };
                let row = select
                    .and_then(|p| entries.iter().position(|e| e.path == p))
                    .unwrap_or(0);
                let has_rows = !entries.is_empty();
                this.table.update(cx, |t, cx| {
                    let files = t.delegate_mut();
                    files.marks = Marks::new(entries.len());
                    files.entries = entries;
                    files.loading = false;
                    t.refresh(cx);
                    if has_rows {
                        t.set_selected_row(row, cx);
                    } else {
                        t.clear_selection(cx);
                    }
                });
                cx.notify();
            })
            .ok();
        });
    }

    fn open(&mut self, _: &Open, _: &mut Window, cx: &mut Context<Self>) {
        let table = self.table.read(cx);
        let Some(entry) = table
            .selected_row()
            .and_then(|ix| table.delegate().entries.get(ix))
        else {
            return;
        };
        let (path, is_dir) = (entry.path.clone(), entry.is_dir);
        if is_dir {
            self.navigate(path, None, cx);
        } else {
            cx.open_with_system(&path);
        }
    }

    /// The paths an operation applies to: the marked entries, or the cursor
    /// entry when nothing is marked.
    pub fn targets(&self, cx: &App) -> Vec<PathBuf> {
        let table = self.table.read(cx);
        let files = table.delegate();
        files
            .marks
            .targets(table.selected_row())
            .into_iter()
            .filter_map(|ix| files.entries.get(ix))
            .map(|e| e.path.clone())
            .collect()
    }

    /// Marks or unmarks the cursor row, then moves the cursor down.
    fn toggle_mark(&mut self, _: &ToggleMark, _: &mut Window, cx: &mut Context<Self>) {
        self.table.update(cx, |t, cx| {
            let Some(row) = t.selected_row() else {
                return;
            };
            t.delegate_mut().marks.toggle(row);
            let last = t.delegate().entries.len().saturating_sub(1);
            t.set_selected_row((row + 1).min(last), cx);
            cx.notify();
        });
    }

    /// Moves the cursor to the row `to` picks from the cursor row and the last
    /// row, extending the Shift selection to it.
    fn mark_move(&mut self, to: impl FnOnce(usize, usize) -> usize, cx: &mut Context<Self>) {
        self.table.update(cx, |t, cx| {
            let Some(from) = t.selected_row() else {
                return;
            };
            let to = to(from, t.delegate().entries.len().saturating_sub(1));
            t.delegate_mut().marks.extend(from, to);
            t.set_selected_row(to, cx);
            cx.notify();
        });
    }

    fn mark_up(&mut self, _: &MarkUp, _: &mut Window, cx: &mut Context<Self>) {
        self.mark_move(|from, _| from.saturating_sub(1), cx);
    }

    fn mark_down(&mut self, _: &MarkDown, _: &mut Window, cx: &mut Context<Self>) {
        self.mark_move(|from, last| (from + 1).min(last), cx);
    }

    fn mark_to_start(&mut self, _: &MarkToStart, _: &mut Window, cx: &mut Context<Self>) {
        self.mark_move(|_, _| 0, cx);
    }

    fn mark_to_end(&mut self, _: &MarkToEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.mark_move(|_, last| last, cx);
    }

    fn update_marks(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Marks)) {
        self.table.update(cx, |t, cx| {
            change(&mut t.delegate_mut().marks);
            cx.notify();
        });
    }

    fn mark_all(&mut self, _: &MarkAll, _: &mut Window, cx: &mut Context<Self>) {
        self.update_marks(cx, |marks| marks.set_all(true));
    }

    fn invert_marks(&mut self, _: &InvertMarks, _: &mut Window, cx: &mut Context<Self>) {
        self.update_marks(cx, Marks::invert);
    }

    fn clear_marks(&mut self, _: &ClearMarks, _: &mut Window, cx: &mut Context<Self>) {
        self.find.clear();
        self.update_marks(cx, |marks| marks.set_all(false));
    }

    fn delete(&mut self, _: &Delete, _: &mut Window, cx: &mut Context<Self>) {
        let paths = self.targets(cx);
        self.run_delete(paths, ops::Delete::ToTrash, cx);
    }

    fn delete_permanently(
        &mut self,
        _: &DeletePermanently,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let paths = self.targets(cx);
        if paths.is_empty() {
            return;
        }
        self.prompt = Some(Prompt::DeletePermanently(paths));
        self.prompt_focus.focus(window, cx);
        cx.notify();
    }

    fn confirm_prompt(&mut self, _: &ConfirmPrompt, window: &mut Window, cx: &mut Context<Self>) {
        let Some(prompt) = self.prompt.take() else {
            return;
        };
        self.focus_handle(cx).focus(window, cx);
        match prompt {
            Prompt::DeletePermanently(paths) => {
                self.run_delete(paths, ops::Delete::Permanently, cx)
            }
        }
    }

    fn cancel_prompt(&mut self, _: &CancelPrompt, window: &mut Window, cx: &mut Context<Self>) {
        self.prompt = None;
        self.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    /// Deletes `paths` off the UI thread, then reloads the folder with the
    /// cursor on the nearest entry that wasn't deleted, preferring the ones after it.
    fn run_delete(&mut self, paths: Vec<PathBuf>, how: ops::Delete, cx: &mut Context<Self>) {
        if paths.is_empty() {
            return;
        }
        let next = self.nearest_survivor(&paths, cx);
        let items = if paths.len() == 1 { "item" } else { "items" };
        let busy = format!("Deleting {} {items}...", paths.len());
        self.run_op(busy, next, cx, move || {
            ops::delete(&paths, how)
                .map(|()| None)
                .map_err(|e| e.to_string())
        });
    }

    /// Runs `op` off the UI thread with `busy` in the status bar, then reloads
    /// the folder with the cursor on the path `op` returns, or on `select` when
    /// it returns none or fails, and shows its error.
    fn run_op(
        &mut self,
        busy: String,
        select: Option<PathBuf>,
        cx: &mut Context<Self>,
        op: impl FnOnce() -> Result<Option<PathBuf>, String> + Send + 'static,
    ) {
        self.busy = Some(busy.into());
        self.op_error = None;
        cx.notify();
        let running = cx.background_executor().spawn(async move { op() });
        cx.spawn(async move |this, cx| {
            let result = running.await;
            this.update(cx, |this, cx| {
                this.busy = None;
                let (select, error) = match result {
                    Ok(path) => (path.or(select), None),
                    Err(e) => (select, Some(e.into())),
                };
                let dir = this.dir.clone();
                this.navigate(dir, select, cx);
                this.op_error = error;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Opens the rename field in the cursor row with the name selected up to its extension.
    fn rename(&mut self, _: &Rename, window: &mut Window, cx: &mut Context<Self>) {
        // A running operation reloads the rows when it finishes, which would move the field.
        if self.busy.is_some() {
            return;
        }
        let table = self.table.read(cx);
        let Some((row, entry)) = table
            .selected_row()
            .and_then(|ix| Some((ix, table.delegate().entries.get(ix)?)))
        else {
            return;
        };
        let name = entry.name.clone();
        let stem = match name.rfind('.') {
            Some(dot) if dot > 0 && !entry.is_dir => dot,
            _ => name.len(),
        };
        let input = self.open_field(&name, 0..stem, window, cx);
        self.table.update(cx, |t, cx| {
            t.delegate_mut().rename = Some((row, input));
            cx.notify();
        });
    }

    fn new_folder(&mut self, _: &NewFolder, window: &mut Window, cx: &mut Context<Self>) {
        self.new_folder = Some(self.open_field("", 0..0, window, cx));
        cx.notify();
    }

    /// A focused text field holding `text` with `selected` selected. Focus
    /// leaving it, such as a click elsewhere, closes it.
    fn open_field(
        &mut self,
        text: &str,
        selected: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        let input = cx.new(|cx| {
            let mut input = InputState::new(window, cx);
            input.set_value(text.to_string(), window, cx);
            input.set_selected_range(selected, cx);
            input
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, _, cx| {
            if let InputEvent::Blur = ev {
                this.close_fields(cx);
            }
        })
        .detach();
        input
    }

    /// Creates the folder or renames the file named in the open field, unless
    /// the name is empty or can't be used.
    fn confirm_field(&mut self, _: &ConfirmField, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(input) = &self.new_folder {
            let dir = self.dir.clone();
            let Some(name) = usable(input, cx, |name| ops::new_folder_problem(&dir, name)) else {
                return;
            };
            self.cancel_field(&CancelField, window, cx);
            self.run_op("Creating folder...".into(), None, cx, move || {
                ops::new_folder(&dir, &name)
                    .map(Some)
                    .map_err(|e| e.to_string())
            });
            return;
        }
        let files = self.table.read(cx).delegate();
        let Some((row, input)) = &files.rename else {
            return;
        };
        let path = files.entries[*row].path.clone();
        let Some(name) = usable(input, cx, |name| ops::rename_problem(&path, name)) else {
            return;
        };
        self.cancel_field(&CancelField, window, cx);
        self.run_op("Renaming...".into(), Some(path.clone()), cx, move || {
            ops::rename(&path, &name)
                .map(Some)
                .map_err(|e| e.to_string())
        });
    }

    fn cancel_field(&mut self, _: &CancelField, window: &mut Window, cx: &mut Context<Self>) {
        self.close_fields(cx);
        self.focus_handle(cx).focus(window, cx);
    }

    fn close_fields(&mut self, cx: &mut Context<Self>) {
        self.new_folder = None;
        self.table.update(cx, |t, cx| {
            t.delegate_mut().rename = None;
            cx.notify();
        });
        cx.notify();
    }

    /// The entry the cursor should land on once `deleted` are gone.
    fn nearest_survivor(&self, deleted: &[PathBuf], cx: &App) -> Option<PathBuf> {
        let table = self.table.read(cx);
        let entries = &table.delegate().entries;
        let cursor = table.selected_row()?.min(entries.len());
        let deleted: HashSet<&PathBuf> = deleted.iter().collect();
        let survives = |e: &&Entry| !deleted.contains(&e.path);
        entries[cursor..]
            .iter()
            .find(survives)
            .or_else(|| entries[..cursor].iter().rev().find(survives))
            .map(|e| e.path.clone())
    }

    fn parent(&mut self, _: &Parent, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(parent) = self.dir.parent().map(Path::to_path_buf) {
            let from = self.dir.clone();
            self.navigate(parent, Some(from), cx);
        }
    }

    /// Type-to-find: typed characters build a prefix (reset after a pause)
    /// and select the first entry whose name starts with it.
    fn on_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &ev.keystroke;
        // Keys typed into a prompt or a name field aren't searches.
        if !self.focus_handle(cx).is_focused(window)
            || ks.modifiers.control
            || ks.modifiers.alt
            || ks.modifiers.platform
        {
            return;
        }
        let typed = if ks.key == "space" {
            Some(" ")
        } else {
            ks.key_char
                .as_deref()
                .filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
        };
        let Some(typed) = typed else {
            return;
        };
        // Space is reserved for quick preview, so it only counts while a name is being typed.
        let finding = !self.find.is_empty() && self.last_key.elapsed() <= FIND_RESET;
        if typed == " " && !finding {
            return;
        }
        self.extend_find(typed, cx);
    }

    fn extend_find(&mut self, typed: &str, cx: &mut Context<Self>) {
        if self.last_key.elapsed() > FIND_RESET {
            self.find.clear();
        }
        self.last_key = Instant::now();
        self.find.push_str(typed);
        if let Some(ix) = find_prefix(&self.table.read(cx).delegate().entries, &self.find) {
            self.table.update(cx, |t, cx| t.set_selected_row(ix, cx));
        }
        cx.notify();
    }
}

impl Focusable for Pane {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.table.focus_handle(cx)
    }
}

impl Render for Pane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let active = self.focus_handle(cx).contains_focused(window, cx);
        let table = self.table.read(cx);
        let files = table.delegate();
        let selected = table
            .selected_row()
            .and_then(|ix| files.entries.get(ix))
            .map_or("", |e| e.name.as_str());
        let marked = match files.marks.count() {
            0 => String::new(),
            count => {
                let size = files.marks.marked().map(|ix| files.entries[ix].size).sum();
                format!(" | {count} marked · {}", format_size(size))
            }
        };
        let busy = self
            .busy
            .as_ref()
            .map_or(String::new(), |b| format!("{b} | "));
        let status = format!(
            "{busy}{} items{marked} | listed in {} | cursor: {} | find: \"{}\" | drag: {}",
            files.entries.len(),
            self.listed_in
                .map_or("...".to_string(), |d| format!("{} ms", d.as_millis())),
            selected,
            self.find,
            files.last_drag,
        );
        let theme = cx.theme();
        let (header_bg, header_fg) = if active {
            (theme.primary, theme.primary_foreground)
        } else {
            (theme.muted, theme.muted_foreground)
        };

        v_flex()
            .key_context(CONTEXT)
            .on_action(cx.listener(Self::open))
            .on_action(cx.listener(Self::parent))
            .on_action(cx.listener(Self::toggle_mark))
            .on_action(cx.listener(Self::mark_up))
            .on_action(cx.listener(Self::mark_down))
            .on_action(cx.listener(Self::mark_to_start))
            .on_action(cx.listener(Self::mark_to_end))
            .on_action(cx.listener(Self::mark_all))
            .on_action(cx.listener(Self::invert_marks))
            .on_action(cx.listener(Self::clear_marks))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::delete_permanently))
            .on_action(cx.listener(Self::confirm_prompt))
            .on_action(cx.listener(Self::cancel_prompt))
            .on_action(cx.listener(Self::rename))
            .on_action(cx.listener(Self::new_folder))
            .on_action(cx.listener(Self::confirm_field))
            .on_action(cx.listener(Self::cancel_field))
            .on_key_down(cx.listener(Self::on_key_down))
            .size_full()
            .child(
                div()
                    .px_3()
                    .py_1()
                    .bg(header_bg)
                    .text_color(header_fg)
                    .child(self.dir.display().to_string()),
            )
            .children(
                self.error
                    .clone()
                    .or_else(|| self.op_error.clone())
                    .map(|e| div().px_3().text_color(theme.danger).child(e)),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(DataTable::new(&self.table).stripe(true)),
            )
            .child(match &self.prompt {
                Some(prompt) => div()
                    .track_focus(&self.prompt_focus)
                    .key_context(PROMPT)
                    .px_3()
                    .py_1()
                    .text_sm()
                    .bg(theme.danger.opacity(0.12))
                    .text_color(theme.danger)
                    .child(prompt_text(prompt)),
                None => match &self.new_folder {
                    Some(input) => {
                        let problem =
                            problem(input, cx, |name| ops::new_folder_problem(&self.dir, name));
                        h_flex()
                            .px_3()
                            .py_1()
                            .gap_2()
                            .text_sm()
                            .child("New folder")
                            .child(name_field(input, problem, cx))
                    }
                    None => div()
                        .px_3()
                        .py_1()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(status),
                },
            })
    }
}

/// Why the name typed in `input` can't be used, according to `check`; `None`
/// while nothing is typed.
fn problem(
    input: &Entity<InputState>,
    cx: &App,
    check: impl FnOnce(&str) -> Option<String>,
) -> Option<String> {
    let name = input.read(cx).value();
    if name.is_empty() { None } else { check(&name) }
}

/// The name typed in `input` if it isn't empty and `check` finds no problem with it.
fn usable(
    input: &Entity<InputState>,
    cx: &App,
    check: impl FnOnce(&str) -> Option<String>,
) -> Option<String> {
    let name = input.read(cx).value();
    (!name.is_empty() && check(&name).is_none()).then(|| name.to_string())
}

/// A text field for a file or folder name, with why the typed name can't be used next to it.
fn name_field(input: &Entity<InputState>, problem: Option<String>, cx: &App) -> Div {
    h_flex()
        .key_context(FIELD)
        .flex_1()
        .gap_2()
        .child(div().flex_1().child(Input::new(input).small()))
        .children(problem.map(|problem| {
            div()
                .id("name-problem")
                .flex_none()
                .text_color(cx.theme().danger)
                .child(problem)
                .test_support()
        }))
}

fn prompt_text(prompt: &Prompt) -> String {
    match prompt {
        Prompt::DeletePermanently(paths) => {
            let what = match paths.as_slice() {
                [one] => one
                    .file_name()
                    .map_or("1 item".into(), |n| n.to_string_lossy().into_owned()),
                many => format!("{} items", many.len()),
            };
            format!(
                "Permanently delete {what}? It won't go to the Recycle Bin.   Enter delete · Esc cancel"
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // `gpui_kit::*` brings GPUI's `test` macro into scope; the expansion of
    // `#[gpui_kit::test]` needs the built-in `#[test]` instead.
    use core::prelude::v1::test;
    use gpui_kit::test::TestWindowExt;
    use std::fs;

    /// A folder whose listing is `dir`, `a.txt` .. `e.txt` (rows 0..=5); `dir` holds `inner.txt`.
    fn sample_dir(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("spud-pane-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("dir")).unwrap();
        fs::write(root.join("dir").join("inner.txt"), "").unwrap();
        for file in ["a", "b", "c", "d", "e"] {
            fs::write(root.join(format!("{file}.txt")), "").unwrap();
        }
        root
    }

    struct Ui<'a> {
        cx: &'a mut TestAppContext,
        window: AnyWindowHandle,
        pane: Entity<Pane>,
        dir: PathBuf,
    }

    /// Empties the Recycle Bin of items deleted from one test folder, even when the test fails.
    struct BinCleanup(PathBuf);

    impl Drop for BinCleanup {
        fn drop(&mut self) {
            let _ = trash::os_limited::purge_all(binned_items(&self.0));
        }
    }

    fn binned_items(dir: &Path) -> Vec<trash::TrashItem> {
        trash::os_limited::list()
            .unwrap()
            .into_iter()
            .filter(|item| item.original_parent.file_name() == dir.file_name())
            .collect()
    }

    impl<'a> Ui<'a> {
        /// Opens a focused pane on a fresh sample folder and waits for its listing.
        fn open(cx: &'a mut TestAppContext, name: &str) -> Self {
            Self::open_in(cx, sample_dir(name))
        }

        /// Opens a focused pane on `dir` and waits for its listing.
        fn open_in(cx: &'a mut TestAppContext, dir: PathBuf) -> Self {
            let pane_dir = dir.clone();
            let (window, pane) = cx.update(|cx| {
                gpui_kit::init(cx);
                bind_keys(cx);
                let options = WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: Point::default(),
                        size: size(px(600.), px(400.)),
                    })),
                    ..Default::default()
                };
                gpui_kit::open_window(options, cx, |window, cx| {
                    let pane = cx.new(|cx| Pane::new(pane_dir, window, cx));
                    pane.focus_handle(cx).focus(window, cx);
                    pane
                })
                .unwrap()
            });
            cx.run_until_parked();
            Self {
                cx,
                window,
                pane,
                dir,
            }
        }

        fn exists(&self, name: &str) -> bool {
            self.dir.join(name).exists()
        }

        /// Names of the items from this folder that are in the Recycle Bin, sorted.
        fn binned(&self) -> Vec<String> {
            let mut names: Vec<String> = binned_items(&self.dir)
                .into_iter()
                .map(|item| item.name.to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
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

        /// Types `text` into whatever has focus.
        fn type_text(&mut self, text: &str) -> &mut Self {
            self.cx
                .update_window(self.window, |_, window, cx| window.input(text, cx))
                .unwrap();
            self.cx.run_until_parked();
            self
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

        /// Names in the pane's folder as they are on disk, sorted.
        fn names_on_disk(&self) -> Vec<String> {
            let mut names: Vec<String> = fs::read_dir(&self.dir)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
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

    const CTRL: Modifiers = Modifiers {
        control: true,
        alt: false,
        shift: false,
        platform: false,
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

    #[gpui_kit::test]
    fn without_marks_operations_act_on_the_cursor_row(cx: &mut TestAppContext) {
        assert_eq!(Ui::open(cx, "cursor").press("down").targets(), ["a.txt"]);
    }

    #[gpui_kit::test]
    fn insert_marks_the_cursor_row_and_moves_down(cx: &mut TestAppContext) {
        let targets = Ui::open(cx, "insert").press("insert down insert").targets();
        assert_eq!(targets, ["dir", "b.txt"]);
    }

    #[gpui_kit::test]
    fn insert_on_a_marked_row_unmarks_it(cx: &mut TestAppContext) {
        let targets = Ui::open(cx, "unmark")
            .press("insert insert up insert")
            .targets();
        assert_eq!(targets, ["dir"]);
    }

    #[gpui_kit::test]
    fn space_does_not_mark(cx: &mut TestAppContext) {
        let targets = Ui::open(cx, "space").press("down space down").targets();
        assert_eq!(targets, ["b.txt"]);
    }

    #[gpui_kit::test]
    fn space_is_part_of_a_name_being_typed(cx: &mut TestAppContext) {
        let dir = std::env::temp_dir().join(format!("spud-pane-{}-find-space", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for name in ["a.txt", "b c.txt", "bc.txt"] {
            fs::write(dir.join(name), "").unwrap();
        }
        let targets = Ui::open_in(cx, dir).press("b space c").targets();
        assert_eq!(targets, ["b c.txt"]);
    }

    #[gpui_kit::test]
    fn shift_down_selects_a_range_from_the_anchor(cx: &mut TestAppContext) {
        let targets = Ui::open(cx, "shift-down")
            .press("down shift-down shift-down")
            .targets();
        assert_eq!(targets, ["a.txt", "b.txt", "c.txt"]);
    }

    #[gpui_kit::test]
    fn reversing_shift_direction_shrinks_the_range(cx: &mut TestAppContext) {
        let targets = Ui::open(cx, "shift-reverse")
            .press("down shift-down shift-down shift-up")
            .targets();
        assert_eq!(targets, ["a.txt", "b.txt"]);
    }

    #[gpui_kit::test]
    fn shift_range_adds_to_earlier_marks(cx: &mut TestAppContext) {
        let targets = Ui::open(cx, "shift-add")
            .press("insert down shift-down")
            .targets();
        assert_eq!(targets, ["dir", "b.txt", "c.txt"]);
    }

    #[gpui_kit::test]
    fn shrinking_a_range_keeps_marks_made_before_it(cx: &mut TestAppContext) {
        let targets = Ui::open(cx, "shift-shrink")
            .press("down down down insert up up up")
            .press("shift-down shift-down shift-down shift-up shift-up shift-up")
            .targets();
        assert_eq!(targets, ["a.txt", "c.txt"]);
    }

    #[gpui_kit::test]
    fn shift_end_selects_through_the_last_row(cx: &mut TestAppContext) {
        let targets = Ui::open(cx, "shift-end")
            .press("down down shift-end")
            .targets();
        assert_eq!(targets, ["b.txt", "c.txt", "d.txt", "e.txt"]);
    }

    #[gpui_kit::test]
    fn star_inverts_the_marks(cx: &mut TestAppContext) {
        let targets = Ui::open(cx, "invert").press("insert *").targets();
        assert_eq!(targets, ["a.txt", "b.txt", "c.txt", "d.txt", "e.txt"]);
    }

    #[gpui_kit::test]
    fn escape_clears_the_marks_but_keeps_the_cursor(cx: &mut TestAppContext) {
        let targets = Ui::open(cx, "escape")
            .press("insert insert escape")
            .targets();
        assert_eq!(targets, ["b.txt"]);
    }

    #[gpui_kit::test]
    fn entering_a_folder_drops_the_marks(cx: &mut TestAppContext) {
        let targets = Ui::open(cx, "enter").press("insert up enter").targets();
        assert_eq!(targets, ["inner.txt"]);
    }

    #[gpui_kit::test]
    fn ctrl_click_toggles_marks_without_clearing_others(cx: &mut TestAppContext) {
        let targets = Ui::open(cx, "ctrl-click")
            .click(1, CTRL)
            .click(3, CTRL)
            .targets();
        assert_eq!(targets, ["a.txt", "c.txt"]);
    }

    #[gpui_kit::test]
    fn shift_click_marks_the_range_from_the_cursor(cx: &mut TestAppContext) {
        let targets = Ui::open(cx, "shift-click")
            .press("down")
            .click(3, SHIFT)
            .targets();
        assert_eq!(targets, ["a.txt", "b.txt", "c.txt"]);
    }

    #[gpui_kit::test]
    fn plain_click_clears_the_marks(cx: &mut TestAppContext) {
        let targets = Ui::open(cx, "plain-click")
            .press("insert insert")
            .click(4, NONE)
            .targets();
        assert_eq!(targets, ["d.txt"]);
    }

    #[gpui_kit::test]
    fn typing_selects_the_first_matching_name(cx: &mut TestAppContext) {
        assert_eq!(Ui::open(cx, "find").press("c").targets(), ["c.txt"]);
    }

    #[gpui_kit::test]
    fn delete_sends_the_cursor_file_to_the_recycle_bin(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "del-cursor");
        let _bin = BinCleanup(ui.dir.clone());
        ui.press("down delete");
        assert!(!ui.exists("a.txt"));
        assert_eq!(ui.binned(), ["a.txt"]);
    }

    #[gpui_kit::test]
    fn delete_sends_every_marked_file_and_keeps_the_rest(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "del-marked");
        let _bin = BinCleanup(ui.dir.clone());
        ui.press("down insert down insert delete");
        assert_eq!(ui.binned(), ["a.txt", "c.txt"]);
        assert!(
            ["dir", "b.txt", "d.txt", "e.txt"]
                .iter()
                .all(|n| ui.exists(n))
        );
    }

    #[gpui_kit::test]
    fn after_a_delete_the_cursor_is_on_the_next_file(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "del-next");
        let _bin = BinCleanup(ui.dir.clone());
        assert_eq!(ui.press("down delete").targets(), ["b.txt"]);
    }

    #[gpui_kit::test]
    fn shift_delete_waits_for_confirmation_then_deletes_permanently(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "del-perm");
        let _bin = BinCleanup(ui.dir.clone());
        ui.press("down shift-delete");
        assert!(ui.exists("a.txt"), "nothing is deleted before confirming");
        ui.press("enter");
        assert!(!ui.exists("a.txt"));
        assert!(
            ui.binned().is_empty(),
            "a permanent delete bypasses the Recycle Bin"
        );
    }

    #[gpui_kit::test]
    fn escape_cancels_a_permanent_delete(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "del-cancel");
        let targets = ui.press("down shift-delete escape down").targets();
        assert!(ui.exists("a.txt"));
        assert_eq!(targets, ["b.txt"], "keys reach the file list again");
    }

    #[gpui_kit::test]
    fn permanent_delete_removes_a_folder_with_its_contents(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "del-dir");
        ui.press("shift-delete enter");
        assert!(!ui.exists("dir"));
        assert!(ui.exists("a.txt"));
    }

    #[gpui_kit::test]
    fn rename_replaces_the_name_and_keeps_the_extension(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "ren");
        ui.press("down f2").type_text("x").press("enter");
        assert!(ui.exists("x.txt"));
        assert!(!ui.exists("a.txt"));
    }

    #[gpui_kit::test]
    fn after_a_rename_the_cursor_is_on_the_renamed_file(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "ren-cursor");
        let targets = ui.press("down f2").type_text("z").press("enter").targets();
        assert_eq!(targets, ["z.txt"]);
    }

    #[gpui_kit::test]
    fn renaming_a_folder_replaces_its_whole_name(cx: &mut TestAppContext) {
        let dir = std::env::temp_dir().join(format!("spud-pane-{}-ren-dir", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("v1.2")).unwrap();
        let mut ui = Ui::open_in(cx, dir);
        ui.press("f2").type_text("v2").press("enter");
        assert_eq!(ui.names_on_disk(), ["v2"]);
    }

    #[gpui_kit::test]
    fn escape_cancels_a_rename(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "ren-cancel");
        let targets = ui
            .press("down f2")
            .type_text("x")
            .press("escape down")
            .targets();
        assert!(ui.exists("a.txt"));
        assert!(!ui.exists("x.txt"));
        assert_eq!(targets, ["b.txt"], "keys reach the file list again");
    }

    #[gpui_kit::test]
    fn a_rename_never_replaces_an_existing_file(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "ren-clash");
        ui.press("down f2").type_text("b");
        assert!(ui.shows_problem());
        ui.press("enter");
        assert!(
            ui.exists("a.txt"),
            "Enter does nothing while the name is taken"
        );
        ui.type_text("2").press("enter");
        assert!(!ui.exists("a.txt"));
        assert!(ui.exists("b.txt"));
        assert!(ui.exists("b2.txt"));
    }

    #[gpui_kit::test]
    fn changing_only_the_case_of_a_name_renames_it(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "ren-case");
        ui.press("down f2 ctrl-a").type_text("A.TXT");
        assert!(!ui.shows_problem());
        ui.press("enter");
        assert!(ui.names_on_disk().contains(&"A.TXT".to_string()));
    }

    #[gpui_kit::test]
    fn keys_pressed_in_the_rename_field_stay_in_it(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "ren-keys");
        // Backspace at the start of the text would otherwise open the parent
        // folder, and Insert would mark the row.
        let targets = ui
            .press("down f2 home backspace insert left escape down")
            .targets();
        assert_eq!(targets, ["b.txt"]);
    }

    #[cfg(windows)]
    #[gpui_kit::test]
    fn names_windows_cannot_store_are_refused(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "ren-invalid");
        ui.press("down f2").type_text("what?");
        assert!(ui.shows_problem());
        ui.press("enter ctrl-a").type_text("con.txt");
        assert!(ui.shows_problem());
        ui.press("enter");
        assert!(ui.exists("a.txt"));
    }

    #[gpui_kit::test]
    fn ctrl_shift_n_creates_a_folder_with_the_cursor_on_it(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "mkdir");
        let targets = ui
            .press("ctrl-shift-n")
            .type_text("new")
            .press("enter")
            .targets();
        assert!(ui.dir.join("new").is_dir());
        assert_eq!(targets, ["new"]);
    }

    #[gpui_kit::test]
    fn a_new_folder_path_creates_nested_folders(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "mkdir-nested");
        let targets = ui
            .press("ctrl-shift-n")
            .type_text("x/y/z")
            .press("enter")
            .targets();
        assert!(ui.dir.join("x").join("y").join("z").is_dir());
        assert_eq!(targets, ["x"]);
    }

    #[gpui_kit::test]
    fn enter_on_an_empty_new_folder_name_does_nothing(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "mkdir-empty");
        ui.press("ctrl-shift-n enter").type_text("n").press("enter");
        assert!(ui.dir.join("n").is_dir(), "the field stayed open");
    }

    #[gpui_kit::test]
    fn a_new_folder_cannot_take_an_existing_name(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "mkdir-clash");
        ui.press("ctrl-shift-n").type_text("dir");
        assert!(ui.shows_problem());
        ui.press("enter").type_text("2").press("enter");
        assert!(ui.dir.join("dir2").is_dir());
    }

    #[gpui_kit::test]
    fn escape_cancels_a_new_folder(cx: &mut TestAppContext) {
        let mut ui = Ui::open(cx, "mkdir-cancel");
        let targets = ui
            .press("ctrl-shift-n")
            .type_text("q")
            .press("escape down")
            .targets();
        assert!(!ui.exists("q"));
        assert_eq!(targets, ["a.txt"], "keys reach the file list again");
    }
}
