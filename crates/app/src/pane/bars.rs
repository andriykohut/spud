//! The bars under the file list that take typed input (a copy, move or
//! extract destination, a new archive to pack into, a new name, a new folder,
//! a password), and the prompts that ask before acting.

use super::*;

/// A question in the bar at the bottom of the pane, answered with Enter or Esc.
pub(super) enum Prompt {
    DeletePermanently(Vec<PathBuf>),
    /// Deleting for good the items a delete couldn't send to the Recycle
    /// Bin; `binned_some` when it sent others there, which Ctrl+Z keeps undoing.
    NoBin {
        paths: Vec<PathBuf>,
        binned_some: bool,
    },
}

/// What the text field in the bar at the bottom of the pane is for.
pub(super) enum Bar {
    NewFolder,
    /// Copying, moving or extracting `sources` to the path typed, settling
    /// items already there by `on_clash`; with `whole`, extracting archive
    /// files whole into the folder typed.
    Transfer {
        how: Transfer,
        sources: Vec<PathBuf>,
        on_clash: Clash,
        whole: bool,
    },
    /// Packing `sources` into the new archive typed, in the format its name
    /// ends with.
    Pack {
        sources: Vec<PathBuf>,
    },
    /// Asking the password of `archive`, an archive as shown, to do `then`
    /// with; `wrong` once a password tried wasn't it.
    Password {
        archive: PathBuf,
        then: Then,
        wrong: bool,
    },
}

/// What a text field, or the pane's bottom line for a bar, says about the text typed.
pub(super) enum Message {
    /// Why Enter won't act on it.
    Problem(String),
    /// Something worth knowing before pressing Enter.
    Note(String),
}

impl Pane {
    pub(super) fn confirm_prompt(
        &mut self,
        _: &ConfirmPrompt,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(prompt) = self.prompt.take() else {
            return;
        };
        self.focus_handle(cx).focus(window, cx);
        match prompt {
            Prompt::DeletePermanently(paths) => {
                self.run_delete(paths, ops::Delete::Permanently, false, window, cx)
            }
            Prompt::NoBin { paths, binned_some } => {
                self.run_delete(paths, ops::Delete::Permanently, binned_some, window, cx)
            }
        }
    }

    pub(super) fn cancel_prompt(
        &mut self,
        _: &CancelPrompt,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prompt = None;
        self.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    /// Opens the bar for copying, moving or extracting the targets to `to`,
    /// with the name selected after it when there's a single target.
    /// Extracting outside an archive takes the targets as archive files to
    /// extract whole into `to`, which then ends with no name; when a target
    /// isn't an archive, the note says so instead.
    pub fn open_transfer(
        &mut self,
        how: Transfer,
        to: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sources = self.targets(cx);
        if self.busy.is_some() || sources.is_empty() {
            return;
        }
        let whole = how == Transfer::Extract && self.archive.is_none();
        if whole && let Some(note) = not_an_archive(&sources) {
            self.set_note(note, cx);
            return;
        }
        let mut text = to.display().to_string();
        if !text.ends_with(std::path::is_separator) {
            text.push(MAIN_SEPARATOR);
        }
        let start = text.len();
        if let [one] = sources.as_slice()
            && let Some(name) = one.file_name()
            && !whole
        {
            text.push_str(&name.to_string_lossy());
        }
        let input = self.open_field(&text, start..text.len(), window, cx);
        let on_clash = Clash::Ask;
        self.bar = Some((
            Bar::Transfer {
                how,
                sources,
                on_clash,
                whole,
            },
            input,
        ));
        cx.notify();
    }

    /// Opens the bar for packing the targets into a new zip in `to`, named
    /// after the one target (a file without its extension) or, for several,
    /// after the folder shown, `archive.zip` at a drive's root; the name is
    /// selected up to `.zip`.
    pub fn open_pack(&mut self, to: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let sources = self.targets(cx);
        if self.busy.is_some() || sources.is_empty() {
            return;
        }
        let mut text = to.display().to_string();
        if !text.ends_with(std::path::is_separator) {
            text.push(MAIN_SEPARATOR);
        }
        let start = text.len();
        let name = match sources.as_slice() {
            [one] if one.is_dir() => one.file_name(),
            [one] => one.file_stem(),
            _ => self.dir.file_name(),
        };
        text.push_str(&name.map_or("archive".into(), |name| name.to_string_lossy()));
        let selected = start..text.len();
        let input = self.open_field(&format!("{text}.zip"), selected, window, cx);
        self.bar = Some((Bar::Pack { sources }, input));
        cx.notify();
    }

    /// Opens the rename field in the cursor row with the name selected up to
    /// its extension; with several items marked, leaves it to the workspace
    /// to list their names. Inside an archive the note says it can't be
    /// changed instead.
    pub(super) fn rename(&mut self, _: &Rename, window: &mut Window, cx: &mut Context<Self>) {
        // A running operation reloads the rows when it finishes, which would move the field.
        if self.busy.is_some() || self.refuse_in_archive(cx) {
            return;
        }
        if self.targets(cx).len() > 1 {
            cx.propagate();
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

    /// Renames each item of `pairs`, all of them in the folder shown, from
    /// its first path to its second. Those that couldn't be renamed stay marked.
    pub fn rename_all(
        &mut self,
        pairs: Vec<(PathBuf, PathBuf)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let table = self.table.read(cx);
        let cursor = table
            .selected_row()
            .and_then(|ix| Some(table.delegate().entries.get(ix)?.path.clone()));
        let count = pairs.len();
        let busy = t!("note-renaming-many", count = count);
        self.run_op(busy, Vec::new(), window, cx, move || {
            let renamed = bulk::rename(&pairs);
            let select = cursor.map(|path| {
                let new = renamed.done.iter().find(|(from, _)| *from == path);
                new.map_or(path, |(_, to)| to.clone())
            });
            let failed = renamed.failed.len();
            let error = renamed.failed.first().map(|(_, why)| {
                let why = error_text(why);
                t!(
                    "note-rename-failed",
                    failed = failed,
                    count = count,
                    why = why
                )
            });
            let last = match &renamed.done[..] {
                [] => None,
                [(from, to)] => Some(t!(
                    "done-rename",
                    from = file_name(from),
                    to = file_name(to)
                )),
                done => Some(t!("done-rename-many", count = done.len())),
            };
            Outcome {
                select,
                mark: renamed.failed.into_iter().map(|(path, _)| path).collect(),
                error,
                last: last.map(|what| Last::Did(Done::Renamed(renamed.done), what)),
                prompt: None,
            }
        });
    }

    pub(super) fn new_folder(
        &mut self,
        _: &NewFolder,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refuse_in_archive(cx) {
            return;
        }
        self.bar = Some((Bar::NewFolder, self.open_field("", 0..0, window, cx)));
        cx.notify();
    }

    /// A focused text field holding `text` with `selected` selected, showing
    /// the text's start, or its end when the selection starts further along.
    /// Focus leaving it, such as a click elsewhere, closes it.
    pub(super) fn open_field(
        &mut self,
        text: &str,
        selected: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        let input = cx.new(|cx| {
            let mut input = InputState::new(window, cx);
            input.set_value(text.to_string(), window, cx);
            input.set_selected_range(selected.clone(), cx);
            if selected.start > 0 {
                show_end(&mut input, cx);
            }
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

    /// Does what the open field is for with the text typed in it, unless it's
    /// empty or can't be used.
    pub(super) fn confirm_field(
        &mut self,
        _: &ConfirmField,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.go_to.is_some() {
            self.confirm_go_to(window, cx);
            return;
        }
        let dir = self.dir.clone();
        match &self.bar {
            Some((Bar::NewFolder, input)) => {
                let Some(name) = usable(input, cx, |name| ops::new_folder_problem(&dir, name))
                else {
                    return;
                };
                self.cancel_field(&CancelField, window, cx);
                self.run_op(
                    t!("note-creating-folder"),
                    Vec::new(),
                    window,
                    cx,
                    move || {
                        let made = ops::new_folder(&dir, &name);
                        let last = made.as_ref().ok().map(|(_, made)| {
                            Last::Did(
                                Done::MadeFolders(made.clone()),
                                t!("done-new-folder", name = name.as_str()),
                            )
                        });
                        Outcome {
                            last,
                            ..Outcome::landing(made.map(|(listed, _)| listed), None)
                        }
                    },
                );
                return;
            }
            Some((
                Bar::Transfer {
                    how,
                    sources,
                    on_clash,
                    whole,
                },
                input,
            )) => {
                let to = input.read(cx).value();
                let (dests, checked) = destinations(sources, *whole, &dir, &to);
                if to.is_empty() || checked.is_err() {
                    return;
                }
                let (how, sources, on_clash) = (*how, sources.clone(), *on_clash);
                self.cancel_field(&CancelField, window, cx);
                if how == Transfer::Extract {
                    let e = Extraction {
                        sources,
                        dests,
                        on_clash,
                        dropped: false,
                    };
                    self.extract(e, window, cx);
                    return;
                }
                let origin = self.origin(cx);
                self.jobs.update(cx, |jobs, cx| {
                    jobs.add(how, sources, dests, on_clash, origin, cx);
                });
                return;
            }
            Some((Bar::Pack { sources }, input)) => {
                let to = input.read(cx).value();
                let (dest, checked) = pack_dest(&dir, &to);
                if to.is_empty() || checked.is_err() {
                    return;
                }
                let sources = sources.clone();
                self.cancel_field(&CancelField, window, cx);
                let origin = self.origin(cx);
                self.jobs.update(cx, |jobs, cx| {
                    jobs.add(Transfer::Pack, sources, vec![dest], Clash::Skip, origin, cx);
                });
                return;
            }
            Some((Bar::Password { .. }, _)) => {
                self.try_password(window, cx);
                return;
            }
            None => {}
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
        self.run_op(t!("note-renaming"), Vec::new(), window, cx, move || {
            let renamed = ops::rename(&path, &name);
            let last = renamed.as_ref().ok().map(|to| {
                let what = t!("done-rename", from = file_name(&path), to = name.as_str());
                Last::Did(Done::Renamed(vec![(path.clone(), to.clone())]), what)
            });
            Outcome {
                last,
                ..Outcome::landing(renamed, Some(path))
            }
        });
    }

    /// Steps the copy or move bar's clash policy one way or the other, wrapping around.
    pub(super) fn cycle_clash(&mut self, back: bool, cx: &mut Context<Self>) {
        const ORDER: [Clash; 5] = [
            Clash::Ask,
            Clash::Skip,
            Clash::Overwrite,
            Clash::OverwriteOlder,
            Clash::KeepBoth,
        ];
        if let Some((Bar::Transfer { on_clash, .. }, _)) = &mut self.bar {
            let ix = ORDER.iter().position(|c| c == on_clash).unwrap_or(0);
            let step = if back { ORDER.len() - 1 } else { 1 };
            *on_clash = ORDER[(ix + step) % ORDER.len()];
            cx.notify();
        }
    }

    /// Steps the pack bar's format one way or the other by rewriting the
    /// ending of the name typed, wrapping around, and shows it. What was
    /// selected stays selected, as far as it lies before the ending.
    pub(super) fn cycle_format(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((Bar::Pack { .. }, input)) = &self.bar {
            input.update(cx, |input, cx| {
                let text = archive::with_pack_format(&input.value(), back);
                let stem = archive::stem(&text).len();
                let selected = input.selected_range();
                input.set_value(text, window, cx);
                input.set_selected_range(selected.start.min(stem)..selected.end.min(stem), cx);
                show_end(input, cx);
            });
        }
    }

    /// What the open bar puts on the frame's bottom line: what it says about
    /// the text typed on the left, its setting that Tab steps on the right.
    pub(super) fn bar_line(&self, cx: &App) -> Div {
        let theme = cx.theme();
        ink::on_bottom_line()
            .font_family(theme.mono_font_family.clone())
            .text_size(theme.mono_font_size)
            .children(self.bar_message(cx).map(|message| {
                let text = message_text(message, cx).min_w_0().truncate();
                ink::legend(cx).child(text.test_support())
            }))
            .child(div().flex_1())
            .children(self.bar_setting(cx).map(|(id, value)| {
                let name = t!(id);
                ink::legend(cx).flex_none().child(
                    h_flex()
                        .id(id)
                        .aria_label(format!("{name} {value}"))
                        .test_support()
                        .gap_1()
                        .text_color(theme.muted_foreground)
                        .child(name)
                        .child(div().text_color(theme.foreground).child(value))
                        .child(ink::key_hint("Tab", cx).ml_2()),
                )
            }))
    }

    /// The open bar's setting: the id of the text naming it, also its
    /// element's, and its value. `None` for a bar without one, and for a pack
    /// bar whose archive's name ends in no format spud packs.
    fn bar_setting(&self, cx: &App) -> Option<(&'static str, String)> {
        let (bar, input) = self.bar.as_ref()?;
        match bar {
            Bar::Transfer { on_clash, .. } => Some(("pane-on-clash", clash_name(*on_clash))),
            Bar::Pack { .. } => {
                let ending = archive::pack_ending(&input.read(cx).value())?;
                Some(("pane-format", ending[1..].to_string()))
            }
            Bar::NewFolder | Bar::Password { .. } => None,
        }
    }

    /// What the open bar says about the text typed in it.
    fn bar_message(&self, cx: &App) -> Option<Message> {
        let (bar, input) = self.bar.as_ref()?;
        match bar {
            Bar::NewFolder => problem(input, cx, |name| ops::new_folder_problem(&self.dir, name))
                .map(Message::Problem),
            Bar::Transfer { sources, whole, .. } => {
                transfer_message(input, sources, *whole, &self.dir, cx)
            }
            Bar::Pack { .. } => pack_message(input, &self.dir, cx),
            Bar::Password { .. } => None,
        }
    }

    pub(super) fn cancel_field(
        &mut self,
        _: &CancelField,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_fields(cx);
        self.focus_handle(cx).focus(window, cx);
    }

    pub(super) fn close_fields(&mut self, cx: &mut Context<Self>) {
        self.bar = None;
        self.go_to = None;
        self.table.update(cx, |t, cx| {
            t.delegate_mut().rename = None;
            cx.notify();
        });
        cx.notify();
    }
}

/// A text field for a file or folder name, a path or a password, with
/// `message` next to it.
pub(super) fn name_field(input: &Entity<InputState>, message: Option<Message>, cx: &App) -> Div {
    h_flex()
        .key_context(FIELD)
        .flex_1()
        .gap_2()
        .child(div().flex_1().child(ink::field(input, cx)))
        .children(message.map(|message| message_text(message, cx).flex_none().test_support()))
}

/// `message` in its colour.
fn message_text(message: Message, cx: &App) -> Stateful<Div> {
    let theme = cx.theme();
    let (id, color, text) = match message {
        Message::Problem(text) => ("name-problem", theme.danger, text),
        Message::Note(text) => ("field-note", theme.muted_foreground, text),
    };
    div()
        .id(id)
        .aria_label(text.clone())
        .text_color(color)
        .child(text)
}

/// Scrolls `input` to the end of its text, where a path's name is.
fn show_end(input: &mut InputState, cx: &mut Context<InputState>) {
    // Kept within the text once it's laid out, so any offset past its end will do.
    input.set_scroll_offset(point(px(-1e6), px(0.)), cx);
}

/// The label in front of the copy, move, extract or pack bar, such as "Copy 3 items to",
/// with a name longer than `most` letters cut to that many, "…" included.
pub(super) fn transfer_label(how: Transfer, sources: &[PathBuf], most: usize) -> String {
    let what = match sources {
        [one] => {
            let name = file_name(one);
            if name.chars().count() > most {
                name.chars().take(most - 1).chain(['…']).collect()
            } else {
                name
            }
        }
        many => t!("pane-items", count = many.len()),
    };
    match how {
        Transfer::Copy => t!("pane-copy-to", what = what),
        Transfer::Move => t!("pane-move-to", what = what),
        Transfer::Extract => t!("pane-extract-to", what = what),
        Transfer::Pack => t!("pane-pack-into", what = what),
    }
}

fn clash_name(on_clash: Clash) -> String {
    t!(match on_clash {
        Clash::Ask => "pane-clash-ask",
        Clash::Skip => "pane-clash-skip",
        Clash::Overwrite => "pane-clash-overwrite",
        Clash::OverwriteOlder => "pane-clash-overwrite-older",
        Clash::KeepBoth => "pane-clash-keep-both",
    })
}

/// What the copy, move or extract bar says about the path typed in `input`.
fn transfer_message(
    input: &Entity<InputState>,
    sources: &[PathBuf],
    whole: bool,
    dir: &Path,
    cx: &App,
) -> Option<Message> {
    let to = input.read(cx).value();
    if to.is_empty() {
        return None;
    }
    match destinations(sources, whole, dir, &to).1 {
        Err(problem) => Some(Message::Problem(problem)),
        Ok(note) => note.map(Message::Note),
    }
}

/// What the pack bar says about the path typed in `input`.
fn pack_message(input: &Entity<InputState>, dir: &Path, cx: &App) -> Option<Message> {
    let to = input.read(cx).value();
    if to.is_empty() {
        return None;
    }
    match pack_dest(dir, &to).1 {
        Err(problem) => Some(Message::Problem(problem)),
        Ok(note) => note.map(Message::Note),
    }
}

/// The archive the path `to` typed in the pack bar names, resolved against
/// `dir`, and what [`transfer::check_pack`] says of it.
fn pack_dest(dir: &Path, to: &str) -> (PathBuf, Result<Option<String>, String>) {
    let dest = dir.join(to);
    let checked = transfer::check_pack(&dest);
    (dest, checked)
}

/// Where `sources` go for the path `to` typed in the copy, move or extract
/// bar, resolved against `dir`, and what [`transfer::check`] says of it; with
/// `whole`, archive files that each go into the folder typed, as
/// [`transfer::check_into`] says.
fn destinations(
    sources: &[PathBuf],
    whole: bool,
    dir: &Path,
    to: &str,
) -> (Vec<PathBuf>, Result<Option<String>, String>) {
    if whole {
        // Spelled without the separator typed after it, as the job names it.
        let folder: PathBuf = dir.join(to).components().collect();
        let checked = transfer::check_into(&folder);
        return (vec![folder; sources.len()], checked);
    }
    let dests = transfer::destinations(sources, dir, to);
    let checked = transfer::check(sources, &dests);
    (dests, checked)
}

pub(super) fn prompt_text(prompt: &Prompt) -> (String, String) {
    match prompt {
        Prompt::DeletePermanently(paths) => (
            t!("ask-delete-permanently", what = what(paths)),
            t!("ask-delete-permanently-keys"),
        ),
        Prompt::NoBin { paths, .. } => {
            (t!("ask-no-bin", what = what(paths)), t!("ask-no-bin-keys"))
        }
    }
}
