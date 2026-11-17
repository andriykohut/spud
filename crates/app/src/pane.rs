//! One file pane: a table over a directory listing with keyboard navigation,
//! type-to-find, and dragging files out to other apps.

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use gpui_kit::{
    component::{
        ActiveTheme as _,
        table::{Column, DataTable, TableDelegate, TableEvent, TableState},
        v_flex,
    },
    *,
};
use raw_window_handle::HasWindowHandle as _;
use spud_core::{Entry, find_prefix, format_size, list_dir};

actions!(pane, [Open, Parent]);

const CONTEXT: &str = "Pane";
/// Characters typed within this gap extend the type-to-find prefix; a longer pause starts a new one.
const FIND_RESET: Duration = Duration::from_millis(800);
/// Distance in pixels the mouse must travel with the button held before a press becomes a drag.
const DRAG_THRESHOLD: f32 = 6.;

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("enter", Open, Some(CONTEXT)),
        KeyBinding::new("backspace", Parent, Some(CONTEXT)),
    ]);
}

struct Files {
    entries: Vec<Entry>,
    loading: bool,
    /// Row and position of a left-button press that may turn into a drag out of the window.
    press: Option<(usize, Point<Pixels>)>,
    last_drag: SharedString,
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
        _: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let e = &self.entries[row_ix];
        match col_ix {
            0 => SharedString::from(e.name.clone()),
            _ if e.is_dir => "<DIR>".into(),
            _ => format_size(e.size).into(),
        }
    }

    fn render_tr(
        &mut self,
        row_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        div()
            .id(("row", row_ix))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |table, ev: &MouseDownEvent, _, _| {
                    table.delegate_mut().press = Some((row_ix, ev.position));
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
                let path = table.delegate().entries[row].path.clone();
                start_drag_out(path, window, cx);
            }))
    }

    fn loading(&self, _: &App) -> bool {
        self.loading
    }
}

/// Drags `path` out of the window and records the outcome in `Files::last_drag`.
fn start_drag_out(path: PathBuf, window: &mut Window, cx: &mut Context<TableState<Files>>) {
    let Ok(raw) = window.window_handle().map(|h| h.as_raw()) else {
        return;
    };
    // The drag blocks in a modal loop, so it starts from a task that runs
    // after GPUI's mouse dispatch returns rather than nested inside it (see zed#66635).
    cx.spawn(async move |table, cx| {
        let msg = match spud_platform::drag_files_out(raw, vec![path.clone()]) {
            Ok(outcome) => format!("{outcome:?}: {}", path.display()),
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

pub struct Pane {
    dir: PathBuf,
    table: Entity<TableState<Files>>,
    listed_in: Option<Duration>,
    error: Option<SharedString>,
    find: String,
    last_key: Instant,
    _load: Task<()>,
}

impl Pane {
    pub fn new(dir: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let files = Files {
            entries: Vec::new(),
            loading: true,
            press: None,
            last_drag: "-".into(),
        };
        let table = cx.new(|cx| TableState::new(files, window, cx));
        cx.subscribe_in(&table, window, |this, _, ev: &TableEvent, window, cx| {
            if let TableEvent::DoubleClickedRow(_) = ev {
                this.open(&Open, window, cx);
            }
        })
        .detach();
        cx.observe(&table, |_, _, cx| cx.notify()).detach();

        let mut this = Self {
            dir: dir.clone(),
            table,
            listed_in: None,
            error: None,
            find: String::new(),
            last_key: Instant::now(),
            _load: Task::ready(()),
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

    fn parent(&mut self, _: &Parent, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(parent) = self.dir.parent().map(Path::to_path_buf) {
            let from = self.dir.clone();
            self.navigate(parent, Some(from), cx);
        }
    }

    /// Type-to-find: typed characters build a prefix (reset after a pause)
    /// and select the first entry whose name starts with it.
    fn on_key_down(&mut self, ev: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let ks = &ev.keystroke;
        if ks.modifiers.control || ks.modifiers.alt || ks.modifiers.platform {
            return;
        }
        let Some(typed) = ks
            .key_char
            .as_deref()
            .filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
        else {
            return;
        };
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
        let status = format!(
            "{} items | listed in {} | selected: {} | find: \"{}\" | drag: {}",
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
                    .map(|e| div().px_3().text_color(theme.danger).child(e)),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(DataTable::new(&self.table).stripe(true)),
            )
            .child(
                div()
                    .px_3()
                    .py_1()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(status),
            )
    }
}
