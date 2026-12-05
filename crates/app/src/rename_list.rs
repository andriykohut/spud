//! The full-window list F2 opens over the file list when several items are
//! marked: their names as text, a line each, to edit and rename in one go.
//! The workspace shows it and runs the renames it asks for.

use std::path::PathBuf;

use crate::theme as ink;
use gpui_kit::{
    component::{
        ActiveTheme as _,
        input::{
            Editor, EditorState, Enter, Escape, GutterDecoration, GutterDecorationCollection,
            InputEvent, Position,
        },
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use spud_core::{
    bulk::{self, Batch, Checked},
    t,
};

const CONTEXT: &str = "RenameList";
/// The names' editor, without the fields of its search.
const NAMES: &str = "RenameList > (Input && mode == editor)";

pub fn bind_keys(cx: &mut App) {
    // The editor would indent the name.
    cx.bind_keys([KeyBinding::new("tab", NoAction, Some(NAMES))]);
}

/// The list is done with: the renames to run, or none.
pub struct Closed(pub Vec<(PathBuf, PathBuf)>);

pub struct RenameList {
    /// The name of the folder the items are in.
    folder: String,
    batch: Batch,
    editor: Entity<EditorState>,
    /// The bars in the gutter beside the lines that changed.
    bars: GutterDecorationCollection,
    checked: Checked,
    /// Whether Escape was pressed once, with edits to lose.
    leaving: bool,
    _folder_read: Task<()>,
}

impl RenameList {
    /// A list of `paths`, at least one, in one folder.
    pub fn new(paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let dir = paths[0].parent().map(PathBuf::from).unwrap_or_default();
        let folder = dir.file_name().map_or_else(
            || dir.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        let batch = Batch::new(paths);
        let text = batch.text();
        let editor = cx.new(|cx| {
            let mut editor = EditorState::new(window, cx)
                .submit_on_enter(true)
                .soft_wrap(false)
                .folding(false)
                .auto_close(false)
                .scroll_beyond_last_line(Some(0));
            editor.set_value(text, window, cx);
            editor
        });
        let bars = editor.update(cx, |e, cx| {
            e.focus(window, cx);
            e.create_gutter_decorations_collection(Vec::new(), cx)
        });
        cx.subscribe(&editor, |this, _, event: &InputEvent, cx| {
            if let InputEvent::Change = event {
                this.leaving = false;
                this.check(cx);
            }
        })
        .detach();
        // The status line follows the caret.
        cx.observe(&editor, |_, _, cx| cx.notify()).detach();
        let names = cx
            .background_executor()
            .spawn(async move { bulk::names_in(&dir) });
        let folder_read = cx.spawn(async move |this, cx| {
            let names = names.await;
            this.update(cx, |this, cx| {
                this.batch.set_folder(&names);
                this.check(cx);
            })
            .ok();
        });
        Self {
            folder,
            batch,
            editor,
            bars,
            checked: Checked::default(),
            leaving: false,
            _folder_read: folder_read,
        }
    }

    fn check(&mut self, cx: &mut Context<Self>) {
        let text = self.editor.read(cx).value();
        self.checked = self.batch.check(&text);
        let theme = cx.theme();
        let mut start = 0;
        let mut bars = Vec::new();
        for (ix, line) in text.split('\n').enumerate() {
            let Checked { changed, problems } = &self.checked;
            let problem = problems.binary_search_by_key(&ix, |(at, _)| *at).is_ok();
            if problem || changed.binary_search(&ix).is_ok() {
                let color = if problem { theme.danger } else { theme.primary };
                let range = start..start + line.len();
                bars.push(GutterDecoration::new(range).with_color(color));
            }
            start += line.len() + 1;
        }
        self.bars.set(bars, cx);
        cx.notify();
    }

    /// Asks for the renames, or goes to the first line in the way of them.
    fn confirm(&mut self, _: &Enter, window: &mut Window, cx: &mut Context<Self>) {
        match self.checked.problems.first() {
            Some((line, _)) => {
                let at = Position::new(*line as u32, 0);
                self.editor
                    .update(cx, |e, cx| e.set_cursor_position(at, window, cx));
            }
            None => {
                let text = self.editor.read(cx).value();
                cx.emit(Closed(self.batch.renames(&text)));
            }
        }
    }

    fn cancel(&mut self, _: &Escape, _: &mut Window, cx: &mut Context<Self>) {
        let edited = !(self.checked.changed.is_empty() && self.checked.problems.is_empty());
        if edited && !self.leaving {
            self.leaving = true;
            cx.notify();
        } else {
            cx.emit(Closed(Vec::new()));
        }
    }

    /// What the status line says, and whether it's a problem.
    fn status(&self, cx: &App) -> (String, bool) {
        if self.leaving {
            return (t!("rename-esc-again"), false);
        }
        if let Some((line, problem)) = self.checked.problems.first() {
            let problem = problem.to_string();
            return (
                t!("rename-problem", line = line + 1, problem = problem),
                true,
            );
        }
        let line = self.editor.read(cx).cursor_position().line as usize;
        if !self.checked.changed.contains(&line) {
            return (String::new(), false);
        }
        let name = self.batch.paths()[line].file_name().unwrap_or_default();
        (t!("rename-was", name = name.to_string_lossy()), false)
    }
}

impl EventEmitter<Closed> for RenameList {}

impl Focusable for RenameList {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.editor.focus_handle(cx)
    }
}

impl Render for RenameList {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tones = ink::tones(cx);
        let items = self.batch.paths().len();
        let title = t!("rename-title", count = items, folder = self.folder.as_str());
        let changed = self.checked.changed.len();
        let count = t!("rename-changes", changed = changed, count = items);
        let (status, problem) = self.status(cx);
        let keys = t!("rename-keys");
        let left = |id: &'static str, text: String| {
            div()
                .id(id)
                .aria_label(text.clone())
                .test_support()
                .min_w_0()
                .truncate()
                .child(text)
        };
        v_flex()
            .id("rename-list")
            .key_context(CONTEXT)
            .on_action(cx.listener(Self::confirm))
            .on_action(cx.listener(Self::cancel))
            .size_full()
            .map(|list| ink::framed(list, true, cx))
            .child(
                // What's being renamed is the legend on the frame's top line, with the keys
                // at its other end; how it stands is on the bottom line.
                ink::on_top_line()
                    .id("rename-bar")
                    .test_support()
                    .text_size(ink::scaled(12.))
                    .child(
                        ink::legend(cx)
                            .child(left("rename-title", title).font_weight(FontWeight::MEDIUM)),
                    )
                    .child(div().flex_1())
                    .child(ink::legend(cx).flex_none().child(ink::hints(&keys, cx))),
            )
            .child(
                div().flex_1().min_h_0().child(
                    Editor::new(&self.editor)
                        .bordered(false)
                        .bg(cx.theme().background)
                        .h_full()
                        .aria_label(t!("rename-new-names")),
                ),
            )
            .child(
                ink::on_bottom_line()
                    .id("rename-footer")
                    .test_support()
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_size(ink::scaled(12.))
                    .text_color(rgb(tones.quiet))
                    .children((!status.is_empty()).then(|| {
                        ink::legend(cx).child(
                            left("rename-status", status)
                                .when(problem, |this| this.text_color(cx.theme().danger)),
                        )
                    }))
                    .child(div().flex_1())
                    .child(
                        ink::legend(cx).flex_none().child(
                            div()
                                .id("rename-count")
                                .aria_label(count.clone())
                                .test_support()
                                .flex_none()
                                .child(count),
                        ),
                    ),
            )
            .test_support()
    }
}
