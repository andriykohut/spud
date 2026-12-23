//! The file table: how a pane's rows are drawn, clicked and sized, and the
//! right-click menus on them.

use super::*;

pub(super) struct Files {
    pub(super) entries: Vec<Entry>,
    pub(super) marks: Marks,
    pub(super) loading: bool,
    /// Row and position of a left-button press that may turn into a drag out of the window.
    pub(super) press: Option<(usize, Point<Pixels>)>,
    /// The row being renamed and the field holding its new name.
    pub(super) rename: Option<(usize, Entity<InputState>)>,
    /// Items cut to the clipboard, shown dimmed.
    pub(super) cut: HashSet<PathBuf>,
    /// The cursor's row, whether the pane has the focus, and the width left
    /// for names: what the pane knows and the rows are drawn from.
    pub(super) cursor: Option<usize>,
    pub(super) active: bool,
    /// Whether the folder is inside an archive, which nothing changes or
    /// drags out of.
    pub(super) in_archive: bool,
    /// Whether each name has its kind's icon before it, and is drawn in its
    /// kind's colour, as the settings say.
    pub(super) icons: bool,
    pub(super) colours: bool,
    pub(super) name_width: Pixels,
    /// The widths of the Size and Modified columns, measured in the fonts the window draws.
    pub(super) size_width: Pixels,
    pub(super) modified_width: Pixels,
    /// How many columns there's room for, from the left: Name, Size, Modified.
    pub(super) columns: usize,
    /// How much bigger than at the default text size the columns are drawn.
    pub(super) scale: f32,
    /// How wide the vim keys' gutter of row numbers is; `None` with the
    /// default keys, which draw a dot on marked rows in its place.
    pub(super) gutter: Option<Pixels>,
    /// The order `entries` are in.
    pub(super) sort: Sort,
    /// The folder row lit as where files dragged over the pane would go.
    pub(super) drop_row: Option<usize>,
    /// Where visual mode started its range, which runs from here to the
    /// cursor; `None` outside visual mode.
    pub(super) visual: Option<usize>,
    /// The text the `/` line looks for, whose match the cursor row lights.
    pub(super) found: Option<String>,
    /// The pane, told when a header is clicked, when files are dragged over
    /// a folder row, and when a drag out of the window fails.
    pub(super) pane: WeakEntity<Pane>,
    /// The table's own focus, where the right-click menu's commands run.
    pub(super) focus: Option<FocusHandle>,
    /// The row menu Shift+F10 opened, drawn under the cursor row, and what
    /// forgets it as it closes.
    pub(super) key_menu: Option<(Entity<PopupMenu>, Subscription)>,
}

/// The rows' height, at the default text size.
pub(super) const ROW_HEIGHT: f32 = 22.;

impl Files {
    /// The rows of the visual range when the cursor is on `cursor`, in
    /// order; `None` outside visual mode or with no rows. A range whose
    /// start is past the listing's end, after a refresh dropped rows, starts
    /// at the last row.
    pub(super) fn range(&self, cursor: Option<usize>) -> Option<RangeInclusive<usize>> {
        let last = self.entries.len().checked_sub(1)?;
        let (start, cursor) = (self.visual?.min(last), cursor?.min(last));
        Some(start.min(cursor)..=start.max(cursor))
    }
}

impl TableDelegate for Files {
    fn columns_count(&self, _: &App) -> usize {
        self.columns
    }

    fn rows_count(&self, _: &App) -> usize {
        self.entries.len()
    }

    fn column(&self, col_ix: usize, _: &App) -> Column {
        let edges = |left: f32, right: f32| Edges {
            left: px(left) * self.scale,
            right: px(right) * self.scale,
            ..Default::default()
        };
        let column = match col_ix {
            0 => {
                let mut paddings = edges(14., 8.);
                paddings.left += self.gutter.unwrap_or_default();
                Column::new("name", t!("pane-column-name").to_uppercase())
                    .width(self.name_width)
                    .paddings(paddings)
            }
            1 => Column::new("size", t!("pane-column-size").to_uppercase())
                .width(self.size_width)
                .paddings(edges(0., 8.))
                .text_right(),
            _ => Column::new("modified", t!("pane-column-modified").to_uppercase())
                .width(self.modified_width)
                .paddings(edges(6., 14.))
                .text_right(),
        };
        column.resizable(false).movable(false)
    }

    fn render_th(
        &mut self,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let tones = ink::tones(cx);
        // What the header is called, and each way round as its accessible name says it.
        let (by, name, ways) = match col_ix {
            0 => (
                SortBy::Name,
                "pane-column-name",
                ["pane-sort-a-to-z", "pane-sort-z-to-a"],
            ),
            1 => (
                SortBy::Size,
                "pane-column-size",
                ["pane-sort-smallest-first", "pane-sort-largest-first"],
            ),
            _ => (
                SortBy::Modified,
                "pane-column-modified",
                ["pane-sort-oldest-first", "pane-sort-newest-first"],
            ),
        };
        let sorted = self.sort.by == by;
        let (name, way) = (t!(name), t!(ways[usize::from(self.sort.descending)]));
        let arrow = || {
            div()
                .text_size(ink::scaled(ARROW_TEXT))
                .child(if self.sort.descending { "▼" } else { "▲" })
        };
        let pane = self.pane.clone();
        h_flex()
            .id(("sort-by", col_ix))
            .aria_label(if sorted {
                format!("{name}, {way}")
            } else {
                name
            })
            .test_support()
            .w_full()
            .gap_1()
            .when(col_ix > 0, |th| th.justify_end())
            .text_size(ink::scaled(HEADER_TEXT))
            .when(sorted, |th| {
                th.text_color(rgb(if self.active {
                    tones.bright
                } else {
                    tones.folder_inactive
                }))
            })
            .cursor_pointer()
            .on_click(cx.listener(move |_, _, _, cx| {
                // The pane re-sorts through this table, so it waits until the click is handled.
                let pane = pane.clone();
                cx.defer(move |cx| {
                    pane.update(cx, |pane, cx| {
                        let sort = pane.sort(cx).pick(by);
                        pane.set_sort(sort, cx);
                    })
                    .ok();
                });
            }))
            // The arrow goes on the label's inner side, keeping the right-aligned labels flush
            // with the numbers under them.
            .when(sorted && col_ix > 0, |th| th.child(arrow()))
            .child(self.column(col_ix, cx).name)
            .when(sorted && col_ix == 0, |th| th.child(arrow()))
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let tones = ink::tones(cx);
        h_flex()
            .size_full()
            .justify_center()
            .text_color(rgb(tones.faint))
            .child(t!("pane-empty-folder"))
    }

    /// The right-click menu for a row: [`row_menu`]. The folder's menu, past
    /// the last row, is [`folder_menu`].
    fn context_menu(
        &mut self,
        row: usize,
        menu: PopupMenu,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> PopupMenu {
        // The table outlines the right-clicked row until this is cleared, over the cursor row that
        // already shows it; the menu is built once, as it opens, so it no longer needs the row.
        let table = cx.entity();
        cx.defer(move |cx| table.update(cx, |table, cx| table.set_right_clicked_row(None, cx)));
        row_menu(self, row, menu, cx)
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let tones = ink::tones(cx);
        let e = &self.entries[row_ix];
        let theme = cx.theme();
        let lit = self.active && self.cursor == Some(row_ix);
        if col_ix > 0 {
            let text = match col_ix {
                1 if e.is_dir => String::new(),
                1 if !e.size_known => String::new(),
                // The column's header says it's a size, so plain bytes go without a unit.
                1 if e.size < 1024 => e.size.to_string(),
                1 => format_size(e.size),
                _ => e.modified.map(format_modified).unwrap_or_default(),
            };
            // A size's unit and a date's time of day step back from the figures before them.
            let after = match col_ix {
                1 => text.rfind(char::is_alphabetic),
                _ => text.find(' '),
            };
            let fainter = after.map(|at| {
                let faint = HighlightStyle {
                    color: Some(
                        rgb(match (lit, self.active) {
                            (true, _) => tones.file,
                            (_, true) => tones.faint,
                            (_, false) => tones.separator,
                        })
                        .into(),
                    ),
                    ..Default::default()
                };
                (at..text.len(), faint)
            });
            return div()
                .id((if col_ix == 1 { "size" } else { "modified" }, row_ix))
                .aria_label(text.clone())
                .test_support()
                .font_family(theme.mono_font_family.clone())
                .text_size(theme.mono_font_size)
                .text_color(match (lit, self.active) {
                    (true, _) => rgb(tones.bright).into(),
                    (_, true) => theme.muted_foreground,
                    (_, false) => rgb(tones.quiet).into(),
                })
                .child(StyledText::new(text).with_highlights(fainter))
                .into_any_element();
        }
        let kind = Kind::of(&e.name, e.is_dir);
        let (icon, kind_name, tint) = kind_look(kind, cx);
        // The kind's colour as this row draws it; a pane without the focus draws it dimmer.
        let dimmed = |tint: Hsla| if self.active { tint } else { tint.opacity(0.5) };
        let coloured = tint.filter(|_| self.colours);
        let icon_color = match (lit, e.hidden, tint) {
            (true, ..) => rgb(tones.bright).into(),
            (_, true, _) => rgb(tones.quiet).into(),
            (_, _, Some(tint)) => dimmed(tint),
            (_, _, None) if self.active => rgb(tones.file_inactive).into(),
            (_, _, None) => rgb(tones.quiet).into(),
        };
        let icon = self.icons.then(|| {
            div()
                .id(("icon", row_ix))
                .aria_label(t!(kind_name))
                .test_support()
                .flex_none()
                .mr(ink::scaled(7.))
                .child(
                    Icon::default()
                        .data(icon)
                        .size(ink::scaled(13.))
                        .text_color(icon_color),
                )
        });
        if let Some((row, input)) = &self.rename
            && *row == row_ix
        {
            let problem = problem(input, cx, |name| ops::rename_problem(&e.path, name));
            return h_flex()
                .w_full()
                .children(icon)
                .child(name_field(input, problem.map(Message::Problem), cx))
                .into_any_element();
        }
        let color = if self.marks.is_marked(row_ix) {
            theme.yellow
        } else {
            match (lit, self.active, e.is_dir) {
                (true, ..) => rgb(tones.bright).into(),
                _ if e.hidden => rgb(tones.quiet).into(),
                _ if coloured.is_some() => coloured.map(dimmed).unwrap_or_default(),
                (_, true, true) => theme.foreground,
                (_, true, false) => rgb(tones.file).into(),
                (_, false, true) => rgb(tones.folder_inactive).into(),
                (_, false, false) => rgb(tones.file_inactive).into(),
            }
        };
        // A name too long for its column ends in "…", a folder's in "…/". The
        // slash is part of the text: drawn after it, it would sit past the room
        // a cut name leaves unused. It draws fainter than the name, and so does
        // a file's extension.
        let slash = if e.is_dir {
            let faint = match coloured {
                Some(_) if !lit => HighlightStyle {
                    fade_out: Some(0.55),
                    ..Default::default()
                },
                _ => HighlightStyle {
                    color: Some(rgb(tones.faint).into()),
                    ..Default::default()
                },
            };
            Some((e.name.len()..e.name.len() + 1, faint))
        } else {
            let faded = HighlightStyle {
                fade_out: Some(0.45),
                ..Default::default()
            };
            extension_start(&e.name)
                .filter(|_| !e.hidden)
                .map(|at| (at..e.name.len(), faded))
        };
        let found = (self.found.as_deref())
            .filter(|_| self.cursor == Some(row_ix))
            .and_then(|typed| vim::match_range(&e.name, typed))
            .map(|range| {
                let lit = HighlightStyle {
                    color: Some(theme.background),
                    background_color: Some(theme.blue),
                    ..Default::default()
                };
                (range, lit)
            });
        let highlights = vim::with_match(slash, found);
        let text = if e.is_dir {
            format!("{}/", e.name)
        } else {
            e.name.clone()
        };
        h_flex()
            .w_full()
            .min_w_0()
            .text_color(color)
            .children(icon)
            .child(
                div()
                    .id(("name", row_ix))
                    .test_support()
                    .min_w_0()
                    .truncate()
                    .when(e.is_dir, |name| {
                        name.text_overflow(TextOverflow::Truncate("…/".into()))
                    })
                    .child(StyledText::new(text).with_highlights(highlights)),
            )
            .when(e.is_dir, |name| name.font_weight(FontWeight::MEDIUM))
            .into_any_element()
    }

    /// The name a screen reader says for the row, with what its look alone
    /// tells: whether it's a folder, hidden, marked or cut. The size and time
    /// cells label their own text.
    fn cell_label(&self, row_ix: usize, col_ix: usize, _: &App) -> Option<SharedString> {
        let e = self.entries.get(row_ix).filter(|_| col_ix == 0)?;
        let mut name = e.name.clone();
        for (is_so, saying_so) in [
            (e.is_dir, "pane-folder"),
            (e.hidden, "pane-hidden"),
            (self.marks.is_marked(row_ix), "pane-marked-item"),
            (self.cut.contains(&e.path), "pane-cut"),
        ] {
            if is_so {
                name = t!(saying_so, name = name);
            }
        }
        Some(name.into())
    }

    fn render_tr(
        &mut self,
        row_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        let tones = ink::tones(cx);
        let theme = cx.theme();
        let (fill, tick) = if self.active {
            (tones.cursor, theme.blue)
        } else {
            (tones.cursor_inactive, rgb(tones.tick_inactive).into())
        };
        let marked = theme.yellow;
        let accent = theme.blue;
        let renaming = self.rename.as_ref().is_some_and(|(row, _)| *row == row_ix);
        let pane = self.pane.clone();
        let row = div()
            .id(("row", row_ix))
            .on_mouse_down(MouseButton::Middle, move |_, _, cx| {
                pane.update(cx, |pane, cx| pane.open_in_new_tab_at(row_ix, cx))
                    .ok();
            })
            .relative()
            .when(
                self.entries
                    .get(row_ix)
                    .is_some_and(|e| self.cut.contains(&e.path)),
                |row| row.opacity(0.5),
            )
            .when(self.cursor == Some(row_ix), |row| {
                row.children(self.key_menu.as_ref().map(|(menu, _)| {
                    div().absolute().left_0().bottom_0().child(
                        deferred(
                            anchored()
                                .snap_to_window_with_margin(px(8.))
                                .child(menu.clone()),
                        )
                        .with_priority(1),
                    )
                }))
                .child(div().absolute().inset_0().bg(rgb(fill)))
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top(ink::scaled(3.))
                        .bottom(ink::scaled(3.))
                        .w(ink::scaled(2.))
                        .rounded(ink::scaled(1.))
                        .bg(tick),
                )
            })
            .when_some(self.gutter.zip(self.cursor), |row, (gutter, cursor)| {
                // The cursor row shows its place, counted from 1; the others
                // how far they are from it, as vim's relative numbers do.
                let (number, color) = match row_ix.abs_diff(cursor) {
                    0 if self.active => (row_ix + 1, theme.blue),
                    0 => (row_ix + 1, rgb(tones.quiet).into()),
                    away => (away, rgb(tones.faint).into()),
                };
                row.child(
                    div()
                        .id(("number", row_ix))
                        .aria_label(number.to_string())
                        .test_support()
                        .absolute()
                        .left(px(6.) * self.scale)
                        .top_0()
                        .bottom_0()
                        .w(gutter)
                        .flex()
                        .items_center()
                        .justify_end()
                        .font_family(theme.mono_font_family.clone())
                        .text_size(theme.mono_font_size)
                        .text_color(color)
                        .child(number.to_string()),
                )
            })
            .when(
                self.range(self.cursor)
                    .is_some_and(|range| range.contains(&row_ix)),
                |row| {
                    row.child(
                        div()
                            .id(("in-range", row_ix))
                            .test_support()
                            .absolute()
                            .inset_0()
                            .bg(marked.opacity(0.12)),
                    )
                },
            )
            .when(
                self.marks.is_marked(row_ix) && self.gutter.is_none(),
                |row| {
                    row.child(
                        div()
                            .id(("mark-dot", row_ix))
                            .test_support()
                            .absolute()
                            .left(ink::scaled(6.))
                            .top(ink::scaled(9.))
                            .size(ink::scaled(4.))
                            .rounded_full()
                            .bg(marked),
                    )
                },
            )
            .when(self.drop_row == Some(row_ix), |row| {
                row.child(
                    div()
                        .id(("drop-row", row_ix))
                        .test_support()
                        .absolute()
                        .inset_0()
                        .bg(accent.opacity(0.14)),
                )
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top(ink::scaled(3.))
                        .bottom(ink::scaled(3.))
                        .w(ink::scaled(2.))
                        .rounded(ink::scaled(1.))
                        .bg(accent),
                )
            });
        // Clicks and drags in the rename field edit the name, not the marks.
        if renaming {
            return row;
        }
        // The pane decides whether the row is a folder's that takes the files (see
        // `Pane::drop_target`).
        let row = row
            .on_drag_move(cx.listener(claim_drop::<ExternalPaths>(row_ix)))
            .on_drag_move(cx.listener(claim_drop::<DraggedRows>(row_ix)))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |table, _, window, cx| {
                    // As in Explorer and Finder: a right-click on an unmarked row leaves only that
                    // row chosen, and on a marked one the menu acts on all the marks.
                    let files = table.delegate_mut();
                    files.visual = None;
                    if !files.marks.is_marked(row_ix) {
                        files.marks.set_all(false);
                    }
                    table.set_selected_row(row_ix, cx);
                    // Selecting forgets the right-clicked row, which the menu is built for.
                    table.set_right_clicked_row(Some(row_ix), cx);
                    table.focus_handle(cx).focus(window, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |table, ev: &MouseDownEvent, _, cx| {
                    // The table moves the cursor on mouse up, so here it is still the Shift+click anchor.
                    let anchor = table.selected_row().unwrap_or(row_ix);
                    let files = table.delegate_mut();
                    files.press = Some((row_ix, ev.position));
                    files.visual = None;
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
            );
        #[cfg(windows)]
        let row = row.on_mouse_move(cx.listener(|table, ev: &MouseMoveEvent, window, cx| {
            // Rows inside an archive drag only within the window (see below).
            if table.delegate().in_archive {
                return;
            }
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
            let paths: Vec<PathBuf> = table
                .delegate()
                .dragged(row)
                .map(|e| e.path.clone())
                .collect();
            if paths.is_empty() {
                return;
            }
            let pane = table.delegate().pane.clone();
            start_drag_out(paths, pane, window, cx);
        }));
        // Elsewhere GPUI runs the drag and hands the files to macOS or Wayland once it leaves the
        // window; on X11 the pane takes it from there (see `Pane::drag_out_of_window`). Items
        // inside an archive, which other apps can't open, drag only within the window, on every
        // OS.
        row.when(cfg!(not(windows)) || self.in_archive, |row| {
            row.on_drag(
                DraggedRows {
                    table: cx.entity().downgrade(),
                    row: row_ix,
                    in_archive: self.in_archive,
                },
                |dragged, offset, _, cx| {
                    let label =
                        dragged
                            .table
                            .upgrade()
                            .map_or_else(SharedString::default, |table| {
                                let files = table.read(cx).delegate();
                                match files.dragged(dragged.row).collect::<Vec<_>>().as_slice() {
                                    [one] => one.name.clone().into(),
                                    many => t!("pane-items", count = many.len()).into(),
                                }
                            });
                    // Once dragging, releasing the button leaves the marks as they were.
                    let _ = dragged
                        .table
                        .update(cx, |table, _| table.delegate_mut().press = None);
                    cx.new(|_| DragLabel { label, offset })
                },
            )
            .external_drag_payload(|dragged: &DraggedRows, _, cx| {
                if dragged.in_archive {
                    return None;
                }
                let table = dragged.table.upgrade()?;
                let files = table.read(cx).delegate();
                let paths = files
                    .dragged(dragged.row)
                    .map(|e| (e.path.clone(), e.is_dir));
                Some(ExternalDragPayload::Files(FileDragPaths::new(paths)))
            })
        })
    }

    fn loading(&self, _: &App) -> bool {
        self.loading
    }
}

impl Files {
    /// The items a drag from `row` takes: the marked ones when `row` is
    /// marked, or else `row` alone.
    pub(super) fn dragged(&self, row: usize) -> impl Iterator<Item = &Entry> {
        let marked = self.marks.is_marked(row);
        let rows: Vec<usize> = if marked {
            self.marks.marked().collect()
        } else {
            vec![row]
        };
        rows.into_iter().filter_map(|ix| self.entries.get(ix))
    }
}

/// The right-click menu for the rows of `files`, whose commands act on the
/// marks or the cursor row as their keys do: empty (so not shown) while a name
/// is being edited, when a right-click in the name field gets the field's own.
/// Inside an archive the [`CHANGES`] are greyed out.
pub(super) fn row_menu(files: &Files, row: usize, menu: PopupMenu, cx: &App) -> PopupMenu {
    let (Some(focus), None) = (&files.focus, &files.rename) else {
        return menu;
    };
    let archive = files.in_archive;
    let extractable = archive
        || files
            .entries
            .get(row)
            .is_some_and(|e| !e.is_dir && spud_core::archive::Format::of(&e.name).is_some());
    menu.action_context(focus.clone())
        .menu(t!("cmd-open"), Box::new(Open))
        .when(Store::get(cx).switch(&TABS), |menu| {
            menu.menu(t!("cmd-open-in-a-new-tab"), Box::new(OpenInNewTab))
        })
        .menu(t!("cmd-open-with"), Box::new(workspace::OpenWith))
        .menu(t!("cmd-quick-preview"), Box::new(workspace::QuickView))
        .menu(
            t!("cmd-reveal-in-file-manager"),
            Box::new(RevealInFileManager),
        )
        .separator()
        .menu(
            t!("cmd-copy-to-the-other-pane"),
            Box::new(workspace::CopyTo),
        )
        .menu_with_disabled(
            t!("cmd-move-to-the-other-pane"),
            Box::new(workspace::MoveTo),
            archive,
        )
        .when(extractable || !archive, |menu| {
            menu.separator()
                .when(extractable && !archive, |menu| {
                    menu.menu(t!("cmd-extract-here"), Box::new(ExtractHere))
                })
                .when(extractable, |menu| {
                    menu.menu(t!("cmd-extract"), Box::new(workspace::Extract))
                })
                .when(!archive, |menu| {
                    menu.menu(t!("cmd-pack"), Box::new(workspace::Pack))
                })
        })
        .separator()
        .menu(t!("cmd-copy"), Box::new(workspace::CopyFiles))
        .menu_with_disabled(t!("cmd-cut"), Box::new(workspace::CutFiles), archive)
        .menu_with_disabled(t!("cmd-paste"), Box::new(workspace::PasteFiles), archive)
        .menu(t!("cmd-copy-full-paths"), Box::new(workspace::CopyPaths))
        .separator()
        .menu_with_disabled(t!("cmd-rename"), Box::new(Rename), archive)
        .menu_with_disabled(t!("cmd-delete"), Box::new(Delete), archive)
        .item(
            PopupMenuItem::new(t!("cmd-delete-permanently"))
                .action(Box::new(DeletePermanently))
                .danger()
                .disabled(archive),
        )
}

/// The right-click menu for the folder `files` shows, past its last row: empty
/// (so not shown) while a name is being edited. Inside an archive the
/// [`CHANGES`] are greyed out.
pub(super) fn folder_menu(files: &Files, menu: PopupMenu) -> PopupMenu {
    let (Some(focus), None) = (&files.focus, &files.rename) else {
        return menu;
    };
    let archive = files.in_archive;
    menu.action_context(focus.clone())
        .menu_with_disabled(t!("cmd-new-folder"), Box::new(NewFolder), archive)
        .menu_with_disabled(t!("cmd-paste"), Box::new(workspace::PasteFiles), archive)
        .separator()
        .menu(t!("cmd-show-or-hide-hidden-files"), Box::new(ToggleHidden))
        .menu(t!("cmd-refresh"), Box::new(Refresh))
}

/// A kind's icon as an SVG, what the icon is called for those who can't see
/// it, and the kind's colour if it has one.
fn kind_look(kind: Kind, cx: &App) -> (&'static [u8], &'static str, Option<Hsla>) {
    let tones = ink::tones(cx);
    macro_rules! icon {
        ($name:literal) => {
            include_bytes!(concat!("../../icons/kinds/", $name, ".svg")).as_slice()
        };
    }
    let tint = |color: u32| Some(rgb(color).into());
    match kind {
        Kind::Folder => (icon!("folder"), "kind-folder", Some(cx.theme().blue)),
        Kind::Code => (icon!("file-code"), "kind-code", tint(tones.code)),
        Kind::Document => (icon!("file-text"), "kind-document", None),
        Kind::Picture => (icon!("image"), "kind-picture", tint(tones.picture)),
        Kind::Video => (icon!("film"), "kind-video", tint(tones.media)),
        Kind::Audio => (icon!("music"), "kind-audio", tint(tones.media)),
        Kind::Archive => (icon!("package"), "kind-archive", tint(tones.archive)),
        Kind::Other => (icon!("file"), "kind-file", None),
    }
}

/// The widths of the Size and Modified columns, paddings included: room for
/// the widest size and date, or for the header and its sort arrow where that's
/// wider, in the fonts and at the size the window draws them.
pub(super) fn column_widths(window: &Window, cx: &App) -> (Pixels, Pixels) {
    let scaled = |pixels: f32| ink::scaled_px(pixels, window);
    let label = window.text_style().font();
    let theme = cx.theme();
    let figures = Font {
        family: theme.mono_font_family.clone(),
        ..label.clone()
    };
    let header = |name: &str| {
        text_width(window, name, label.clone(), scaled(HEADER_TEXT))
            + window.rem_size() * 0.25
            + text_width(window, "▼", label.clone(), scaled(ARROW_TEXT))
    };
    // 8 is the widest figure in most fonts; a size has at most four before its unit.
    let widest = |sample: &str| text_width(window, sample, figures.clone(), theme.mono_font_size);
    let size = widest("8888.8M").max(header("SIZE"));
    let modified = widest("88-88 88:88").max(header("MODIFIED"));
    (size + scaled(8.), modified + scaled(6. + 14.))
}

/// The width of the vim keys' gutter for a folder of `count` items: room for
/// as many digits as `count` has, and at least two, in the figures' font.
pub(super) fn gutter_width(count: usize, window: &Window, cx: &App) -> Pixels {
    let theme = cx.theme();
    let figures = Font {
        family: theme.mono_font_family.clone(),
        ..window.text_style().font()
    };
    let digits = count.to_string().len().max(2);
    text_width(window, &"8".repeat(digits), figures, theme.mono_font_size)
}

/// The widths tab names with `natural` widths get in `room`: their own when
/// they all fit; otherwise the longest are cut down to one shared width, but
/// none below its `least`, so the row may still need more than `room`.
pub(super) fn fit_names(natural: &[Pixels], least: &[Pixels], room: Pixels) -> Vec<Pixels> {
    let total = |cap: Pixels| {
        natural
            .iter()
            .zip(least)
            .fold(px(0.), |sum, (&w, &l)| sum + w.min(cap).max(l))
    };
    let longest = natural.iter().copied().fold(px(0.), Pixels::max);
    // The shared width is found by halving: the widest that still fits.
    let (mut fits, mut too_wide) = (px(0.), longest + px(1.));
    for _ in 0..24 {
        let cap = (fits + too_wide) / 2.;
        if total(cap) <= room {
            fits = cap;
        } else {
            too_wide = cap;
        }
    }
    natural
        .iter()
        .zip(least)
        .map(|(&w, &l)| w.min(fits.floor()).max(l))
        .collect()
}
