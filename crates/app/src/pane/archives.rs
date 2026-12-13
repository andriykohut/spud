//! A pane inside an archive: what to do once a password is given, temporary
//! copies for opening and previewing, and refusing what would change the
//! archive.

use super::*;

/// What the password bar does once it's given the right password.
pub(crate) enum Then {
    /// Lists the place, which runs through the archive.
    List(PathBuf),
    /// Opens the file inside the archive in its app.
    Open(PathBuf),
    /// Opens the items inside the archive in the app `choice` stands for, as
    /// [`workspace::open_in`] does.
    OpenWith {
        paths: Vec<PathBuf>,
        choice: crate::open_with::Choice,
    },
    /// Previews the cursor's item.
    Preview,
}

impl Pane {
    /// The innermost archive the shown place is inside, as spud shows it
    /// (`D:\dl\outer.zip\inner.zip` for `D:\dl\outer.zip\inner.zip\docs`), or
    /// the outermost when an archive on the way can't be read, as of the last
    /// listing; `None` outside archives.
    pub fn archive(&self) -> Option<&Path> {
        self.archive.as_deref()
    }

    /// Where the open password bar leads once given the password: the place
    /// it lists, the file it opens, the first of the items it opens in
    /// another app, or for a preview the archive; `None` while it isn't open.
    pub(crate) fn password_place(&self) -> Option<&Path> {
        match &self.bar {
            Some((Bar::Password { archive, then, .. }, _)) => Some(match then {
                Then::List(path) | Then::Open(path) => path,
                Then::OpenWith { paths, .. } => paths.first()?,
                Then::Preview => archive,
            }),
            _ => None,
        }
    }

    /// Opens the file at `path` inside the shown archive in its app, from its
    /// copy in the temporary folder (see [`Pane::copy_out`]); the note says
    /// the copy is temporary. An archive that needs a password not given yet
    /// opens the password bar instead, which opens the file once it's given.
    pub(super) fn open_copy(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let (name, archive) = (file_name(&path), self.archive.as_deref().map(file_name));
        let Some(copied) = self.copy_out(vec![path.clone()], cx) else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let copied = copied.await;
            let opened = this.update_in(cx, |this, window, cx| match copied {
                Ok(copies) => Some(crate::opener::open(&copies[0], cx)),
                Err(e) => {
                    match archive::problem(&e) {
                        Some(archive::Problem::NeedsPassword(archive)) => {
                            this.ask_password(archive.clone(), Then::Open(path), window, cx);
                        }
                        _ => this.set_note(error_text(&e), cx),
                    }
                    None
                }
            });
            let Ok(Some(opened)) = opened else {
                return;
            };
            let note = if opened.await {
                t!("note-opened-copy", name = archive.unwrap_or_default())
            } else {
                t!("note-no-app-opened", name = name)
            };
            this.update(cx, |this, cx| this.set_note(note, cx)).ok();
        })
        .detach();
    }

    /// Copies `paths`, files inside the shown archive, to the temporary
    /// folder off the UI thread, the note saying so meanwhile; the task gives
    /// the copies. `None`, doing nothing, while any of them is still being
    /// copied for an earlier open.
    pub(crate) fn copy_out(
        &mut self,
        paths: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) -> Option<Task<io::Result<Vec<PathBuf>>>> {
        if paths.iter().any(|path| self.copying.contains(path)) {
            return None;
        }
        self.copying.extend(paths.iter().cloned());
        let note = match paths.as_slice() {
            [one] => t!("note-extracting", name = folder_name(one)),
            many => t!("note-extracting-many", count = many.len()),
        };
        self.set_note(note.clone(), cx);
        let copied = cx.background_executor().spawn({
            let paths = paths.clone();
            async move { paths.iter().map(|p| archive::local_copy(p)).collect() }
        });
        Some(cx.spawn(async move |this, cx| {
            let copies = copied.await;
            this.update(cx, |this, cx| {
                for path in &paths {
                    this.copying.remove(path);
                }
                this.take_back_note(&note, cx);
            })
            .ok();
            copies
        }))
    }

    /// Whether the pane is inside an archive, which nothing changes; if so,
    /// the note says it can't be changed.
    pub fn refuse_in_archive(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(archive) = self.archive() else {
            return false;
        };
        let note = archive::read_only(archive);
        self.set_note(note, cx);
        true
    }

    /// Opens the password bar, in place of any field open, asking the
    /// password of `archive`, an archive as shown, then does `then` once the
    /// right one is given. Esc, or the focus leaving the bar, gives up.
    pub(crate) fn ask_password(
        &mut self,
        archive: PathBuf,
        then: Then,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // An open field losing the focus to this one would close every field, this one too.
        self.close_fields(cx);
        let input = self.open_field("", 0..0, window, cx);
        input.update(cx, |input, cx| input.set_masked(true, window, cx));
        self.bar = Some((
            Bar::Password {
                archive,
                then,
                wrong: false,
            },
            input,
        ));
        cx.notify();
    }

    /// Tries the password typed in the password bar off the UI thread. The
    /// right one closes the bar and does what it was asked for; a wrong one
    /// empties the field and says so; an error closes the bar and shows as
    /// a note.
    pub(super) fn try_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((Bar::Password { archive, .. }, input)) = &self.bar else {
            return;
        };
        let password = input.read(cx).value().to_string();
        if password.is_empty() {
            return;
        }
        let archive = archive.clone();
        let tried = cx
            .background_executor()
            .spawn(async move { archive::try_password(&archive, &password) });
        let field = input.clone();
        cx.spawn_in(window, async move |this, cx| {
            let tried = tried.await;
            this.update_in(cx, |this, window, cx| {
                // The bar closed, or another opened, meanwhile.
                let Some((Bar::Password { wrong, .. }, input)) = &mut this.bar else {
                    return;
                };
                if *input != field {
                    return;
                }
                match tried {
                    Ok(true) => {
                        let Some((Bar::Password { then, .. }, _)) = this.bar.take() else {
                            return;
                        };
                        this.cancel_field(&CancelField, window, cx);
                        match then {
                            Then::List(place) => this.navigate(place, None, HashSet::new(), cx),
                            Then::Open(file) => this.open_copy(file, window, cx),
                            Then::OpenWith { paths, choice } => {
                                // `open_in` reads the pane, which can't be read while it's
                                // being updated here.
                                let pane = cx.entity();
                                window.defer(cx, move |window, cx| {
                                    workspace::open_in(pane, paths, choice, window, cx);
                                });
                            }
                            Then::Preview => {
                                window.dispatch_action(workspace::QuickView.boxed_clone(), cx);
                            }
                        }
                    }
                    Ok(false) => {
                        *wrong = true;
                        field.update(cx, |input, cx| input.set_value("", window, cx));
                        cx.notify();
                    }
                    Err(e) => {
                        this.cancel_field(&CancelField, window, cx);
                        this.set_note(error_text(&e), cx);
                    }
                }
            })
            .ok();
        })
        .detach();
    }
}

/// The innermost archive the place `dir` is inside, as spud shows it, or the
/// outermost when an archive on the way to it can't be read; `None` outside
/// archives. May read the archives on the way.
pub(super) fn archive_of(dir: &Path) -> Option<PathBuf> {
    let (outermost, _) = archive::boundary(dir)?;
    Some(archive::shown_archive(dir).unwrap_or(outermost))
}
