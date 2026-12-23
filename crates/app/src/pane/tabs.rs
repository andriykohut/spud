//! Tabs: each pane's list of places, the one it shows, and the tab row.

use super::*;

/// One of a pane's folders. The shown tab's folder, order, cursor and marks
/// live in the pane itself while it's shown; the others wait here.
pub(super) struct Tab {
    /// Tells tabs apart for the session, since two tabs can show one folder.
    pub(super) id: u64,
    pub(super) dir: PathBuf,
    pub(super) sort: Sort,
    /// The cursor's item, and its row for when that item is gone.
    pub(super) select: Option<PathBuf>,
    pub(super) row: Option<usize>,
    pub(super) mark: HashSet<PathBuf>,
    pub(super) history: History,
}

/// A tab being dragged along its pane's tab row.
struct DraggedTab {
    pane: EntityId,
    id: u64,
}

impl Pane {
    /// The shown tab, by the id that tells it apart for the session.
    pub fn shown_tab(&self) -> u64 {
        self.tabs[self.shown].id
    }

    /// How many tabs the pane has.
    pub fn tab_count(&self) -> usize {
        self.tabs.len()
    }

    /// Draws the tab row or not, as `on` says.
    pub fn set_tab_row(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.tab_row != on {
            self.tab_row = on;
            cx.notify();
        }
    }

    /// Copies the shown folder's order, cursor and marks into its tab. While
    /// a listing is on its way the rows on screen aren't the ones coming, so
    /// the tab keeps the cursor and marks that listing was started with.
    pub(super) fn save_shown(&mut self, cx: &App) {
        let sort = self.sort(cx);
        let loading = self.table.read(cx).delegate().loading;
        let held = (!loading).then(|| self.held(cx));
        let tab = &mut self.tabs[self.shown];
        tab.sort = sort;
        if let Some((select, row, mark)) = held {
            (tab.select, tab.row, tab.mark) = (select, row, mark);
        }
    }

    /// Shows tab `ix` as it was left.
    fn show_tab(&mut self, ix: usize, cx: &mut Context<Self>) {
        // A click on a row drawn before a tab closed can name a tab that's gone.
        if ix == self.shown || ix >= self.tabs.len() {
            return;
        }
        self.save_shown(cx);
        self.shown = ix;
        self.load_shown(cx);
    }

    /// Lists the shown tab's folder in its order, with its cursor and marks.
    fn load_shown(&mut self, cx: &mut Context<Self>) {
        let tab = &self.tabs[self.shown];
        let on_top = Store::get(cx).switch(&FOLDERS_ON_TOP);
        let (dir, sort, select, row, mark) = (
            tab.dir.clone(),
            tab.sort.with_folders_first(on_top),
            tab.select.clone(),
            tab.row,
            tab.mark.clone(),
        );
        self.table.update(cx, |t, _| t.delegate_mut().sort = sort);
        self.list(dir, select, row, mark, true, cx);
        cx.notify();
    }

    /// Opens a tab on `dir` after the shown one, in the shown tab's order,
    /// with the cursor on `select`, and shows it; does nothing while tabs are
    /// off in the settings.
    pub(super) fn open_tab(
        &mut self,
        dir: PathBuf,
        select: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        if !Store::get(cx).switch(&TABS) {
            return;
        }
        let tab = Tab {
            id: self.next_tab,
            dir,
            sort: self.sort(cx),
            select,
            row: None,
            mark: HashSet::new(),
            history: History::default(),
        };
        self.next_tab += 1;
        self.tabs.insert(self.shown + 1, tab);
        self.show_tab(self.shown + 1, cx);
    }

    /// Closes tab `ix`, unless it's the only one; closing the shown tab
    /// shows the one after it, or the one before when it was the last.
    pub(super) fn close_tab(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.tabs.len() < 2 || ix >= self.tabs.len() {
            return;
        }
        self.tabs.remove(ix);
        if ix == self.shown {
            self.shown = ix.min(self.tabs.len() - 1);
            self.load_shown(cx);
        } else {
            if ix < self.shown {
                self.shown -= 1;
            }
            cx.notify();
        }
    }

    /// Opens the folder or archive in row `row`, if it is one, in a new tab.
    pub(super) fn open_in_new_tab_at(&mut self, row: usize, cx: &mut Context<Self>) {
        let entry = self.table.read(cx).delegate().entries.get(row);
        if let Some(path) = entry.filter(|e| goes_in(e)).map(|e| e.path.clone()) {
            self.open_tab(path, None, cx);
        }
    }

    /// Runs `step` with the pane's tabs, if tabs are on in the settings.
    pub(super) fn with_tabs(
        &mut self,
        cx: &mut Context<Self>,
        step: impl FnOnce(&mut Self, &mut Context<Self>),
    ) {
        if Store::get(cx).switch(&TABS) {
            step(self, cx);
        }
    }

    /// Shows tab `ix`, counted from 0, if there is one.
    pub(super) fn go_to_tab(&mut self, ix: usize, cx: &mut Context<Self>) {
        if ix < self.tabs.len() {
            self.show_tab(ix, cx);
        }
    }

    /// Shows the tab `step` tabs on from the shown one, wrapping around.
    pub(super) fn step_tab(&mut self, step: usize, cx: &mut Context<Self>) {
        let count = self.tabs.len();
        self.show_tab((self.shown + step) % count, cx);
    }

    /// Moves tab `from` to place `to`; the shown tab stays shown.
    pub(super) fn move_tab(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        let shown = self.shown_tab();
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        self.shown = self.tabs.iter().position(|t| t.id == shown).unwrap_or(to);
        cx.notify();
    }

    /// Notes where the tab being dragged would go: the gap between tabs nearest
    /// the pointer, while that's on the row the tab came from.
    fn drag_tab(&mut self, ev: &DragMoveEvent<DraggedTab>, _: &mut Window, cx: &mut Context<Self>) {
        let (dragged, at) = (ev.drag(cx), ev.event.position);
        let here = dragged.pane == cx.entity_id() && ev.bounds.contains(&at);
        let from = self.tabs.iter().position(|t| t.id == dragged.id);
        let gap = from.filter(|_| here).and_then(|from| {
            let x = at.x - self.tab_scroll.offset().x;
            let gap = (0..self.tabs.len())
                .filter_map(|ix| self.tab_scroll.bounds_for_item(ix))
                .filter(|tab| tab.center().x < x)
                .count();
            (gap != from && gap != from + 1).then_some(gap)
        });
        if self.tab_gap != gap {
            self.tab_gap = gap;
            cx.notify();
        }
    }

    /// Moves the tab let go of on the row to where the line showed it would go.
    fn drop_tab(&mut self, dragged: &DraggedTab, cx: &mut Context<Self>) {
        let from = self.tabs.iter().position(|t| t.id == dragged.id);
        if let Some((from, gap)) = from.zip(self.tab_gap.take()) {
            self.move_tab(from, if gap > from { gap - 1 } else { gap }, cx);
        }
    }

    /// The row of the pane's tabs in a pane `width` wide, each named after its
    /// folder, the shown one lit with a line under it. Names too long for the
    /// row are cut down to a shared width, but not below their first few
    /// letters; past that the row scrolls, with a mark at each end that has
    /// more beyond it. The shown tab is brought into view whenever it, the
    /// tabs, their names, the width or the text size change.
    pub(super) fn tab_row(
        &mut self,
        active: bool,
        width: Pixels,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let tones = ink::tones(cx);
        // Whole pixels throughout: the layout rounds to them, and fractions would add up past
        // the row's end.
        let scaled = |pixels: f32| ink::scaled_px(pixels, window).round();
        let (pad, gap, mark_gap) = (scaled(14.), scaled(16.), scaled(6.));
        let font = window.text_style().font();
        let size = ink::scaled_px(PATH_TEXT, window);
        let measure = |text: &str| text_width(window, text, font.clone(), size).ceil();
        let shortest = measure("nnnn\u{2026}");
        let mark = measure("\u{d7}");
        let close = if self.tabs.len() > 1 {
            mark + mark_gap
        } else {
            px(0.)
        };
        let names: Vec<String> = (0..self.tabs.len())
            .map(|ix| {
                tab_name(if ix == self.shown {
                    &self.dir
                } else {
                    &self.tabs[ix].dir
                })
            })
            .collect();
        let natural: Vec<Pixels> = names.iter().map(|name| measure(name)).collect();
        let least: Vec<Pixels> = natural.iter().map(|&w| w.min(shortest)).collect();
        let count = names.len() as f32;
        let viewport = (width - pad * 2.).floor();
        let room = viewport - gap * (count - 1.) - close * count;
        let widths = fit_names(&natural, &least, room);
        let starts: Vec<Pixels> = widths
            .iter()
            .scan(px(0.), |x, &w| {
                let start = *x;
                *x += w + close + gap;
                Some(start)
            })
            .collect();
        let content = starts[starts.len() - 1] + widths[widths.len() - 1] + close;
        let fit = (
            self.shown,
            self.tabs.len(),
            width,
            window.rem_size(),
            content,
        );
        if self.tab_fit != fit {
            self.tab_fit = fit;
            let (start, end) = (
                starts[self.shown],
                starts[self.shown] + widths[self.shown] + close,
            );
            let mut offset = self.tab_scroll.offset().x;
            if start + offset < px(0.) {
                offset = -start;
            } else if end + offset > viewport {
                offset = viewport - end;
            }
            let offset = offset.max(viewport - content).min(px(0.));
            self.tab_scroll.set_offset(point(offset, px(0.)));
        }
        // The end marks follow the row as laid out, which may be a pixel or two off the width
        // reckoned here.
        let offset = self.tab_scroll.offset().x;
        let more_left = offset < px(-0.5);
        let more_right = -offset < self.tab_scroll.max_offset().x - px(0.5);
        let (here, line) = if active {
            (cx.theme().foreground, cx.theme().blue)
        } else {
            (
                rgb(tones.folder_inactive).into(),
                rgb(tones.tick_inactive).into(),
            )
        };
        // A tab let go of right after a key press isn't dropped on the row (see [`drop_catcher`]).
        if !cx.has_active_drag() {
            self.tab_gap = None;
        }
        let drop_line = self.tab_gap.map(|ix| {
            let middle = match starts.get(ix) {
                Some(&start) => start - gap / 2.,
                None => content + gap / 2.,
            };
            let thick = scaled(2.);
            let x = (pad + middle + offset - thick / 2.).clamp(px(0.), width - thick);
            div()
                .id("tab-drop")
                .test_support()
                .absolute()
                .left(x)
                .top_0()
                .bottom_0()
                .w(thick)
                .bg(cx.theme().blue)
        });
        let surface = cx.theme().background;
        let faint = rgb(tones.faint);
        let closable = self.tabs.len() > 1;
        let more = |id: &'static str, mark: &'static str| {
            div()
                .id(id)
                .test_support()
                .absolute()
                .top_0()
                .bottom_0()
                .flex()
                .items_center()
                .px(ink::scaled(4.))
                .bg(surface)
                .text_color(faint)
                .child(mark)
        };
        let tabs = names
            .into_iter()
            .zip(widths)
            .enumerate()
            .map(|(ix, (name, width))| {
                let shown = ix == self.shown;
                let label = if shown {
                    t!("pane-tab-shown", name = name.as_str())
                } else {
                    name.clone()
                };
                let group = SharedString::from(format!("tab-{ix}"));
                let dragged = DraggedTab {
                    pane: cx.entity_id(),
                    id: self.tabs[ix].id,
                };
                let drag_label = SharedString::from(name.clone());
                div()
                    .id(("tab", ix))
                    .aria_label(label)
                    .test_support()
                    .group(group.clone())
                    .relative()
                    .flex_none()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap(mark_gap)
                    .cursor_pointer()
                    .when(shown, |tab| {
                        tab.text_color(here).child(
                            div()
                                .absolute()
                                .left_0()
                                .w(width)
                                .bottom_0()
                                .h(ink::scaled(2.))
                                .bg(line),
                        )
                    })
                    .when(!shown, |tab| tab.hover(|tab| tab.text_color(here)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.show_tab(ix, cx);
                        this.focus_handle(cx).focus(window, cx);
                    }))
                    .on_mouse_down(
                        MouseButton::Middle,
                        cx.listener(move |this, _, _, cx| this.close_tab(ix, cx)),
                    )
                    .on_drag(dragged, move |_, offset, _, cx| {
                        let label = drag_label.clone();
                        cx.new(|_| DragLabel { label, offset })
                    })
                    .child(div().w(width).truncate().child(name))
                    // The close mark keeps its room while hidden, so names don't move under the pointer.
                    .when(closable, |tab| {
                        tab.child(
                            div()
                                .id(("tab-close", ix))
                                .test_support()
                                .flex_none()
                                .w(mark)
                                .text_color(transparent_black())
                                .group_hover(group, |mark| mark.text_color(faint))
                                .hover(|mark| mark.text_color(here))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.close_tab(ix, cx);
                                }))
                                .child("\u{d7}"),
                        )
                    })
            });
        div()
            .relative()
            .flex_none()
            .h(ink::scaled(24.))
            .px(pad)
            .on_drag_move(cx.listener(Self::drag_tab))
            .on_drop(cx.listener(|this, tab: &DraggedTab, _, cx| this.drop_tab(tab, cx)))
            .child(
                h_flex()
                    .id("tabs")
                    .test_support()
                    .size_full()
                    .gap(gap)
                    .overflow_x_scroll()
                    .track_scroll(&self.tab_scroll)
                    .text_size(ink::scaled(PATH_TEXT))
                    .text_color(rgb(tones.quiet))
                    .children(tabs),
            )
            .when(more_left, |row| {
                row.child(more("tabs-more-left", "\u{2039}").left_0())
            })
            .when(more_right, |row| {
                row.child(more("tabs-more-right", "\u{203a}").right_0())
            })
            .children(drop_line)
    }
}

/// The name a tab on `dir` goes by: the path bar's last part.
pub(crate) fn tab_name(dir: &Path) -> String {
    path_parts(dir)
        .pop()
        .map(|(name, _)| name)
        .unwrap_or_default()
}
