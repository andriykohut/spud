//! A pane inside an archive: what to do once a password is given, temporary
//! copies for opening and previewing, extracting, and refusing what would
//! change the archive.

use super::*;

/// Extracting `sources` to `dests`, as [`transfer::run`] does with
/// [`Transfer::Extract`], settling items already there by `on_clash`. With
/// `dropped`, the job tells where it went once done, as a drop's copy does.
pub(crate) struct Extraction {
    pub(crate) sources: Vec<PathBuf>,
    pub(crate) dests: Vec<PathBuf>,
    pub(crate) on_clash: Clash,
    pub(crate) dropped: bool,
}

/// What the password bar does once it's given the right password.
pub(crate) enum Then {
    /// Lists `place`, which runs through the archive, with the cursor on the
    /// item at `select`.
    List {
        place: PathBuf,
        select: Option<PathBuf>,
    },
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
    /// Goes on with the extraction (see [`Pane::extract`]).
    Extract(Extraction),
}

impl Pane {
    /// The innermost archive the shown place is inside, as spud shows it
    /// (`D:\dl\outer.zip\inner.zip` for `D:\dl\outer.zip\inner.zip\docs`), or
    /// the outermost when an archive on the way can't be read, as of the last
    /// listing; `None` outside archives.
    pub fn archive(&self) -> Option<&Path> {
        self.archive.as_deref()
    }

    /// The places whose archives' passwords the pane still needs: where the
    /// open password bar leads once given the password (the place it lists,
    /// the file it opens, the items it opens in another app, for a preview
    /// the archive, for an extraction its sources), and the sources of the
    /// extractions being checked for passwords. Once one is gone, so is its
    /// archive's password, unless something else is inside it (see
    /// [`archive::keep_passwords_for`]).
    pub(crate) fn password_places(&self) -> impl Iterator<Item = &PathBuf> {
        let asking: &[PathBuf] = match &self.bar {
            Some((Bar::Password { archive, then, .. }, _)) => match then {
                Then::List { place: path, .. } | Then::Open(path) => std::slice::from_ref(path),
                Then::OpenWith { paths, .. } => paths,
                Then::Preview => std::slice::from_ref(archive),
                Then::Extract(e) => &e.sources,
            },
            _ => &[],
        };
        asking.iter().chain(&self.extracting)
    }

    /// Queues `e` as a job once every password it needs is known: an archive
    /// that needs one not given yet opens the password bar, whose right
    /// password goes on with it; an error reading the archives shows as a
    /// note. A password given on the way is forgotten if no job follows,
    /// unless a place still needs it (see [`Pane::password_places`]). Every
    /// way of extracting comes here. The archives are read off the UI thread.
    pub(crate) fn extract(&mut self, e: Extraction, window: &mut Window, cx: &mut Context<Self>) {
        let sources = e.sources.clone();
        self.extracting.extend(sources.iter().cloned());
        let locked = cx
            .background_executor()
            .spawn(async move { archive::locked_under(&sources) });
        cx.spawn_in(window, async move |this, cx| {
            let locked = locked.await;
            this.update_in(cx, |this, window, cx| {
                for source in &e.sources {
                    if let Some(at) = this.extracting.iter().position(|s| s == source) {
                        this.extracting.swap_remove(at);
                    }
                }
                match locked {
                    Ok(Some(archive)) => this.ask_password(archive, Then::Extract(e), window, cx),
                    Ok(None) => {
                        let origin = this.origin(cx);
                        let Extraction {
                            sources,
                            dests,
                            on_clash,
                            dropped,
                        } = e;
                        this.jobs.update(cx, |jobs, cx| {
                            if dropped {
                                jobs.add_dropped(Transfer::Extract, sources, dests, origin, cx);
                            } else {
                                jobs.add(Transfer::Extract, sources, dests, on_clash, origin, cx);
                            }
                        });
                    }
                    Err(err) => this.set_note(error_text(&err), cx),
                }
            })
            .ok();
        })
        .detach();
    }

    /// Extracts the targets, archive files, whole into the folder shown,
    /// leaving clashes to decide on. Inside an archive, which can't be
    /// changed, or when a target isn't an archive, the note says so instead.
    pub(super) fn extract_here(
        &mut self,
        _: &ExtractHere,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sources = self.targets(cx);
        if self.refuse_in_archive(cx) || sources.is_empty() {
            return;
        }
        if let Some(note) = not_an_archive(&sources) {
            self.set_note(note, cx);
            return;
        }
        let e = Extraction {
            dests: vec![self.dir.clone(); sources.len()],
            sources,
            on_clash: Clash::Ask,
            dropped: false,
        };
        self.extract(e, window, cx);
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
                            Then::List { place, select } => {
                                this.navigate(place, select, HashSet::new(), cx);
                            }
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
                            Then::Extract(e) => this.extract(e, window, cx),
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

/// The note naming the first of `paths` that isn't an archive file spud can
/// open; `None` when every one is. Looks each up on disk.
pub(super) fn not_an_archive(paths: &[PathBuf]) -> Option<String> {
    let not = paths
        .iter()
        .find(|p| archive::Format::of(&file_name(p)).is_none() || !p.is_file())?;
    Some(t!("note-not-an-archive", name = file_name(not)))
}

/// The innermost archive the place `dir` is inside, as spud shows it, or the
/// outermost when an archive on the way to it can't be read; `None` outside
/// archives. May read the archives on the way.
pub(super) fn archive_of(dir: &Path) -> Option<PathBuf> {
    let (outermost, _) = archive::boundary(dir)?;
    Some(archive::shown_archive(dir).unwrap_or(outermost))
}
