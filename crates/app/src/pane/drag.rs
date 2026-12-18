//! Dragging rows out of a pane, and dropping files onto one from spud's other
//! pane or from other apps.

use super::*;

/// Rows being dragged out of a file list, by the row the drag started on.
pub(crate) struct DraggedRows {
    pub(super) table: WeakEntity<TableState<Files>>,
    pub(super) row: usize,
    /// Whether the list is inside an archive: its items can only be extracted.
    pub(super) in_archive: bool,
}

impl DraggedRows {
    /// The items being dragged; none once their list is gone.
    pub(super) fn paths(&self, cx: &App) -> Vec<PathBuf> {
        self.table.upgrade().map_or_else(Vec::new, |table| {
            let files = table.read(cx).delegate();
            files.dragged(self.row).map(|e| e.path.clone()).collect()
        })
    }
}

/// What a drag out of a file list shows at the pointer while inside the
/// window: the file's name, or how many items go.
pub(super) struct DragLabel {
    pub(super) label: SharedString,
    /// Where the pointer was within the row when the drag started.
    pub(super) offset: Point<Pixels>,
}

impl Render for DragLabel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        // GPUI draws the view where the row was, as grabbed; the padding puts the label just
        // below and right of the pointer.
        div()
            .pl(self.offset.x + px(12.))
            .pt(self.offset.y + px(12.))
            .child(
                div()
                    .id("drag-label")
                    .aria_label(self.label.clone())
                    .test_support()
                    .px_2()
                    .py_0p5()
                    .rounded_md()
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.secondary)
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(self.label.clone()),
            )
    }
}

/// Files being dragged over a pane.
pub(super) struct Dropping {
    paths: Vec<PathBuf>,
    /// The row under the pointer.
    row: Option<usize>,
    /// Whether they're items inside an archive, to be extracted.
    extract: bool,
}

/// Where files dragged over a pane would go.
pub(super) struct DropTarget {
    pub(super) folder: PathBuf,
    /// The folder's row, when they'd go into a listed folder rather than the one shown.
    pub(super) row: Option<usize>,
    /// The ones that would be copied: those not in `folder` already.
    pub(super) going: Vec<PathBuf>,
    /// Whether they'd be extracted rather than copied.
    pub(super) extract: bool,
}

impl Pane {
    /// Notes the files at `paths` being dragged over the pane, items inside
    /// an archive when `extract`, or with `None` that none are; a drag
    /// without files counts as none.
    pub(super) fn drag_over(
        &mut self,
        paths: Option<Vec<PathBuf>>,
        extract: bool,
        cx: &mut Context<Self>,
    ) {
        let dropping = paths
            .filter(|paths| !paths.is_empty())
            .map(|paths| Dropping {
                paths,
                row: None,
                extract,
            });
        if self.dropping.is_none() && dropping.is_none() {
            return;
        }
        // Each move starts over; a folder row under the pointer claims it after this.
        self.dropping = dropping;
        cx.notify();
    }

    /// Notes the files dragged over the pane being on row `row`.
    fn drag_over_row(&mut self, row: usize, cx: &mut Context<Self>) {
        if let Some(dropping) = &mut self.dropping {
            dropping.row = Some(row);
            cx.notify();
        }
    }

    /// Where the files `dropping` says would go: into the folder row they're
    /// on, unless it's one of them, or else into the folder shown.
    pub(super) fn drop_target(&self, dropping: &Dropping, cx: &App) -> DropTarget {
        let entries = &self.table.read(cx).delegate().entries;
        let row = dropping.row.filter(|&ix| {
            entries
                .get(ix)
                .is_some_and(|e| e.is_dir && !dropping.paths.contains(&e.path))
        });
        let folder = row.map_or_else(|| self.dir.clone(), |ix| entries[ix].path.clone());
        let going = dropping
            .paths
            .iter()
            .filter(|p| p.parent() != Some(folder.as_path()))
            .cloned()
            .collect();
        DropTarget {
            folder,
            row,
            going,
            extract: dropping.extract,
        }
    }

    /// Copies the files dragged over the pane, now dropped, where they were
    /// shown to go, or extracts them when they're items inside an archive (see
    /// [`Pane::extract`]): a job per folder they come from. Inside an archive
    /// the note says it can't be changed instead.
    fn take_drop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dropping) = self.dropping.take() else {
            return;
        };
        cx.notify();
        if self.refuse_in_archive(cx) {
            return;
        }
        let DropTarget {
            folder,
            going,
            extract,
            ..
        } = self.drop_target(&dropping, cx);
        for (_, sources) in by_folder(going) {
            let dests: Vec<PathBuf> = sources
                .iter()
                .map(|s| folder.join(s.file_name().unwrap_or_default()))
                .collect();
            if let Err(problem) = transfer::check(&sources, &dests) {
                self.set_note(problem, cx);
                continue;
            }
            if extract {
                let e = Extraction {
                    sources,
                    dests,
                    on_clash: Clash::Ask,
                    dropped: true,
                };
                self.extract(e, window, cx);
                continue;
            }
            let origin = self.origin(cx);
            self.jobs.update(cx, |jobs, cx| {
                jobs.add_dropped(Transfer::Copy, sources, dests, origin, cx);
            });
        }
    }

    /// Carries on a drag of rows that leaves the window on X11, where GPUI
    /// can't hand files to other apps, with spud's own XDND drag; on Wayland
    /// GPUI does that itself. Rows inside an archive stay in the window.
    #[cfg(target_os = "linux")]
    pub(super) fn drag_out_of_window(
        &mut self,
        ev: &DragMoveEvent<DraggedRows>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use raw_window_handle::RawWindowHandle;
        if ev.drag(cx).in_archive
            || Bounds::new(Point::default(), window.viewport_size()).contains(&ev.event.position)
        {
            return;
        }
        let own = match window.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Xcb(h)) => h.window.get(),
            Ok(RawWindowHandle::Xlib(h)) => h.window as u32,
            _ => return,
        };
        let paths = ev.drag(cx).paths(cx);
        cx.stop_active_drag(window);
        cx.spawn(async move |this, cx| {
            let drag = async move { spud_platform::xdnd::drag_files_out(own, &paths) };
            if let Err(e) = cx.background_spawn(drag).await {
                this.update(cx, |this, cx| this.set_note(drag_failed(e), cx))
                    .ok();
            }
        })
        .detach();
    }
}

/// An element over all of `pane` that hands it files let go of over it.
///
/// GPUI's own `on_drop` takes only drops on an element it counts as hovered,
/// and after a key press it counts none hovered until the mouse moves; a drag
/// from another app doesn't count as moving it. So a drop right after typing
/// would be lost.
pub(super) fn drop_catcher(pane: WeakEntity<Pane>) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            window.on_mouse_event(move |ev: &MouseUpEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble
                    && cx.has_active_drag()
                    && bounds.contains(&ev.position)
                {
                    let _ = pane.update(cx, |pane, cx| pane.take_drop(window, cx));
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

/// What row `row` does as files dragged over the pane, as a drag of `T`,
/// move: tells the pane they're on it while the pointer is.
pub(super) fn claim_drop<T: 'static>(
    row: usize,
) -> impl Fn(&mut TableState<Files>, &DragMoveEvent<T>, &mut Window, &mut Context<TableState<Files>>)
+ 'static {
    move |table, ev, _, cx| {
        if ev.bounds.contains(&ev.event.position) {
            let pane = table.delegate().pane.clone();
            let _ = pane.update(cx, |pane, cx| pane.drag_over_row(row, cx));
        }
    }
}

/// Drags `paths` out of the window, showing in `pane`'s note why if it fails.
#[cfg(windows)]
pub(super) fn start_drag_out(
    paths: Vec<PathBuf>,
    pane: WeakEntity<Pane>,
    window: &mut Window,
    cx: &mut Context<TableState<Files>>,
) {
    let Ok(raw) = window.window_handle().map(|h| h.as_raw()) else {
        return;
    };
    // The drag blocks in a modal loop, so it starts from a task that runs
    // after GPUI's mouse dispatch returns rather than nested inside it (see zed#66635).
    cx.spawn(async move |_, cx| {
        if let Err(e) = spud_platform::drag_files_out(raw, paths) {
            pane.update(cx, |pane, cx| pane.set_note(drag_failed(e), cx))
                .ok();
        }
    })
    .detach();
}

/// The note shown when a drag out of the window fails.
#[cfg(any(windows, target_os = "linux"))]
fn drag_failed(e: impl std::fmt::Display) -> String {
    t!("note-drag-failed", error = e.to_string())
}
