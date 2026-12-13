//! Go to a path: the field that opens on the path bar, its folder suggestions,
//! and the path bar's parts.

use super::*;

/// The path bar's text field while a path is being typed to go to.
pub(super) struct GoTo {
    pub(super) input: Entity<InputState>,
    /// The folders the text typed could be heading for; none until something is typed.
    pub(super) suggestions: Vec<String>,
    /// The suggestion Up and Down picked.
    picked: Option<usize>,
    /// Whether the path typed leads nowhere.
    pub(super) missing: bool,
    _lookup: Task<()>,
}

impl Pane {
    /// Turns the path bar into a text field holding the folder's path, all
    /// selected, for typing a path to go to.
    pub(super) fn open_go_to(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_fields(cx);
        let text = self.dir.display().to_string();
        let input = self.open_field(&text, 0..text.len(), window, cx);
        cx.subscribe(&input, |this, _, ev: &InputEvent, cx| {
            if let InputEvent::Change = ev {
                this.look_up(cx);
            }
        })
        .detach();
        self.go_to = Some(GoTo {
            input,
            suggestions: Vec::new(),
            picked: None,
            missing: false,
            _lookup: Task::ready(()),
        });
        cx.notify();
    }

    /// Finds, off the UI thread, the folders the typed path could be heading
    /// for and whether it leads anywhere.
    fn look_up(&mut self, cx: &mut Context<Self>) {
        let Some(go_to) = &mut self.go_to else {
            return;
        };
        let typed = go_to.input.read(cx).value().to_string();
        let base = self.dir.clone();
        let lookup = cx.background_executor().spawn(async move {
            let missing = goto::resolve(&base, &typed).is_some_and(|path| !path.exists());
            (goto::suggestions(&base, &typed), missing)
        });
        go_to._lookup = cx.spawn(async move |this, cx| {
            let (suggestions, missing) = lookup.await;
            this.update(cx, |this, cx| {
                if let Some(go_to) = &mut this.go_to {
                    go_to.suggestions = suggestions;
                    go_to.picked = None;
                    go_to.missing = missing;
                    cx.notify();
                }
            })
            .ok();
        });
    }

    /// Moves the pick among the suggestions by `step` rows; up from the first
    /// one picks none.
    pub(super) fn pick(&mut self, step: isize, cx: &mut Context<Self>) {
        let Some(go_to) = &mut self.go_to else {
            return;
        };
        let shown = go_to.suggestions.len().min(SUGGESTIONS);
        go_to.picked = match (go_to.picked, step) {
            _ if shown == 0 => None,
            (None, 1..) => Some(0),
            (None, _) | (Some(0), ..0) => None,
            (Some(ix), step) => Some(ix.saturating_add_signed(step).min(shown - 1)),
        };
        cx.notify();
    }

    /// Puts the picked suggestion, or the first, in place of the typed path's last part.
    pub(super) fn fill_in(&mut self, _: &FillIn, window: &mut Window, cx: &mut Context<Self>) {
        let Some(go_to) = &self.go_to else {
            return;
        };
        let Some(name) = go_to.suggestions.get(go_to.picked.unwrap_or(0)) else {
            return;
        };
        let text = goto::fill_in(&go_to.input.read(cx).value(), name);
        let input = go_to.input.clone();
        input.update(cx, |input, cx| input.set_value(text, window, cx));
        // The field scrolls to its cursor by the text it last laid out, so the
        // end, where typing goes on, comes into view only once the new text
        // has been: after the frame that draws it, not the one already due.
        window.on_next_frame(move |window, _| {
            window.on_next_frame(move |window, cx| {
                input.update(cx, |input, cx| {
                    input.set_cursor_position(Position::new(0, u32::MAX), window, cx);
                });
            });
        });
        self.look_up(cx);
    }

    /// Goes where the typed path, or the picked suggestion, leads: into a
    /// folder, an archive or a folder inside one, or to a file's folder, on
    /// disk or inside an archive, with the cursor on the file. Says so next
    /// to the field when it leads nowhere.
    pub(super) fn confirm_go_to(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(go_to) = &mut self.go_to else {
            return;
        };
        let typed = go_to.input.read(cx).value().to_string();
        let typed = match go_to.picked.and_then(|ix| go_to.suggestions.get(ix)) {
            Some(name) => goto::fill_in(&typed, name),
            None => typed,
        };
        let Some(path) = goto::resolve(&self.dir, &typed) else {
            return;
        };
        let kind = cx.background_executor().spawn({
            let path = path.clone();
            async move {
                // Inside an archive a file is gone to as on disk, and anything else gone into: an
                // archive in it, its top, and what can't be read, whose listing then says why.
                if archive::boundary(&path).is_some() {
                    return Some(archive::entry(&path).map_or(true, |entry| goes_in(&entry)));
                }
                std::fs::metadata(&path).map(|m| m.is_dir()).ok()
            }
        });
        go_to._lookup = cx.spawn_in(window, async move |this, cx| {
            let is_dir = kind.await;
            this.update_in(cx, |this, window, cx| match (is_dir, path.parent()) {
                (Some(true), _) | (Some(false), None) => {
                    this.cancel_field(&CancelField, window, cx);
                    this.go(path, cx);
                }
                (Some(false), Some(folder)) => {
                    let folder = folder.to_path_buf();
                    this.cancel_field(&CancelField, window, cx);
                    this.navigate(folder, Some(path), HashSet::new(), cx);
                }
                (None, _) => {
                    if let Some(go_to) = &mut this.go_to {
                        go_to.missing = true;
                        go_to.suggestions.clear();
                        cx.notify();
                    }
                }
            })
            .ok();
        });
    }

    /// Goes to the folder `to`; going up puts the cursor on the folder the pane came out of.
    pub(super) fn go(&mut self, to: PathBuf, cx: &mut Context<Self>) {
        let came_from = self
            .dir
            .strip_prefix(&to)
            .ok()
            .and_then(|rest| rest.components().next())
            .map(|part| to.join(part));
        self.navigate(to, came_from, HashSet::new(), cx);
    }

    /// The folders the typed path could be heading for, listed under the path
    /// bar; `None` while there are none.
    pub(super) fn suggestion_list(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let tones = ink::tones(cx);
        let go_to = self.go_to.as_ref()?;
        if go_to.suggestions.is_empty() {
            return None;
        }
        let more = go_to.suggestions.len().saturating_sub(SUGGESTIONS);
        let row = || h_flex().h(ink::scaled(ROW_HEIGHT)).px(ink::scaled(10.));
        Some(
            v_flex()
                .id("suggestions")
                .occlude()
                .absolute()
                .top(ink::scaled((ink::LEGEND + GO_TO_FIELD) / 2. + 2.))
                .left(ink::scaled(8.))
                .right(ink::scaled(8.))
                .py(ink::scaled(4.))
                .rounded(ink::scaled(4.))
                .border_1()
                .border_color(rgb(tones.frame))
                .bg(rgb(tones.field))
                .text_size(ink::scaled(12.))
                .text_color(rgb(tones.file))
                .children(go_to.suggestions.iter().take(SUGGESTIONS).enumerate().map(
                    |(ix, name)| {
                        row()
                            .id(("suggestion", ix))
                            .aria_label(name.clone())
                            .test_support()
                            .cursor_pointer()
                            .when(go_to.picked == Some(ix), |row| {
                                row.bg(rgb(tones.cursor)).text_color(rgb(tones.bright))
                            })
                            .child(name.clone())
                            .child(
                                div()
                                    .text_color(rgb(tones.faint))
                                    .child(MAIN_SEPARATOR.to_string()),
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if let Some(go_to) = &mut this.go_to {
                                    go_to.picked = Some(ix);
                                }
                                this.confirm_go_to(window, cx);
                            }))
                    },
                ))
                .when(more > 0, |list| {
                    list.child(
                        row()
                            .text_color(rgb(tones.faint))
                            .child(t!("pane-more", count = more)),
                    )
                }),
        )
    }
}

/// The parts of `dir` as the path bar shows them, outermost first, each with
/// the folder it stands for: the home folder is `~`, a Windows drive or
/// network share is one part, and the root of a Unix path is an empty part
/// (so the separator after it draws the leading slash) unless it is the
/// whole path.
pub(super) fn path_parts(dir: &Path) -> Vec<(String, PathBuf)> {
    let home = std::env::home_dir().filter(|home| dir.starts_with(home));
    let mut parts = Vec::new();
    let mut at = PathBuf::new();
    if let Some(home) = &home {
        at.clone_from(home);
        parts.push(("~".to_string(), home.clone()));
    }
    let rest = home
        .as_ref()
        .map_or(dir, |home| dir.strip_prefix(home).unwrap_or(dir));
    for part in rest.components() {
        at.push(part);
        match part {
            // The drive or share before it stands for its root.
            Component::RootDir if cfg!(windows) => {
                if let Some((_, path)) = parts.last_mut() {
                    path.clone_from(&at);
                }
            }
            Component::RootDir => parts.push((String::new(), at.clone())),
            part => parts.push((part.as_os_str().to_string_lossy().into_owned(), at.clone())),
        }
    }
    if let [(only, _)] = parts.as_mut_slice()
        && only.is_empty()
    {
        *only = MAIN_SEPARATOR.to_string();
    }
    parts
}
