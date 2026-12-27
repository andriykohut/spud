//! The full-window viewer Space opens over the file list. It shows a text
//! file with syntax colors, a picture, or Markdown rendered or as source;
//! for a folder or anything else it can't show, a card of what's known
//! about it. Left and Right step through the folder without closing.

use std::{
    io::Read as _,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
};

use crate::{settings::Store, theme as ink};
use gpui_kit::{
    component::{
        ActiveTheme as _, h_flex,
        input::{Editor, EditorState},
        text::{TextView, TextViewState},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use spud_core::{
    Entry, archive, format_size, format_time, i18n::error_text, settings::LINE_NUMBERS, t,
};

actions!(
    viewer,
    [
        CloseViewer,
        PreviousItem,
        NextItem,
        ToggleSource,
        LineUp,
        LineDown,
        PageUp,
        PageDown,
        HalfPageUp,
        HalfPageDown,
        Top,
        Bottom
    ]
);

pub(crate) const CONTEXT: &str = "Viewer";
/// The most of a text file shown; the editor stays quick up to about this many lines.
const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_LINES: usize = 50_000;
/// The biggest picture inside an archive extracted to be shown, unpacked: each
/// one stepped through is extracted whole, and a hostile archive's fake
/// picture could fill the disk.
const MAX_PICTURE_COPY: u64 = 64 * 1024 * 1024;
/// Extensions of the pictures GPUI can draw.
const PICTURES: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "bmp", "tif", "tiff", "ico", "tga", "qoi", "pbm", "pgm",
    "ppm", "pnm", "hdr", "exr", "dds", "ff", "svg",
];

pub fn bind_keys(cx: &mut App) {
    // The text view binds the same keys for its caret; bound after it, these win in the viewer.
    for context in [CONTEXT, "Viewer > Input"] {
        cx.bind_keys([
            KeyBinding::new("space", CloseViewer, Some(context)),
            KeyBinding::new("escape", CloseViewer, Some(context)),
            KeyBinding::new("left", PreviousItem, Some(context)),
            KeyBinding::new("right", NextItem, Some(context)),
            KeyBinding::new("tab", ToggleSource, Some(context)),
            KeyBinding::new("up", LineUp, Some(context)),
            KeyBinding::new("down", LineDown, Some(context)),
            KeyBinding::new("pageup", PageUp, Some(context)),
            KeyBinding::new("pagedown", PageDown, Some(context)),
            KeyBinding::new("home", Top, Some(context)),
            KeyBinding::new("end", Bottom, Some(context)),
        ]);
    }
}

pub struct Viewer {
    /// The folder's items in the order the pane lists them.
    items: Vec<PathBuf>,
    ix: usize,
    shown: Shown,
    focus: FocusHandle,
    /// Scrolls what the text view doesn't scroll itself.
    scroll: ScrollHandle,
    /// The shown item's size for the title, read with it (see [`size`]).
    size: Option<u64>,
    _load: Task<()>,
    /// Stops a folder count when the viewer moves on.
    _counting: Option<Stop>,
}

enum Shown {
    Loading,
    Text {
        editor: Entity<EditorState>,
        lines: usize,
        cut_short: bool,
    },
    Markdown {
        view: Entity<TextViewState>,
        editor: Entity<EditorState>,
        rendered: bool,
    },
    /// The picture at the path, which for one inside an archive is its copy
    /// in the temporary folder.
    Picture(PathBuf),
    Card(Card),
}

/// What's known about an item the viewer doesn't show the contents of.
struct Card {
    /// Each row's message id and its value.
    rows: Vec<(&'static str, String)>,
    /// Why there's no preview, or a folder's contents once counted.
    note: Option<String>,
}

/// Sets its flag when dropped.
pub(crate) struct Stop(pub(crate) Arc<AtomicBool>);

impl Drop for Stop {
    fn drop(&mut self) {
        self.0.store(true, Relaxed);
    }
}

/// What the viewer read of an item, off the UI thread.
enum Loaded {
    Text(String, bool),
    Picture(PathBuf),
    /// A card, and whether the folder it's for is counted on disk next.
    Card(Card, bool),
}

enum Scroll {
    Lines(f32),
    Pages(f32),
    Top,
    Bottom,
}

impl Focusable for Viewer {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Viewer {
    /// Shows `items[ix]`, ready to step through the rest of `items`.
    pub fn new(
        items: Vec<PathBuf>,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self {
            items,
            ix,
            shown: Shown::Loading,
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            size: None,
            _load: Task::ready(()),
            _counting: None,
        };
        cx.observe_global_in::<Store>(window, |this, window, cx| {
            if let Shown::Text { editor, .. } | Shown::Markdown { editor, .. } = &this.shown {
                let numbered = Store::get(cx).switch(&LINE_NUMBERS);
                editor.update(cx, |e, cx| e.set_line_number(numbered, window, cx));
            }
        })
        .detach();
        this.load(window, cx);
        this
    }

    /// The item shown.
    pub fn path(&self) -> &Path {
        &self.items[self.ix]
    }

    /// Reads the current item in the background and shows it.
    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.shown = Shown::Loading;
        self.size = None;
        self._counting = None;
        self.scroll.set_offset(Point::default());
        self.focus.focus(window, cx);
        let path = self.path().to_path_buf();
        let read = cx
            .background_executor()
            .spawn(async move { (read(&path), size(&path)) });
        self._load = cx.spawn_in(window, async move |this, cx| {
            let (loaded, size) = read.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.size = size;
                this.show(loaded, window, cx);
            });
        });
        cx.notify();
    }

    fn show(&mut self, loaded: Loaded, window: &mut Window, cx: &mut Context<Self>) {
        let path = self.path().to_path_buf();
        let ext = extension(&path);
        self.shown = match loaded {
            Loaded::Picture(picture) => Shown::Picture(picture),
            Loaded::Card(card, is_dir) => {
                if is_dir {
                    self.count(path, window, cx);
                }
                Shown::Card(card)
            }
            Loaded::Text(text, cut_short) => {
                // Syntect knows a language by its extension or by a file name such as Makefile.
                let language = ext.clone().unwrap_or_else(|| file_name(&path));
                let lines = text.lines().count();
                let numbered = Store::get(cx).switch(&LINE_NUMBERS);
                let editor = cx.new(|cx| {
                    // A viewer's End shows the last line at the bottom, not half a screen of nothing.
                    let mut editor = EditorState::new(window, cx)
                        .language(language)
                        .scroll_beyond_last_line(Some(0));
                    editor.set_line_number(numbered, window, cx);
                    editor.set_value(text.clone(), window, cx);
                    editor
                });
                if matches!(ext.as_deref(), Some("md" | "markdown")) {
                    let view = cx.new(|cx| TextViewState::markdown(&text, cx));
                    Shown::Markdown {
                        view,
                        editor,
                        rendered: true,
                    }
                } else {
                    editor.update(cx, |e, cx| e.focus(window, cx));
                    Shown::Text {
                        editor,
                        lines,
                        cut_short,
                    }
                }
            }
        };
        cx.notify();
    }

    /// Counts what's in the folder at `path`, adding it to the card when done.
    fn count(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let stop = Arc::new(AtomicBool::new(false));
        self._counting = Some(Stop(stop.clone()));
        let counted = cx
            .background_executor()
            .spawn(async move { count(&path, &stop) });
        cx.spawn_in(window, async move |this, cx| {
            let Some((items, bytes)) = counted.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if let Shown::Card(card) = &mut this.shown {
                    let size = format_size(bytes);
                    card.note = Some(t!("viewer-contents", count = items, size = size));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn previous(&mut self, _: &PreviousItem, window: &mut Window, cx: &mut Context<Self>) {
        if self.ix > 0 {
            self.ix -= 1;
            self.load(window, cx);
        }
    }

    fn next(&mut self, _: &NextItem, window: &mut Window, cx: &mut Context<Self>) {
        if self.ix + 1 < self.items.len() {
            self.ix += 1;
            self.load(window, cx);
        }
    }

    fn toggle_source(&mut self, _: &ToggleSource, window: &mut Window, cx: &mut Context<Self>) {
        if let Shown::Markdown {
            editor, rendered, ..
        } = &mut self.shown
        {
            *rendered = !*rendered;
            if *rendered {
                self.focus.focus(window, cx);
            } else {
                editor.update(cx, |e, cx| e.focus(window, cx));
            }
            self.scroll.set_offset(Point::default());
            cx.notify();
        }
    }

    fn scroll(&mut self, by: Scroll, window: &mut Window, cx: &mut Context<Self>) {
        let to = |y: Pixels, line: Pixels, page: Pixels| match by {
            Scroll::Lines(n) => y - line * n,
            Scroll::Pages(n) => y - (page - line).max(line) * n,
            Scroll::Top => px(0.),
            // Each view clamps the offset to its end.
            Scroll::Bottom => px(-1e9),
        };
        match &self.shown {
            Shown::Text { editor, .. }
            | Shown::Markdown {
                editor,
                rendered: false,
                ..
            } => editor.update(cx, |e, cx| {
                let line = e.line_height().unwrap_or(window.line_height());
                let mut offset = e.scroll_offset();
                offset.y = to(offset.y, line, e.input_bounds().size.height);
                e.set_scroll_offset(offset, cx);
            }),
            Shown::Markdown { view, .. } => {
                let list = view.read(cx).list_state();
                let line = window.line_height();
                let page = (list.viewport_bounds().size.height - line).max(line);
                match by {
                    Scroll::Lines(n) => list.scroll_by(line * n),
                    Scroll::Pages(n) => list.scroll_by(page * n),
                    Scroll::Top => list.scroll_to(ListOffset::default()),
                    Scroll::Bottom => list.scroll_to_end(),
                }
                cx.notify();
            }
            _ => {
                let mut offset = self.scroll.offset();
                let page = self.scroll.bounds().size.height;
                offset.y = to(offset.y, window.line_height(), page)
                    .clamp(-self.scroll.max_offset().y, px(0.));
                self.scroll.set_offset(offset);
                cx.notify();
            }
        }
    }

    /// The header's text: the item's name and what's shown of it.
    fn title(&self) -> String {
        let name = file_name(self.path());
        let size = self.size.map(format_size);
        let what = match &self.shown {
            Shown::Loading => None,
            Shown::Text {
                lines, cut_short, ..
            } => Some(if *cut_short {
                t!("viewer-first-lines", count = *lines)
            } else {
                t!("viewer-lines", count = *lines)
            }),
            Shown::Markdown { rendered, .. } => Some(if *rendered {
                t!("viewer-rendered")
            } else {
                t!("viewer-source")
            }),
            Shown::Picture(_) => Some(t!("viewer-picture")),
            Shown::Card(_) => None,
        };
        [Some(name), size, what]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ")
    }

    /// How far from the editor's left edge its text starts, as last drawn: past the line
    /// numbers when it shows them. `None` when it shows no text.
    #[cfg(test)]
    pub(crate) fn text_start(&self, cx: &App) -> Option<Pixels> {
        let (Shown::Text { editor, .. } | Shown::Markdown { editor, .. }) = &self.shown else {
            return None;
        };
        editor.read(cx).text_origin_offset()
    }
}

impl Render for Viewer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tones = ink::tones(cx);
        let theme = cx.theme();
        let name = file_name(self.path());
        let body = match &self.shown {
            Shown::Loading => div().into_any_element(),
            Shown::Text { editor, .. }
            | Shown::Markdown {
                editor,
                rendered: false,
                ..
            } => Editor::new(editor)
                .readonly(true)
                .bordered(false)
                .bg(theme.background)
                .h_full()
                .aria_label(t!("viewer-text-of", name = name.as_str()))
                .into_any_element(),
            Shown::Markdown { view, .. } => div()
                .id("viewer-markdown")
                .size_full()
                .px_6()
                .py_4()
                .child(TextView::new(view).scrollable(true).selectable(true))
                .test_support()
                .into_any_element(),
            // A flex box: in a block one the picture's full height doesn't resolve, so
            // its aspect ratio sets the height from the width and a tall picture is
            // centred below the window's bottom edge.
            Shown::Picture(path) => div()
                .id("viewer-picture")
                .flex()
                .size_full()
                .p_4()
                .child(
                    img(path.clone())
                        // GPUI keeps an animated picture's frame in element state, which
                        // only an element with an id has: without one a GIF stays still.
                        .id("viewer-image")
                        .size_full()
                        .object_fit(ObjectFit::ScaleDown)
                        .test_support(),
                )
                .test_support()
                .into_any_element(),
            Shown::Card(card) => v_flex()
                .id("viewer-card")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .p_6()
                .gap_1()
                .children(card.rows.iter().enumerate().map(|(ix, (key, value))| {
                    h_flex()
                        .id(("card", ix))
                        .aria_label(format!("{}: {value}", t!(key)))
                        .test_support()
                        .gap_4()
                        .child(
                            div()
                                .w(ink::scaled(96.))
                                .text_color(theme.muted_foreground)
                                .child(t!(key)),
                        )
                        .child(
                            div()
                                .when(*key != "viewer-name", |value| {
                                    value.font_family(theme.mono_font_family.clone())
                                })
                                .child(value.clone()),
                        )
                }))
                .children(card.note.clone().map(|note| {
                    div()
                        .id("card-note")
                        .aria_label(note.clone())
                        .test_support()
                        .pt_2()
                        .text_color(theme.muted_foreground)
                        .child(note)
                }))
                .into_any_element(),
        };
        let title = self.title();
        // The title starts with the name; the rest says what's shown of it.
        let details = title.strip_prefix(name.as_str()).unwrap_or_default();
        // What Tab does, which a Markdown file's details end in, goes with the other keys.
        let (details, hints) = match details.rsplit_once(" \u{b7} Tab ") {
            Some((details, to)) => (details, t!("viewer-keys-tab", to = to)),
            None => (details, t!("viewer-keys")),
        };
        let details = details.to_string();
        v_flex()
            .id("viewer")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::previous))
            .on_action(cx.listener(Self::next))
            .on_action(cx.listener(Self::toggle_source))
            .on_action(
                cx.listener(|this, _: &LineUp, w, cx| this.scroll(Scroll::Lines(-1.), w, cx)),
            )
            .on_action(
                cx.listener(|this, _: &LineDown, w, cx| this.scroll(Scroll::Lines(1.), w, cx)),
            )
            .on_action(
                cx.listener(|this, _: &PageUp, w, cx| this.scroll(Scroll::Pages(-1.), w, cx)),
            )
            .on_action(
                cx.listener(|this, _: &PageDown, w, cx| this.scroll(Scroll::Pages(1.), w, cx)),
            )
            .on_action(
                cx.listener(|this, _: &HalfPageUp, w, cx| this.scroll(Scroll::Pages(-0.5), w, cx)),
            )
            .on_action(
                cx.listener(|this, _: &HalfPageDown, w, cx| this.scroll(Scroll::Pages(0.5), w, cx)),
            )
            .on_action(cx.listener(|this, _: &Top, w, cx| this.scroll(Scroll::Top, w, cx)))
            .on_action(cx.listener(|this, _: &Bottom, w, cx| this.scroll(Scroll::Bottom, w, cx)))
            .size_full()
            .map(|viewer| ink::framed(viewer, true, cx))
            .child(
                // The file's name and what's shown of it are the legend on the frame's top
                // line, and the keys the one at its other end.
                ink::on_top_line()
                    .id("viewer-bar")
                    .test_support()
                    .text_size(ink::scaled(12.))
                    .child(
                        ink::legend(cx)
                            .id("viewer-title")
                            .aria_label(title.clone())
                            .test_support()
                            .gap_0()
                            .overflow_hidden()
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(name.clone()),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .font_family(theme.mono_font_family.clone())
                                    .text_color(rgb(tones.quiet))
                                    .child(details),
                            ),
                    )
                    .child(div().flex_1())
                    .child(ink::legend(cx).flex_none().child(ink::hints(&hints, cx))),
            )
            .child(div().flex_1().min_h_0().child(body))
            .test_support()
    }
}

/// Reads what the viewer shows of `path`: a picture, up to [`MAX_BYTES`]
/// and [`MAX_LINES`] of text, or for anything else a card. An item inside an
/// archive is read through the archive (see [`read_inside`]).
fn read(path: &Path) -> Loaded {
    if inside_archive(path) {
        return read_inside(path);
    }
    let meta = match path.metadata() {
        Ok(meta) => meta,
        Err(e) => return Loaded::Card(card(path, None, Some(error_text(&e))), false),
    };
    if meta.is_dir() {
        return Loaded::Card(card(path, Some(&meta), Some(t!("viewer-counting"))), true);
    }
    if is_picture(path) {
        return Loaded::Picture(path.to_path_buf());
    }
    let mut bytes = Vec::new();
    let read = std::fs::File::open(path)
        .and_then(|f| f.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes));
    if let Err(e) = read {
        return Loaded::Card(card(path, Some(&meta), Some(error_text(&e))), false);
    }
    text(bytes).unwrap_or_else(|| {
        let note = t!("viewer-no-preview");
        Loaded::Card(card(path, Some(&meta), Some(note)), false)
    })
}

/// [`read`] for the item at `path` inside an archive, which never opens
/// `path` itself: a folder's card counts what it holds, a picture is its
/// copy in the temporary folder, and a file's start is read from the archive.
/// A picture bigger than [`MAX_PICTURE_COPY`], or whose size the archive
/// doesn't record, gets its card instead.
fn read_inside(path: &Path) -> Loaded {
    let entry = match archive::entry(path) {
        Ok(entry) => entry,
        Err(e) => return Loaded::Card(card(path, None, Some(error_text(&e))), false),
    };
    let card = |note| Loaded::Card(entry_card(&entry, note), false);
    if entry.is_dir {
        return card(match archive::count(path) {
            Ok((count, bytes)) => t!("viewer-contents", count = count, size = format_size(bytes)),
            Err(e) => error_text(&e),
        });
    }
    if is_picture(path) {
        if !entry.size_known || entry.size > MAX_PICTURE_COPY {
            return card(t!("viewer-extract-first"));
        }
        return archive::local_copy(path).map_or_else(|e| card(error_text(&e)), Loaded::Picture);
    }
    match archive::read_start(path, MAX_BYTES + 1) {
        Ok(bytes) => text(bytes).unwrap_or_else(|| card(t!("viewer-no-preview"))),
        Err(e) => card(error_text(&e)),
    }
}

/// `bytes`, the start of a file, as text cut to [`MAX_BYTES`] and
/// [`MAX_LINES`]; `None` when they hold a NUL byte, which text never does
/// and nearly every binary format does early on.
fn text(mut bytes: Vec<u8>) -> Option<Loaded> {
    if bytes.contains(&0) {
        return None;
    }
    let mut cut_short = bytes.len() > MAX_BYTES;
    bytes.truncate(MAX_BYTES);
    let mut text = String::from_utf8_lossy(&bytes).into_owned();
    if let Some((end, _)) = text.match_indices('\n').nth(MAX_LINES - 1) {
        text.truncate(end);
        cut_short = true;
    }
    Some(Loaded::Text(text, cut_short))
}

/// The size the title gives for `path`: a file's, unpacked for one inside an
/// archive; `None` for a folder or a size the archive doesn't record.
fn size(path: &Path) -> Option<u64> {
    if inside_archive(path) {
        let entry = archive::entry(path).ok()?;
        return (!entry.is_dir && entry.size_known).then_some(entry.size);
    }
    path.metadata()
        .ok()
        .filter(|m| m.is_file())
        .map(|m| m.len())
}

/// Whether `path` leads inside an archive. An archive file itself is a file
/// on disk.
fn inside_archive(path: &Path) -> bool {
    archive::boundary(path).is_some_and(|(_, inner)| !inner.as_os_str().is_empty())
}

fn is_picture(path: &Path) -> bool {
    extension(path).is_some_and(|ext| PICTURES.contains(&ext.as_str()))
}

/// The card for `entry`, an item inside an archive, with `note` under its rows.
fn entry_card(entry: &Entry, note: String) -> Card {
    let kind = if entry.is_dir {
        "viewer-folder"
    } else {
        "viewer-file"
    };
    let mut rows = vec![
        ("viewer-name", entry.name.clone()),
        ("viewer-kind", t!(kind)),
    ];
    if !entry.is_dir && entry.size_known {
        rows.push(("viewer-size", format_size(entry.size)));
    }
    if let Some(time) = entry.modified {
        rows.push(("viewer-modified", format_time(time)));
    }
    Card {
        rows,
        note: Some(note),
    }
}

/// The card for `path`, with `note` under its rows.
fn card(path: &Path, meta: Option<&std::fs::Metadata>, note: Option<String>) -> Card {
    let mut rows = vec![("viewer-name", file_name(path))];
    if let Some(meta) = meta {
        let link = path.symlink_metadata().is_ok_and(|m| m.is_symlink());
        let kind = match (link, meta.is_dir()) {
            (true, _) => "viewer-link",
            (false, true) => "viewer-folder",
            (false, false) => "viewer-file",
        };
        rows.push(("viewer-kind", t!(kind)));
        if meta.is_file() {
            rows.push(("viewer-size", format_size(meta.len())));
        }
        if let Ok(time) = meta.modified() {
            rows.push(("viewer-modified", format_time(time)));
        }
        if let Ok(time) = meta.created() {
            rows.push(("viewer-created", format_time(time)));
        }
        rows.push(("viewer-permissions", permissions(meta)));
    }
    Card { rows, note }
}

#[cfg(unix)]
fn permissions(meta: &std::fs::Metadata) -> String {
    use std::os::unix::fs::PermissionsExt as _;
    let mode = meta.permissions().mode();
    let bits = "rwxrwxrwx".chars().enumerate();
    bits.map(|(i, c)| if mode & (0o400 >> i) != 0 { c } else { '-' })
        .collect()
}

#[cfg(not(unix))]
fn permissions(meta: &std::fs::Metadata) -> String {
    if meta.permissions().readonly() {
        t!("viewer-read-only")
    } else {
        t!("viewer-read-write")
    }
}

/// How many items are inside the folder at `path`, at any depth, and their
/// total size; `None` once `stop` is set. Links are counted, not followed.
fn count(path: &Path, stop: &AtomicBool) -> Option<(u64, u64)> {
    let (mut items, mut bytes) = (0, 0);
    let mut folders = vec![path.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            if stop.load(Relaxed) {
                return None;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            items += 1;
            if meta.is_dir() {
                folders.push(entry.path());
            } else {
                bytes += meta.len();
            }
        }
    }
    Some((items, bytes))
}

pub(crate) fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

pub(crate) fn extension(path: &Path) -> Option<String> {
    path.extension().map(|e| e.to_string_lossy().to_lowercase())
}
