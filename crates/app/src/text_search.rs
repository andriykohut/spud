//! The text search. Ctrl+Shift+F opens a popup over the focused pane that
//! looks for text inside every file under its folder ([`spud_core::grep`]):
//! one field for the text, one for which files, the lines that match below
//! them, and the lines around the highlighted one below those. Each pause in
//! typing searches afresh. What it skips is what the finder skips, and
//! Ctrl+I skips nothing.
//!
//! A closed search is kept, so that opening it again carries on with the
//! next match. It comes back while its pane shows the folder it searched or
//! the one the last picked match led to; anywhere else a new one opens.

use std::{ops::Range, path::PathBuf, rc::Rc, sync::Arc, time::Duration};

use futures::{StreamExt as _, channel::mpsc, future};
use gpui_kit::{
    component::{
        ActiveTheme as _, Icon, IconName, IndexPath, Size,
        command::{Command, CommandItem, CommandState},
        h_flex,
        input::{
            Editor, EditorState, Input, InputEvent, InputState, LineDecoration,
            LineDecorationProvider, TextDecoration,
        },
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use spud_core::{
    find::{Skip, grouped},
    grep::{AROUND, Ask, Found, Hit, Line, TextSearch, Wrong},
    t,
};

use crate::{
    keys::TEXT_FIELD,
    layout::{content_width, text_width},
    pane::{Pane, tab_name},
    settings::Store,
    theme as ink,
    viewer::{extension, file_name},
    workspace::Workspace,
};

actions!(text_search, [OtherField, Regex, AllFiles, Again]);

pub(crate) const CONTEXT: &str = "TextSearch";

/// The most lines listed; a search stops there.
const MOST: usize = 1000;

/// How long typing pauses before a search starts.
const PAUSE: Duration = Duration::from_millis(150);

/// How long what the search before listed stays while a new one has no news.
const PATIENCE: Duration = Duration::from_millis(300);

/// How long the popup waits after taking in news before taking in more: at
/// most 60 redraws a second while a big folder is read.
const SETTLE: Duration = Duration::from_millis(16);

/// How wide the popup is, in a window with room for it.
const WIDTH: f32 = 900.;

/// How wide the preview's line numbers are, up to about 9999.
const NUMBERS: f32 = 44.;

/// How tall a line of the preview is, for its text size.
const LINE_HEIGHT: f32 = 1.5;

pub fn bind_keys(cx: &mut App) {
    let field = format!("{CONTEXT} > {TEXT_FIELD}");
    cx.bind_keys([
        KeyBinding::new("tab", OtherField, Some(&field)),
        KeyBinding::new("shift-tab", OtherField, Some(&field)),
        KeyBinding::new(secondary!("r"), Regex, Some(CONTEXT)),
        KeyBinding::new(secondary!("i"), AllFiles, Some(CONTEXT)),
        KeyBinding::new("f5", Again, Some(CONTEXT)),
    ]);
}

/// What the preview shows: a hit and up to `side` lines on each side of it.
struct Preview {
    hit: Hit,
    side: u64,
    editor: Entity<EditorState>,
}

/// A text search, open or kept.
pub struct Searcher {
    list: Entity<CommandState>,
    text: Entity<InputState>,
    files: Entity<InputState>,
    /// The popup's, which holds both fields.
    focus: FocusHandle,
    /// The pane it acts on.
    pub pane: Entity<Pane>,
    root: PathBuf,
    /// The folder the last picked match took the pane to.
    led_to: Option<PathBuf>,
    regex: bool,
    /// Whether it skips nothing, after Ctrl+I.
    all: bool,
    search: Option<TextSearch>,
    /// What's listed: the search's, or until it has news, the one's before.
    found: Found,
    /// Whether what's typed is still being searched for.
    busy: bool,
    /// Whether it was closed before it was done.
    stopped: bool,
    /// What's wrong with what's typed.
    wrong: Option<String>,
    preview: Option<Preview>,
    _pause: Task<()>,
    _wake: Task<()>,
    _subscriptions: Vec<Subscription>,
}

impl Searcher {
    /// Opens a search, focused, over `pane`'s folder; it closes itself when
    /// focus moves elsewhere, such as on a click.
    pub fn open(pane: Entity<Pane>, window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let root = pane.read(cx).dir().to_path_buf();
        let text = cx.new(|cx| InputState::new(window, cx));
        let files = cx.new(|cx| InputState::new(window, cx));
        let focus = cx.focus_handle();
        let on_change = |this: &mut Workspace,
                         _: &Entity<InputState>,
                         event: &InputEvent,
                         window: &mut Window,
                         cx: &mut Context<Workspace>| {
            if let (InputEvent::Change, Some(searcher)) = (event, &mut this.searcher) {
                searcher.typed(window, cx);
            }
        };
        let subscriptions = vec![
            cx.subscribe_in(&text, window, on_change),
            cx.subscribe_in(&files, window, on_change),
            cx.on_focus_out(&focus, window, |this, _, window, cx| {
                this.close_left_searcher(window, cx)
            }),
            // A click that brings the window back can move focus before a frame is drawn,
            // which isn't a focus-out.
            cx.observe_window_activation(window, |_, window, cx| {
                cx.on_next_frame(window, |this, window, cx| {
                    this.close_left_searcher(window, cx)
                });
            }),
        ];
        let searcher = Self {
            list: cx.new(|cx| CommandState::new(window, cx)),
            text,
            files,
            focus,
            pane,
            root,
            led_to: None,
            regex: false,
            all: false,
            search: None,
            found: Found::default(),
            busy: false,
            stopped: false,
            wrong: None,
            preview: None,
            _pause: Task::ready(()),
            _wake: Task::ready(()),
            _subscriptions: subscriptions,
        };
        searcher.focus_text(window, cx);
        searcher
    }

    /// Puts the focus in the text field with its text selected, so that
    /// typing starts a new search.
    pub fn focus_text(&self, window: &mut Window, cx: &mut App) {
        self.text.focus_handle(cx).focus(window, cx);
        self.text.update(cx, |text, cx| text.select_all(window, cx));
    }

    /// Whether opening a search in `pane` brings this one back.
    pub fn belongs_to(&self, pane: &Entity<Pane>, cx: &App) -> bool {
        let dir = pane.read(cx).dir();
        self.pane == *pane && (dir == self.root || self.led_to.as_deref() == Some(dir))
    }

    /// Whether the focus is in the popup.
    pub fn focused(&self, window: &Window, cx: &App) -> bool {
        self.focus.contains_focused(window, cx)
    }

    /// Stops searching; what's found for what's typed stays, for when it's
    /// opened again.
    pub fn stop(&mut self) {
        if self.busy {
            // The rows can still be the search's before.
            let search = self.search.take();
            self.found = search.map(|search| search.found()).unwrap_or_default();
            self.stopped = true;
        }
        self.busy = false;
        self.search = None;
        (self._pause, self._wake) = (Task::ready(()), Task::ready(()));
    }

    /// The match in `row`, or in the highlighted row with `None`. The pane is
    /// taken to be shown its folder.
    pub fn pick(&mut self, row: Option<usize>, cx: &App) -> Option<Hit> {
        let row = row.unwrap_or_else(|| self.highlighted(cx));
        let hit = self.found.hits.get(row)?.clone();
        self.led_to = hit.path().parent().map(Into::into);
        Some(hit)
    }

    /// The highlighted row: the first one until the keys or the mouse move.
    fn highlighted(&self, cx: &App) -> usize {
        self.list.read(cx).selected_index().map_or(0, |ix| ix.row)
    }

    fn switch_field(&self, window: &mut Window, cx: &mut App) {
        let text = self.text.focus_handle(cx);
        let field = if text.is_focused(window) {
            &self.files
        } else {
            &self.text
        };
        field.focus_handle(cx).focus(window, cx);
    }

    /// Searches for what's typed once typing pauses.
    fn typed(&mut self, window: &mut Window, cx: &mut Context<Workspace>) {
        self.search = None;
        self.busy = true;
        self._pause = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            this.update_in(cx, |this, window, cx| {
                if let Some(searcher) = &mut this.searcher {
                    searcher.search(window, cx);
                }
            })
            .ok();
        });
        cx.notify();
    }

    /// Searches afresh for what's typed.
    fn search(&mut self, window: &mut Window, cx: &mut Context<Workspace>) {
        cx.notify();
        // Dropped first, so that it stops reading before the next one starts.
        self.search = None;
        (self._pause, self._wake) = (Task::ready(()), Task::ready(()));
        (self.busy, self.stopped, self.wrong) = (false, false, None);
        let text = self.text.read(cx).value();
        if text.is_empty() {
            self.found = Found::default();
            return;
        }
        let ask = Ask {
            text: text.into(),
            regex: self.regex,
            files: self.files.read(cx).value().into(),
            skip: if self.all {
                Skip::nothing()
            } else {
                Store::get(cx).find_skip()
            },
        };
        let (news, mut heard) = mpsc::unbounded::<()>();
        let notify = Arc::new(move || {
            news.unbounded_send(()).ok();
        });
        match TextSearch::start(&self.root, &ask, MOST, notify) {
            Ok(search) => (self.search, self.busy) = (Some(search), true),
            Err(wrong) => {
                self.found = Found::default();
                self.wrong = Some(match wrong {
                    Wrong::Text(why) => t!("search-wrong-text", why = why),
                    Wrong::Files(pattern) => t!("search-wrong-files", pattern = pattern),
                });
                return;
            }
        }
        self._wake = cx.spawn_in(window, async move |this, cx| {
            let patience = cx.background_executor().timer(PATIENCE);
            future::select(heard.next(), patience).await;
            let mut first = true;
            loop {
                while heard.try_recv().is_ok() {}
                let told = this.update_in(cx, |this, window, cx| {
                    if let Some(searcher) = &mut this.searcher {
                        searcher.take_news(first, window, cx);
                    }
                });
                if told.is_err() {
                    return;
                }
                first = false;
                cx.background_executor().timer(SETTLE).await;
                if heard.next().await.is_none() {
                    return;
                }
            }
        });
    }

    /// Lists what the search has found by now; the `first` time, that replaces
    /// what the one before it listed.
    fn take_news(&mut self, first: bool, window: &mut Window, cx: &mut Context<Workspace>) {
        let Some(search) = &self.search else {
            return;
        };
        self.found = search.found();
        self.busy = self.found.searching;
        // An empty list picks its first row by itself once it has one.
        if first && self.list.read(cx).selected_index().is_some() {
            self.list.update(cx, |list, cx| {
                list.set_selected_index(Some(IndexPath::new(0)), window, cx)
            });
        }
        cx.notify();
    }

    /// Fits the preview to the highlighted line, with up to `side` lines on
    /// each side of it.
    fn follow(&mut self, side: u64, window: &mut Window, cx: &mut Context<Workspace>) {
        let highlighted = self.highlighted(cx);
        let hits = &self.found.hits;
        let Some(hit) = hits.get(highlighted).or(hits.first()) else {
            self.preview = None;
            return;
        };
        let shown = self.preview.as_ref();
        if shown.is_some_and(|shown| shown.hit.is(hit) && shown.side == side) {
            return;
        }
        self.preview = Some(Preview::new(hit.clone(), side, window, cx));
    }

    /// The popup: the fields, the lines that match, the lines around the
    /// highlighted one, then its keys and how much is found.
    pub fn render(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> impl IntoElement + use<> {
        // A press on a row focuses the list; typing goes on in the field.
        if self.focus.contains_focused(window, cx)
            && !self.files.focus_handle(cx).is_focused(window)
            && !self.text.focus_handle(cx).is_focused(window)
        {
            let text = self.text.focus_handle(cx);
            window.defer(cx, move |window, cx| text.focus(window, cx));
        }
        let (rows, side) = room(window, cx);
        self.follow(side, window, cx);
        let tones = ink::tones(cx);
        let theme = cx.theme();
        let (accent, mono) = (theme.blue, theme.mono_font_family.clone());
        let mut before = None;
        let items = self.found.hits.iter().enumerate().map(|(i, hit)| {
            let line = hit.line();
            let at: SharedString = format!("{}:{}", hit.shown(), line.number).into();
            let (text, lit) = line.row();
            let label: SharedString = format!("{at} {text}").into();
            // Only a file's first line has its name at full strength, which sets the files apart.
            let again = before.replace(hit.path()) == Some(hit.path());
            let mono = mono.clone();
            CommandItem::new().label(label.clone()).child(move |_, _| {
                h_flex()
                    .id(("line", i))
                    .aria_label(label.clone())
                    .w_full()
                    .min_w_0()
                    .gap(ink::scaled(14.))
                    .child(
                        div()
                            .flex_none()
                            .w(relative(0.32))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis_start()
                            .text_color(rgb(if again { tones.quiet } else { tones.file }))
                            .child(at.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(mono.clone())
                            .child(
                                StyledText::new(text.clone())
                                    .with_highlights(coloured(&lit, accent)),
                            ),
                    )
                    .test_support()
            })
        });
        let items: Vec<_> = items.collect();
        let title = t!("search-in", folder = tab_name(&self.root));
        let fields = [
            (&self.text, "search-text", t!("cmd-search-inside-files")),
            (&self.files, "search-files", t!("search-files")),
        ];
        for (field, _, placeholder) in &fields {
            field.update(cx, |field, cx| {
                field.set_placeholder(placeholder.clone(), window, cx)
            });
        }
        let [text, files] = fields.map(|(field, id, label)| (field.clone(), id, label));
        let this = cx.entity().downgrade();
        let act = |act: fn(&mut Searcher, &mut Window, &mut Context<Workspace>)| {
            let this = this.clone();
            move |window: &mut Window, cx: &mut App| {
                this.update(cx, |this, cx| {
                    if let Some(searcher) = &mut this.searcher {
                        act(searcher, window, cx);
                    }
                })
                .ok();
            }
        };
        let other_field = act(|searcher, window, cx| searcher.switch_field(window, cx));
        let regex = act(|searcher, window, cx| {
            searcher.regex = !searcher.regex;
            searcher.search(window, cx);
        });
        let all_files = act(|searcher, window, cx| {
            searcher.all = !searcher.all;
            searcher.search(window, cx);
        });
        let again = act(|searcher, window, cx| searcher.search(window, cx));
        let (on_select, on_confirm, on_cancel) = (this.clone(), this.clone(), this);
        let origin = self.pane.focus_handle(cx);
        let list = ink::popup_list_of(rows, Command::new(&self.list), window, cx)
            // The popup has two fields of its own.
            .searchable(false)
            .header(move |_, _, cx| fields_row(&text, &files, cx))
            .items(items)
            // The count line says when nothing matches.
            .empty(|_, _, _| div().id("search-blank").test_support())
            .on_select(move |_, _, cx| {
                on_select.update(cx, |_, cx| cx.notify()).ok();
            })
            .on_confirm(move |picked, window, cx| {
                on_confirm
                    .update(cx, |this, cx| this.pick_line(Some(picked.row), window, cx))
                    .ok();
            })
            .on_cancel(move |window, cx| {
                origin.focus(window, cx);
                let this = on_cancel.clone();
                // The popup is mid-update here; it goes once that's over.
                window.defer(cx, move |_, cx| {
                    this.update(cx, |this, cx| this.close_searcher(cx)).ok();
                });
            });
        let preview = self.preview.as_ref().map(|preview| preview.render(cx));
        ink::popup_layer(
            v_flex()
                .id("text-search")
                .aria_label(title.clone())
                .key_context(CONTEXT)
                .track_focus(&self.focus)
                .on_action(move |_: &OtherField, window, cx| other_field(window, cx))
                .on_action(move |_: &Regex, window, cx| regex(window, cx))
                .on_action(move |_: &AllFiles, window, cx| all_files(window, cx))
                .on_action(move |_: &Again, window, cx| again(window, cx))
                .occlude()
                .w(ink::scaled(WIDTH))
                .min_w_0()
                .map(|popup| ink::popup(popup, title, cx))
                .child(list)
                .children(preview)
                .child(self.last_line(cx))
                .test_support(),
            cx,
        )
    }

    /// The popup's keys, and at the line's other end how much is found.
    fn last_line(&self, cx: &App) -> impl IntoElement + use<> {
        let keys = t!("search-keys");
        let count: SharedString = self.count().into();
        h_flex()
            .flex_none()
            .flex_wrap()
            .px(ink::scaled(12.))
            .pt(ink::scaled(6.))
            .gap_x(ink::scaled(16.))
            .child(
                div()
                    .id("search-keys")
                    .aria_label(keys.clone())
                    .child(ink::hints(&keys, cx))
                    .test_support(),
            )
            .child(div().flex_1())
            .child(
                div()
                    .id("search-count")
                    .aria_label(count.clone())
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_color(rgb(ink::tones(cx).quiet))
                    .child(count)
                    .test_support(),
            )
    }

    /// How much is found, or what's wrong with what's typed, then what goes
    /// for the search as a whole.
    fn count(&self) -> String {
        let found = &self.found;
        let lines = found.hits.len();
        let mut parts = Vec::new();
        if let Some(wrong) = &self.wrong {
            parts.push(wrong.clone());
        } else if found.full {
            parts.push(t!("search-most", count = grouped(lines as u32)));
        } else if lines > 0 {
            let files = t!("search-in-files", count = found.files);
            parts.push(t!(
                "search-lines",
                count = lines,
                shown = grouped(lines as u32),
                files = files
            ));
        } else if self.search.is_some() && !self.busy {
            parts.push(t!("search-none"));
        }
        if self.busy {
            parts.push(t!("find-looking"));
        }
        if self.stopped {
            parts.push(t!("search-stopped"));
        }
        if found.online_only > 0 {
            parts.push(t!("search-online-only", count = found.online_only));
        }
        if self.regex {
            parts.push(t!("search-regex"));
        }
        if self.all {
            parts.push(t!("find-all-files"));
        }
        parts.join(" · ")
    }
}

/// How many rows the list can have, and how many lines the preview can have
/// on each side of the match, for the popup to fit the window.
fn room(window: &mut Window, cx: &mut App) -> (f32, u64) {
    /// What the popup needs besides: the room above it, the fields, the last
    /// line wrapped once, and some below.
    const REST: f32 = 200.;
    let row = ink::popup_row(window, cx);
    let room = window.viewport_size().height - ink::scaled_px(REST, window);
    let fits = |side: &u64| preview_height(*side, cx) + row * 3. <= room;
    let side = (0..=AROUND).rev().find(fits).unwrap_or(0);
    let rows = ((room - preview_height(side, cx)) / row).floor();
    (rows.clamp(2., 9.), side)
}

/// `ranges` of a text, each in `color`.
fn coloured(ranges: &[Range<usize>], color: Hsla) -> Vec<(Range<usize>, HighlightStyle)> {
    let style = HighlightStyle {
        color: Some(color),
        ..HighlightStyle::default()
    };
    let ranges = ranges.iter().filter(|range| !range.is_empty());
    ranges.map(|range| (range.clone(), style)).collect()
}

/// The field for the text and, narrower, the one for which files.
fn fields_row(
    text: &(Entity<InputState>, &'static str, String),
    files: &(Entity<InputState>, &'static str, String),
    cx: &App,
) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let field = |(state, id, label): &(Entity<InputState>, &'static str, String), icon| {
        div()
            .id(*id)
            .aria_label(state.read(cx).value())
            .child(
                Input::new(state)
                    .aria_label(label.clone())
                    .prefix(Icon::new(icon).text_color(theme.muted_foreground))
                    .appearance(false)
                    .p_0(),
            )
            .test_support()
    };
    h_flex()
        .flex_none()
        .border_b_1()
        .border_color(theme.border)
        .child(field(text, IconName::Search).flex_1().min_w_0().px_3())
        .child(
            field(files, IconName::File)
                .w(relative(0.32))
                .px_3()
                .border_l_1()
                .border_color(theme.border),
        )
}

/// Paints a band across one row.
struct Band {
    row: usize,
    color: Hsla,
}

impl LineDecorationProvider for Band {
    fn line_decorations(&self, _: Range<usize>, _: &App) -> Vec<LineDecoration> {
        vec![LineDecoration::new(self.row).with_background(self.color)]
    }
}

impl Preview {
    fn new(hit: Hit, side: u64, window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let theme = cx.theme();
        let (lit, band) = (theme.blue.opacity(0.3), theme.blue.opacity(0.08));
        let mut text = String::new();
        let mut lights = Vec::new();
        let mut row = 0;
        for (at, line) in lines(&hit, side).enumerate() {
            if at > 0 {
                text.push('\n');
            }
            if line.number == hit.line().number {
                row = at;
            }
            let start = text.len();
            text.push_str(&line.text);
            lights.extend(line.lit.iter().filter(|lit| !lit.is_empty()).map(|range| {
                let style = HighlightStyle {
                    background_color: Some(lit),
                    ..HighlightStyle::default()
                };
                TextDecoration::new(range.start + start..range.end + start, style)
            }));
        }
        let hidden = hidden_left(hit.line(), window, cx);
        // Syntect knows a language by its extension or by a file name such as Makefile.
        let language = extension(hit.path()).unwrap_or_else(|| file_name(hit.path()));
        let editor = cx.new(|cx| {
            let mut editor = EditorState::new(window, cx)
                .language(language)
                .line_number(false)
                .folding(false)
                .indent_guides(false)
                .scroll_beyond_last_line(Some(0))
                .soft_wrap(false);
            editor.set_value(text, window, cx);
            editor.create_decorations_collection(lights, cx);
            editor.create_line_decorations_collection(Rc::new(Band { row, color: band }), cx);
            editor.set_scroll_offset(point(-hidden, px(0.)), cx);
            editor
        });
        Self { hit, side, editor }
    }

    /// The lines with their numbers, as tall as when there are lines enough
    /// on both sides of the match, so that the popup keeps its height.
    fn render(&self, cx: &App) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let tones = ink::tones(cx);
        let own = self.hit.line().number;
        let numbers = lines(&self.hit, self.side).map(|line| {
            let color = if line.number == own {
                theme.blue
            } else {
                rgb(tones.faint).into()
            };
            div().text_color(color).child(line.number.to_string())
        });
        let said: Vec<String> = lines(&self.hit, self.side)
            .map(|line| format!("{} {}", line.number, line.text))
            .collect();
        h_flex()
            .id("search-preview")
            .aria_label(said.join("\n"))
            .relative()
            .flex_none()
            .items_start()
            .overflow_hidden()
            .h(preview_height(self.side, cx))
            .border_t_1()
            .border_color(theme.border)
            .font_family(theme.mono_font_family.clone())
            .text_size(theme.mono_font_size)
            .line_height(relative(LINE_HEIGHT))
            .child(
                v_flex()
                    .flex_none()
                    .items_end()
                    .min_w(ink::scaled(NUMBERS))
                    .pt(editor_padding())
                    .children(numbers),
            )
            .child(
                div().flex_1().min_w_0().h_full().child(
                    Editor::new(&self.editor)
                        .readonly(true)
                        .bordered(false)
                        .appearance(false)
                        .h_full(),
                ),
            )
            // It's there to be read: a click in it would take the focus from the fields.
            .child(div().absolute().inset_0().occlude())
            .test_support()
    }
}

/// The room UI Kit's editor leaves above its text and below it.
fn editor_padding() -> Pixels {
    Size::Medium.input_py()
}

/// How tall the preview is with `side` lines on each side of the match.
fn preview_height(side: u64, cx: &App) -> Pixels {
    let lines = (2 * side + 1) as f32;
    cx.theme().mono_font_size * LINE_HEIGHT * lines + editor_padding() * 2.
}

/// How much of the preview's left goes out of sight for the first match in
/// `line` to show: nothing, unless it's too far right.
fn hidden_left(line: &Line, window: &Window, cx: &App) -> Pixels {
    let Some(lit) = line.lit.first() else {
        return px(0.);
    };
    let theme = cx.theme();
    let mono = font(theme.mono_font_family.clone());
    let width = |to: usize| {
        // About as wide as the editor draws a tab, which goes up to the next stop.
        let text = line.text[..to].replace('\t', "  ");
        text_width(window, &text, mono.clone(), theme.mono_font_size)
    };
    let popup = ink::scaled_px(WIDTH, window).min(content_width(window));
    // The numbers and what UI Kit's editor and the popup leave free at the sides.
    let room = popup - ink::scaled_px(NUMBERS + 50., window);
    if width(lit.end) <= room {
        px(0.)
    } else {
        (width(lit.start) - room / 3.).max(px(0.))
    }
}

/// The hit's line and up to `side` lines on each side of it.
fn lines(hit: &Hit, side: u64) -> impl Iterator<Item = &Line> {
    let own = hit.line().number;
    let near = move |line: &&Line| line.number.abs_diff(own) <= side;
    hit.around().iter().filter(near)
}
