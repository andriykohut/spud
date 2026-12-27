//! Copies, moves and extractions running in the background. Jobs on different
//! disks run at once; jobs sharing a disk wait their turn. A strip at the
//! bottom of the window sums them up while any are left, and Ctrl+J opens a
//! drawer above it with one row per job to pause or cancel it. A job that met
//! items already at their destination finishes everything else first; its row
//! then expands into a list of those conflicts, each settled with a key that
//! starts a new job, followed by the items that failed or lost details, each
//! with its whole reason. Jobs also keeps the last file operation, from either
//! pane or a job, for Ctrl+Z to undo as a job of its own.

use std::{
    collections::VecDeque,
    ops::Range,
    path::{Path, PathBuf},
    sync::{Arc, atomic::Ordering::Relaxed},
    time::{Duration, Instant, SystemTime},
};

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    component::{ActiveTheme as _, h_flex, live_region::LiveRegion, v_flex},
    *,
};
use spud_core::{
    archive, format_size, format_time, t,
    transfer::{self, Clash, Conflict, Facts, Progress, Report, Transfer},
    undo::{self, Done},
};

use crate::layout::{content_width, text_width};
use crate::pane::{Origin, Pane, folder_name};
use crate::theme as ink;
use crate::update::{self, Updates};
use crate::{keys, settings_screen, workspace};

actions!(
    jobs,
    [
        ToggleJobs,
        PreviousJob,
        NextJob,
        PauseJob,
        CancelJob,
        CloseJobs,
        ConfirmQuit,
        StayOpen,
        Overwrite,
        OverwriteOlder,
        KeepBoth,
        Skip,
        OverwriteAll,
        OverwriteOlderAll,
        KeepBothAll,
        SkipAll
    ]
);

pub(crate) const CONTEXT: &str = "Jobs";
const QUIT: &str = "QuitPrompt";
/// How often running jobs' progress is read for the strip and the drawer.
const TICK: Duration = Duration::from_millis(250);
/// Readings kept for the speed, so it averages over the last three seconds.
const SAMPLES: usize = 12;
/// Height of a job's row and of a row in its conflict list, and how many
/// conflict rows show before the list scrolls.
const CONFLICT_ROW: f32 = 22.;
const CONFLICT_ROWS: usize = 8;
/// Conflict rows start under the job's name, past its verb column.
const CONFLICT_INDENT: f32 = 65.;
/// The message of the keys that settle the conflict under the cursor, for the drawer's top line.
const CONFLICT_KEYS: &str = "jobs-conflict-keys";
/// [`CONFLICT_KEYS`] with the vim keys on, where `k` moves up and `b` keeps both.
const VIM_CONFLICT_KEYS: &str = "jobs-conflict-keys-vim";
/// Width of the size and date of one side of a conflict.
const CONFLICT_SIDE: f32 = 190.;

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new(secondary!("j"), ToggleJobs, Some(crate::workspace::CONTEXT)),
        KeyBinding::new("up", PreviousJob, Some(CONTEXT)),
        KeyBinding::new("down", NextJob, Some(CONTEXT)),
        KeyBinding::new("space", PauseJob, Some(CONTEXT)),
        KeyBinding::new("delete", CancelJob, Some(CONTEXT)),
        KeyBinding::new("escape", CloseJobs, Some(CONTEXT)),
        KeyBinding::new("o", Overwrite, Some(CONTEXT)),
        KeyBinding::new("u", OverwriteOlder, Some(CONTEXT)),
        KeyBinding::new("k", KeepBoth, Some(CONTEXT)),
        KeyBinding::new("s", Skip, Some(CONTEXT)),
        KeyBinding::new("shift-o", OverwriteAll, Some(CONTEXT)),
        KeyBinding::new("shift-u", OverwriteOlderAll, Some(CONTEXT)),
        KeyBinding::new("shift-k", KeepBothAll, Some(CONTEXT)),
        KeyBinding::new("shift-s", SkipAll, Some(CONTEXT)),
        KeyBinding::new("enter", ConfirmQuit, Some(QUIT)),
        KeyBinding::new("escape", StayOpen, Some(QUIT)),
        KeyBinding::new("tab", NoAction, Some(QUIT)),
    ]);
    if cfg!(target_os = "macos") {
        // The Mac's key for Del in the file list, bound after it so that the palette shows it.
        cx.bind_keys([KeyBinding::new("cmd-backspace", CancelJob, Some(CONTEXT))]);
    }
}

/// A job ended. `finished` are the sources from `origin`'s folder that made
/// it; `changed` are the folders that gained or lost items; `message` is
/// what an undo job has to say to `origin`.
pub struct JobDone {
    pub origin: Origin,
    pub finished: Vec<PathBuf>,
    pub changed: Vec<PathBuf>,
    pub message: Option<String>,
}

/// The last file operation, the one Ctrl+Z undoes.
pub enum Last {
    Nothing,
    /// A job that hasn't finished, known by its progress.
    Running(Arc<Progress>),
    /// What a finished operation did, and the operation in words, such as
    /// "copy of 3 items to D:\backup".
    Did(Done, String),
    /// A permanent delete, which can't be undone.
    Permanent,
}

struct Job {
    how: Transfer,
    sources: Vec<PathBuf>,
    dests: Vec<PathBuf>,
    on_clash: Clash,
    /// Whether an item being replaced that can't go to the Recycle Bin is
    /// deleted for good; the user agreed to that for the job's items.
    for_good: bool,
    /// For a job that undoes an operation: what the operation did, and the
    /// operation in words. Such a job does only that.
    undo: Option<(Done, String)>,
    /// Whether the job tells its origin what it did once it finishes
    /// without problems, as no bar said what it would do.
    says_done: bool,
    /// The folder the job's items were picked in. Settling a conflict inside
    /// a moved folder moves a nested item; the folders it leaves empty are
    /// removed up to here.
    within: PathBuf,
    /// Whether it extracts archive files whole, each into the folder its
    /// destination names, rather than items to their destinations.
    whole: bool,
    disks: Vec<String>,
    origin: Origin,
    progress: Arc<Progress>,
    state: State,
    /// Recent readings of the time and the bytes done, for the speed.
    samples: VecDeque<(Instant, u64)>,
}

enum State {
    Queued,
    Running,
    /// Done, but with items skipped or failed; it stays until dismissed.
    Finished(Report),
}

/// Closing the window while jobs are left.
#[derive(PartialEq)]
enum Quit {
    No,
    /// Asking whether to cancel the jobs and close.
    Asking,
    /// Cancelled the jobs; the window closes once they've stopped.
    Closing(AnyWindowHandle),
}

pub struct Jobs {
    list: Vec<Job>,
    open: bool,
    selected: usize,
    /// The cursor's row in the list under the selected job, its conflicts
    /// then its failures; `None` while it's on the job's own row.
    conflict: Option<usize>,
    conflict_scroll: UniformListScrollHandle,
    focus: FocusHandle,
    /// Where focus goes back to when the drawer or the quit question closes.
    came_from: Option<FocusHandle>,
    quit: Quit,
    quit_focus: FocusHandle,
    ticking: bool,
    last: Last,
    /// A file list's focus, where the footer looks up the keys of its hints.
    hints_at: Option<FocusHandle>,
    /// The panes whose vim keys' words the footer shows, for the one with the keys.
    panes: Vec<WeakEntity<Pane>>,
    /// What the footer's update notice tells of.
    updates: Option<Entity<Updates>>,
    /// What a screen reader was last told of a job ending, and how many times
    /// it has been told: each telling is a new live region, so the same words
    /// twice are read out twice.
    said: (usize, SharedString),
}

/// The commands the footer hints at, each with the word it shows. A footer
/// without room for them all gives up the first ones first: the last two
/// lead to every key and command.
const HINTS: [(&str, &dyn Action); 5] = [
    ("jobs-hint-preview", &workspace::QuickView),
    ("jobs-hint-copy", &workspace::CopyTo),
    ("jobs-hint-move", &workspace::MoveTo),
    ("jobs-hint-commands", &workspace::OpenPalette),
    ("jobs-hint-keys", &settings_screen::ShowKeys),
];

impl EventEmitter<JobDone> for Jobs {}

impl Jobs {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            list: Vec::new(),
            open: false,
            selected: 0,
            conflict: None,
            conflict_scroll: UniformListScrollHandle::new(),
            focus: cx.focus_handle(),
            came_from: None,
            quit: Quit::No,
            quit_focus: cx.focus_handle(),
            ticking: false,
            last: Last::Nothing,
            hints_at: None,
            panes: Vec::new(),
            updates: None,
            said: (0, SharedString::default()),
        }
    }

    /// Has the footer tell of a newer release `updates` knows of, after the
    /// vim words and the jobs strip; the hints give way to it.
    pub fn show_update(&mut self, updates: Entity<Updates>, cx: &mut Context<Self>) {
        cx.observe(&updates, |_, _, cx| cx.notify()).detach();
        self.updates = Some(updates);
    }

    /// Shows key hints in the footer, with the keys that run each command
    /// from the file list focused by `list`.
    pub fn hint_keys_of(&mut self, list: FocusHandle) {
        self.hints_at = Some(list);
    }

    /// Has the footer show, at its left, the vim keys' words of whichever of
    /// `panes` has the keys (see [`Pane::footer_words`]), redrawn as keys are
    /// typed towards a command.
    pub fn show_words_of(
        &mut self,
        panes: Vec<WeakEntity<Pane>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.panes = panes;
        cx.observe_pending_input(window, |_, _, cx| cx.notify())
            .detach();
    }

    /// The key that runs `action` from a file list, as a key cap; `None`
    /// without a list to ask or a key bound.
    fn key_cap(&self, action: &dyn Action, window: &Window, cx: &App) -> Option<(String, Div)> {
        let binding =
            window.highest_precedence_binding_for_action_in(action, self.hints_at.as_ref()?)?;
        let key = keys::show_binding(&binding);
        let cap = ink::key_hint(key.clone(), cx);
        Some((key, cap))
    }

    /// How far the running jobs are, from 0 to 1; `None` while none has
    /// anything to copy.
    fn fraction(&self) -> Option<f32> {
        let running = self
            .list
            .iter()
            .filter(|j| matches!(j.state, State::Running));
        let (mut done, mut total) = (0, 0);
        for job in running {
            done += job.progress.done.load(Relaxed);
            total += job.progress.total.load(Relaxed);
        }
        (total > 0).then_some(done as f32 / total as f32)
    }

    /// Queues copying or moving `sources` to `dests` for `origin`, settling
    /// existing destinations by `on_clash`, and starts it right away unless a
    /// job using one of the same disks is ahead of it.
    pub fn add(
        &mut self,
        how: Transfer,
        sources: Vec<PathBuf>,
        dests: Vec<PathBuf>,
        on_clash: Clash,
        origin: Origin,
        cx: &mut Context<Self>,
    ) {
        let within = picked_in(&sources);
        self.queue(Job::new(how, sources, dests, on_clash, origin, within), cx);
    }

    /// Queues copying or extracting `sources`, dropped on `origin`, to
    /// `dests`, as [`Jobs::add`] does with clashes left to decide on; once it
    /// finishes without problems, it tells `origin` what it copied or
    /// extracted.
    pub fn add_dropped(
        &mut self,
        how: Transfer,
        sources: Vec<PathBuf>,
        dests: Vec<PathBuf>,
        origin: Origin,
        cx: &mut Context<Self>,
    ) {
        let within = picked_in(&sources);
        let mut job = Job::new(how, sources, dests, Clash::Ask, origin, within);
        job.says_done = true;
        self.queue(job, cx);
    }

    fn queue(&mut self, job: Job, cx: &mut Context<Self>) {
        self.last = Last::Running(job.progress.clone());
        self.list.push(job);
        self.schedule(cx);
        cx.notify();
    }

    /// Makes `last` the operation Ctrl+Z undoes.
    pub fn remember(&mut self, last: Last) {
        self.last = last;
    }

    /// How many jobs have a source or destination under one of `roots`:
    /// running, paused, queued, or finished with conflicts left to settle.
    pub fn using(&self, roots: &[PathBuf]) -> usize {
        let on = |path: &PathBuf| roots.iter().any(|root| path.starts_with(root));
        self.list
            .iter()
            .filter(|job| !matches!(job.state, State::Finished(_)) || !job.conflicts().is_empty())
            .filter(|job| job.sources.iter().chain(&job.dests).any(on))
            .count()
    }

    /// The sources of the extractions still in the drawer: running, paused,
    /// queued, or finished with conflicts left to settle.
    pub fn reading(&self) -> Vec<PathBuf> {
        (self.list.iter())
            .filter(|job| job.how == Transfer::Extract && job.undo.is_none())
            .filter(|job| !matches!(job.state, State::Finished(_)) || !job.conflicts().is_empty())
            .flat_map(|job| job.sources.clone())
            .collect()
    }

    /// Starts undoing the last file operation as a job whose outcome goes to
    /// `origin`, or says why there's nothing to start.
    pub fn undo(&mut self, origin: Origin, cx: &mut Context<Self>) -> Option<String> {
        match std::mem::replace(&mut self.last, Last::Nothing) {
            Last::Did(done, what) => {
                // Where items move back from and to, so the job waits for jobs on the same disks.
                let (sources, dests) = match &done {
                    Done::Transferred { placed, .. } => placed
                        .iter()
                        .map(|p| (p.dest.clone(), p.source.clone()))
                        .unzip(),
                    _ => Default::default(),
                };
                let mut job = Job::new(
                    Transfer::Move,
                    sources,
                    dests,
                    Clash::Skip,
                    origin,
                    PathBuf::new(),
                );
                job.undo = Some((done, what));
                self.queue(job, cx);
                None
            }
            Last::Nothing => Some(t!("note-nothing-to-undo")),
            Last::Running(progress) => {
                self.last = Last::Running(progress);
                Some(t!("note-undo-still-running"))
            }
            Last::Permanent => {
                self.last = Last::Permanent;
                Some(t!("note-cant-undo-permanent"))
            }
        }
    }

    /// How many jobs haven't finished.
    pub fn active(&self) -> usize {
        let active = |j: &&Job| !matches!(j.state, State::Finished(_));
        self.list.iter().filter(active).count()
    }

    /// Starts each queued job that shares no disk with a running job or with
    /// an unpaused job queued before it, so jobs on one disk run in order.
    fn schedule(&mut self, cx: &mut Context<Self>) {
        let mut taken: Vec<String> = self
            .list
            .iter()
            .filter(|j| matches!(j.state, State::Running))
            .flat_map(|j| j.disks.clone())
            .collect();
        for ix in 0..self.list.len() {
            let job = &self.list[ix];
            if !matches!(job.state, State::Queued) || job.progress.paused.load(Relaxed) {
                continue;
            }
            let free = !job.disks.iter().any(|d| taken.contains(d));
            taken.extend(job.disks.clone());
            if free {
                self.start(ix, cx);
            }
        }
    }

    fn start(&mut self, ix: usize, cx: &mut Context<Self>) {
        let job = &mut self.list[ix];
        job.state = State::Running;
        let (sources, dests, how) = (job.sources.clone(), job.dests.clone(), job.how);
        let (on_clash, for_good, within) = (job.on_clash, job.for_good, job.within.clone());
        let undoing = job.undo.as_ref().map(|(done, _)| done.clone());
        let progress = job.progress.clone();
        let running = cx.background_executor().spawn(async move {
            let report = match &undoing {
                Some(done) => undo::undo(done, &progress),
                None => {
                    let report =
                        transfer::run(&sources, &dests, how, on_clash, for_good, &progress);
                    if how == Transfer::Move {
                        for source in &report.finished {
                            transfer::remove_empty_parents(source, &within);
                        }
                    }
                    report
                }
            };
            (report, SystemTime::now())
        });
        let progress = job.progress.clone();
        cx.spawn(async move |this, cx| {
            let (report, at) = running.await;
            this.update(cx, |this, cx| this.finish(&progress, report, at, cx))
                .ok();
        })
        .detach();
        self.tick(cx);
    }

    /// Reads running jobs' progress every [`TICK`] while any are running.
    fn tick(&mut self, cx: &mut Context<Self>) {
        if self.ticking {
            return;
        }
        self.ticking = true;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                let running = this.update(cx, |this, cx| {
                    let now = Instant::now();
                    let mut running = false;
                    for job in &mut this.list {
                        if matches!(job.state, State::Running) {
                            running = true;
                            job.samples
                                .push_back((now, job.progress.done.load(Relaxed)));
                            if job.samples.len() > SAMPLES {
                                job.samples.pop_front();
                            }
                        }
                    }
                    this.ticking = running;
                    cx.notify();
                    running
                });
                if !matches!(running, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    /// Wraps up the job with `progress`, which ended at `at` as `report` says.
    fn finish(
        &mut self,
        progress: &Arc<Progress>,
        mut report: Report,
        at: SystemTime,
        cx: &mut Context<Self>,
    ) {
        let Some(ix) = self
            .list
            .iter()
            .position(|j| Arc::ptr_eq(&j.progress, progress))
        else {
            return;
        };
        let job = &self.list[ix];
        let (changed, mut message) = match &job.undo {
            Some((done, what)) => (done.folders(), Some(undone(what, &report))),
            None => {
                let moved_from = (job.sources.iter())
                    .filter(|_| job.how == Transfer::Move)
                    .filter_map(|p| p.parent());
                let mut changed: Vec<PathBuf> = (job.dests.iter())
                    .filter_map(|d| job.folder_of(d))
                    .chain(moved_from)
                    .map(Path::to_path_buf)
                    .collect();
                if job.how == Transfer::Move {
                    changed.push(job.within.clone());
                }
                changed.sort();
                changed.dedup();
                (changed, None)
            }
        };
        let clean = !report.has_problems() && !report.cancelled;
        let mut undoable = false;
        if matches!(&self.last, Last::Running(p) if Arc::ptr_eq(p, progress)) {
            let placed = std::mem::take(&mut report.placed);
            let made = std::mem::take(&mut report.made);
            self.last = if job.undo.is_none() && !(placed.is_empty() && made.is_empty()) {
                let what = job.done_what();
                let done = Done::Transferred {
                    // Undoing an extraction or a pack takes back what it made, as undoing a copy
                    // does.
                    how: match job.how {
                        Transfer::Extract | Transfer::Pack => Transfer::Copy,
                        how => how,
                    },
                    placed,
                    made,
                    at,
                };
                undoable = true;
                Last::Did(done, what)
            } else {
                Last::Nothing
            };
        }
        if job.says_done && clean {
            let what = crate::pane::what(&job.sources);
            let to = job.dests.first().and_then(|d| job.folder_of(d));
            let to = to.map(folder_name).unwrap_or_default();
            let key = undoable
                .then(|| crate::keys::shown(&workspace::Undo, cx))
                .flatten();
            let (said, said_undo) = match job.how {
                Transfer::Extract => ("note-extracted-to", "note-extracted-to-undo"),
                _ => ("note-copied-to", "note-copied-to-undo"),
            };
            message = Some(match key {
                Some(key) => t!(said_undo, what = what, to = to, key = key),
                None => t!(said, what = what, to = to),
            });
        }
        // An undo, and a copy that says it's done, tell of it in a pane's note instead.
        if message.is_none() && (clean || report.has_problems()) {
            let status = if clean {
                t!("job-done")
            } else {
                report.to_string()
            };
            self.said = (self.said.0 + 1, job.described(&status).into());
        }
        cx.emit(JobDone {
            origin: job.origin.clone(),
            finished: report.finished.clone(),
            changed,
            message,
        });
        if report.has_problems() {
            // The cursor on the job's row drops into the list as it appears, ready for a key.
            if ix == self.selected && !report.conflicts.is_empty() {
                self.conflict = Some(0);
            }
            self.list[ix].state = State::Finished(report);
        } else {
            self.remove(ix);
        }
        self.schedule(cx);
        if let Quit::Closing(window) = self.quit
            && self.active() == 0
        {
            window
                .update(cx, |_, window, _| window.remove_window())
                .ok();
        }
        cx.notify();
    }

    /// Removes job `ix`, keeping the cursor on the job it was on.
    fn remove(&mut self, ix: usize) {
        let job = self.list.remove(ix);
        if matches!(&self.last, Last::Running(p) if Arc::ptr_eq(p, &job.progress)) {
            self.last = Last::Nothing;
        }
        if ix < self.selected {
            self.selected -= 1;
        } else if ix == self.selected {
            self.conflict = None;
        }
        self.selected = self.selected.min(self.list.len().saturating_sub(1));
    }

    /// Opens the drawer and focuses it, with the cursor on the first
    /// conflict there is, or closes it and puts focus back.
    pub fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.open {
            self.close(&CloseJobs, window, cx);
        } else {
            if let Some(ix) = self.list.iter().position(|j| !j.conflicts().is_empty()) {
                self.selected = ix;
                self.conflict = Some(0);
                self.conflict_scroll.scroll_to_item(0, ScrollStrategy::Top);
            }
            self.open = true;
            self.came_from = window.focused(cx);
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    fn close(&mut self, _: &CloseJobs, window: &mut Window, cx: &mut Context<Self>) {
        self.open = false;
        if let Some(focus) = self.came_from.take() {
            focus.focus(window, cx);
        }
        cx.notify();
    }

    /// Moves the cursor up a row; the selected job's conflicts are rows under it.
    fn previous(&mut self, _: &PreviousJob, _: &mut Window, cx: &mut Context<Self>) {
        self.conflict = match self.conflict {
            Some(0) => None,
            Some(c) => Some(c - 1),
            None => {
                self.selected = self.selected.saturating_sub(1);
                None
            }
        };
        self.reveal_conflict();
        cx.notify();
    }

    /// Moves the cursor down a row, through the selected job's conflicts and failures.
    fn next(&mut self, _: &NextJob, _: &mut Window, cx: &mut Context<Self>) {
        let count = self
            .list
            .get(self.selected)
            .map_or(0, |j| j.conflicts().len() + j.failures().len());
        match self.conflict {
            None if count > 0 => self.conflict = Some(0),
            Some(c) if c + 1 < count => self.conflict = Some(c + 1),
            _ if self.selected + 1 < self.list.len() => {
                self.selected += 1;
                self.conflict = None;
            }
            _ => {}
        }
        self.reveal_conflict();
        cx.notify();
    }

    fn reveal_conflict(&self) {
        if let Some(c) = self.conflict {
            self.conflict_scroll
                .scroll_to_item(c, ScrollStrategy::Nearest);
        }
    }

    /// Settles the conflict under the cursor, or with `all` every conflict of
    /// the selected job, the way `clash` says, as a new job; skipping just
    /// drops them from the list. Replacing a conflict whose existing item
    /// can't go to the Recycle Bin deletes that item for good, in a job of
    /// its own. A job with nothing left to show goes away.
    fn resolve(&mut self, clash: Clash, all: bool, cx: &mut Context<Self>) {
        let ix = self.selected;
        let Some(Job {
            state: State::Finished(report),
            ..
        }) = self.list.get_mut(ix)
        else {
            return;
        };
        let picked: Vec<Conflict> = match self.conflict {
            _ if all => std::mem::take(&mut report.conflicts),
            Some(c) if c < report.conflicts.len() => vec![report.conflicts.remove(c)],
            _ => return,
        };
        let left = report.conflicts.len();
        let settled = !report.has_problems();
        self.conflict = match self.conflict {
            Some(c) if left > 0 => Some(c.min(left - 1)),
            _ => None,
        };
        let job = &self.list[ix];
        let (how, origin, within) = (job.how, job.origin.clone(), job.within.clone());
        if settled {
            self.remove(ix);
        }
        if clash != Clash::Skip {
            let (no_bin, binnable): (Vec<Conflict>, Vec<Conflict>) =
                picked.into_iter().partition(|c| c.no_bin);
            for (picked, for_good) in [(binnable, false), (no_bin, true)] {
                if picked.is_empty() {
                    continue;
                }
                let (sources, dests) = picked.into_iter().map(|c| (c.source, c.dest)).unzip();
                let mut job = Job::new(how, sources, dests, clash, origin.clone(), within.clone());
                job.for_good = for_good;
                self.queue(job, cx);
            }
        }
        cx.notify();
    }

    fn pause(&mut self, _: &PauseJob, _: &mut Window, cx: &mut Context<Self>) {
        self.toggle_pause(self.selected, cx);
    }

    /// Pauses or resumes job `ix`. A paused job that hasn't started yet
    /// stays out of the queue, letting jobs behind it on its disks start.
    fn toggle_pause(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(job) = self.list.get(ix) else {
            return;
        };
        if !matches!(job.state, State::Finished(_)) {
            job.progress.paused.fetch_xor(true, Relaxed);
            self.schedule(cx);
            cx.notify();
        }
    }

    fn cancel(&mut self, _: &CancelJob, _: &mut Window, cx: &mut Context<Self>) {
        self.cancel_job(self.selected, cx);
    }

    /// Cancels job `ix`, or dismisses it once it's finished. A running job
    /// ends after removing the file it was halfway through.
    fn cancel_job(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(job) = self.list.get(ix) else {
            return;
        };
        match job.state {
            State::Running => job.progress.cancelled.store(true, Relaxed),
            State::Queued | State::Finished(_) => {
                self.remove(ix);
                self.schedule(cx);
            }
        }
        cx.notify();
    }

    /// Whether the window may close now. While jobs are left it asks first
    /// and says no.
    pub fn allow_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match self.quit {
            _ if self.active() == 0 => true,
            Quit::No => {
                self.quit = Quit::Asking;
                self.came_from = window.focused(cx);
                self.quit_focus.focus(window, cx);
                cx.notify();
                false
            }
            Quit::Asking | Quit::Closing(_) => false,
        }
    }

    fn confirm_quit(&mut self, _: &ConfirmQuit, window: &mut Window, cx: &mut Context<Self>) {
        for job in &self.list {
            job.progress.cancelled.store(true, Relaxed);
        }
        self.list.retain(|j| matches!(j.state, State::Running));
        if self.list.is_empty() {
            window.remove_window();
        } else {
            self.quit = Quit::Closing(window.window_handle());
        }
        cx.notify();
    }

    fn stay_open(&mut self, _: &StayOpen, window: &mut Window, cx: &mut Context<Self>) {
        self.quit = Quit::No;
        if let Some(focus) = self.came_from.take() {
            focus.focus(window, cx);
        }
        cx.notify();
    }

    fn render_row(
        &self,
        ix: usize,
        job: &Job,
        focused: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let tones = ink::tones(cx);
        let theme = cx.theme();
        let (fraction, status) = job.status();
        let (verb, what, to) = job.parts();
        let finished = matches!(job.state, State::Finished(_));
        // Conflicts wait for a decision; only items that failed are an error.
        let failed = matches!(&job.state, State::Finished(r) if !r.failed.is_empty());
        let fill = if failed {
            theme.danger
        } else if finished {
            theme.blue
        } else if job.progress.paused.load(Relaxed) {
            theme.muted_foreground
        } else {
            theme.blue
        };
        let mono = theme.mono_font_family.clone();
        let button = |id: &'static str, label: &'static str| {
            div()
                .id((id, ix))
                .px_1()
                .rounded_sm()
                .cursor_pointer()
                .text_color(theme.muted_foreground)
                .hover(|s| s.text_color(theme.foreground).bg(theme.muted))
                .child(label)
        };
        let pause = if job.progress.paused.load(Relaxed) {
            "▶"
        } else {
            "‖"
        };
        let row = h_flex()
            .id(("job", ix))
            .aria_label(job.described(&status))
            .h(ink::scaled(CONFLICT_ROW))
            .px(ink::scaled(14.))
            .gap_3()
            .when(
                focused && ix == self.selected && self.conflict.is_none(),
                |row| row.bg(theme.accent),
            )
            .child(
                div()
                    .flex_none()
                    .min_w(ink::scaled(36.))
                    .whitespace_nowrap()
                    .text_color(theme.muted_foreground)
                    .child(verb),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .whitespace_nowrap()
                    .child(
                        div()
                            .max_w(ink::scaled(260.))
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(what),
                    )
                    .when(!to.is_empty(), |this| {
                        this.child("→")
                            // The end of a path names the folder, so a long one loses its start.
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .text_ellipsis_start()
                                    .child(to),
                            )
                    }),
            )
            .child(
                div()
                    .w(ink::scaled(120.))
                    .h(ink::scaled(2.))
                    .bg(rgb(tones.cursor))
                    .child(div().h_full().bg(fill).w(relative(fraction))),
            )
            .child(
                div()
                    .w(ink::scaled(240.))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .font_family(mono.clone())
                    .text_size(theme.mono_font_size)
                    .text_color(if failed {
                        theme.danger
                    } else if finished {
                        theme.blue
                    } else {
                        theme.muted_foreground
                    })
                    .child(status),
            )
            .when(!finished, |row| {
                row.child(
                    button("job-pause", pause)
                        .on_click(cx.listener(move |this, _, _, cx| this.toggle_pause(ix, cx))),
                )
            })
            .child(
                button("job-cancel", "✕")
                    .on_click(cx.listener(move |this, _, _, cx| this.cancel_job(ix, cx))),
            )
            .test_support();
        let conflicts = job.conflicts().len();
        let lines = conflicts + job.failures().len();
        v_flex()
            .child(row)
            .when(ix == self.selected && lines > 0, |this| {
                let header = h_flex()
                    .pl(ink::scaled(CONFLICT_INDENT))
                    .pr(ink::scaled(14.))
                    .gap_3()
                    .font_family(mono)
                    .text_size(theme.mono_font_size)
                    .text_color(rgb(tones.quiet))
                    .child(div().flex_1())
                    .child(
                        div()
                            .w(ink::scaled(CONFLICT_SIDE))
                            .text_right()
                            .child(t!("jobs-conflict-new")),
                    )
                    .child(
                        div()
                            .w(ink::scaled(CONFLICT_SIDE))
                            .text_right()
                            .child(t!("jobs-conflict-existing")),
                    );
                let shown = lines.min(CONFLICT_ROWS) as f32;
                this.when(conflicts > 0, |this| this.child(header)).child(
                    uniform_list("conflicts", lines, cx.processor(Self::conflict_rows))
                        .track_scroll(&self.conflict_scroll)
                        .h(ink::scaled(CONFLICT_ROW * shown)),
                )
            })
    }

    /// Rows `range` of the list under the selected job: its conflicts, then its failures.
    fn conflict_rows(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let tones = ink::tones(cx);
        let focused = self.focus.is_focused(window);
        let theme = cx.theme();
        let Some(job) = self.list.get(self.selected) else {
            return Vec::new();
        };
        // A whole extraction's destination is the folder its items land in, not an item.
        let base = match job.dests.first() {
            Some(folder) if job.whole => Some(folder.as_path()),
            first => first.and_then(|d| d.parent()),
        };
        let count = job.conflicts().len();
        let conflicts = &job.conflicts()[range.start.min(count)..range.end.min(count)];
        let failures = job.failures();
        let failed = (range.start.max(count)..range.end).filter_map(|i| {
            let &(path, reason, failed) = failures.get(i - count)?;
            let name = path
                .strip_prefix(&job.within)
                .unwrap_or(path)
                .display()
                .to_string();
            let row = h_flex()
                .id(("failure", i - count))
                .aria_label(format!("{name}: {reason}"))
                .w_full()
                .h(ink::scaled(CONFLICT_ROW))
                .pl(ink::scaled(CONFLICT_INDENT))
                .pr(ink::scaled(14.))
                .gap_3()
                .text_color(if failed {
                    theme.danger
                } else {
                    rgb(tones.quiet).into()
                })
                .when(focused && self.conflict == Some(i), |row| {
                    row.bg(theme.accent)
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(name),
                )
                // The reason is what the line is for, so the name gives way to it.
                .child(
                    div()
                        .flex_none()
                        .whitespace_nowrap()
                        .child(reason.to_string()),
                )
                .test_support();
            Some(row.into_any_element())
        });
        conflicts
            .iter()
            .zip(range.clone())
            .map(|(c, i)| {
                let name = base
                    .and_then(|b| c.dest.strip_prefix(b).ok())
                    .unwrap_or(&c.dest)
                    .display()
                    .to_string();
                let (new, existing) = (describe(&c.new), describe(&c.existing));
                let side = |(size, date): (String, String)| {
                    h_flex()
                        .w(ink::scaled(CONFLICT_SIDE))
                        .justify_end()
                        .gap_2()
                        .font_family(theme.mono_font_family.clone())
                        .text_size(theme.mono_font_size)
                        .text_color(theme.muted_foreground)
                        .child(size)
                        .child(date)
                };
                let no_bin = c.no_bin.then(|| t!("jobs-no-bin"));
                let label = t!(
                    "jobs-conflict",
                    name = name.as_str(),
                    new_size = new.0.as_str(),
                    new_date = new.1.as_str(),
                    old_size = existing.0.as_str(),
                    old_date = existing.1.as_str()
                );
                h_flex()
                    .id(("conflict", i))
                    .aria_label(match &no_bin {
                        Some(tag) => format!("{label} ({tag})"),
                        None => label,
                    })
                    .w_full()
                    .h(ink::scaled(CONFLICT_ROW))
                    .pl(ink::scaled(CONFLICT_INDENT))
                    .pr(ink::scaled(14.))
                    .gap_3()
                    .text_color(rgb(tones.file))
                    .when(focused && self.conflict == Some(i), |row| {
                        row.bg(theme.accent)
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(name),
                    )
                    .children(
                        no_bin.map(|tag| div().flex_none().text_color(theme.danger).child(tag)),
                    )
                    .child(side(new))
                    .child(side(existing))
                    .test_support()
                    .into_any_element()
            })
            .chain(failed)
            .collect()
    }

    /// The one-line summary at the bottom of the window.
    fn summary(&self) -> String {
        let active = self.active();
        let mut parts = Vec::new();
        if active > 0 {
            let running = self
                .list
                .iter()
                .filter(|j| matches!(j.state, State::Running));
            let (mut done, mut total, mut speed) = (0, 0, 0.);
            for job in running {
                done += job.progress.done.load(Relaxed);
                total += job.progress.total.load(Relaxed);
                speed += job.speed();
            }
            parts.push(t!("jobs-running", count = active));
            if let Some(percent) = (done * 100).checked_div(total) {
                parts.push(format!("{percent}%"));
            }
            if speed > 0. {
                parts.push(t!("jobs-speed", speed = format_size(speed as u64)));
                let left = (total.saturating_sub(done)) as f64 / speed;
                parts.push(t!("jobs-left", time = clock(left)));
            }
        }
        let conflicts: usize = self.list.iter().map(|j| j.conflicts().len()).sum();
        match conflicts {
            0 => {}
            n => parts.push(t!("jobs-conflicts", count = n)),
        }
        let failing = self
            .list
            .iter()
            .filter(|j| {
                matches!(&j.state, State::Finished(r) if !r.failed.is_empty() || !r.details_lost.is_empty())
            })
            .count();
        if failing > 0 {
            parts.push(if active > 0 {
                t!("jobs-with-problems", count = failing)
            } else {
                t!("jobs-finished-with-problems", count = failing)
            });
        }
        parts.join(" · ")
    }
}

/// The folder the items `sources` were picked in: the first one's.
fn picked_in(sources: &[PathBuf]) -> PathBuf {
    sources
        .first()
        .and_then(|s| s.parent())
        .map(Path::to_path_buf)
        .unwrap_or_default()
}

/// What the status line says after undoing `what`, naming the items left alone.
fn undone(what: &str, report: &Report) -> String {
    let mut message = if report.cancelled {
        t!("note-stopped-undoing", what = what)
    } else {
        t!("note-undid", what = what)
    };
    if !report.left.is_empty() {
        let mut names: Vec<String> = report
            .left
            .iter()
            .take(3)
            .map(|p| {
                p.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        if report.left.len() > 3 {
            names.push("...".into());
        }
        let count = report.left.len();
        let names = names.join(", ");
        message = t!(
            "note-undo-left",
            said = message,
            count = count,
            names = names
        );
    }
    message
}

/// The size and the modification time of an item in a conflict list.
fn describe(facts: &Facts) -> (String, String) {
    let size = if facts.is_dir {
        t!("job-folder")
    } else {
        format_size(facts.size)
    };
    let date = facts.modified.map_or_else(|| "?".into(), format_time);
    (size, date)
}

impl Job {
    /// A queued job; see [`Job::within`].
    fn new(
        how: Transfer,
        sources: Vec<PathBuf>,
        dests: Vec<PathBuf>,
        on_clash: Clash,
        origin: Origin,
        within: PathBuf,
    ) -> Self {
        // An extraction reads the archive file the first source is in, or is.
        let inside = (sources.first())
            .filter(|_| how == Transfer::Extract)
            .and_then(|s| archive::boundary(s));
        let whole = (inside.as_ref()).is_some_and(|(_, inner)| inner.as_os_str().is_empty());
        let from = match &inside {
            Some((file, _)) => Some(file.as_path()),
            None => sources.first().and_then(|s| s.parent()),
        };
        // The folder it puts things in, as `folder_of` gives it: a whole archive's destination
        // can be a drive's root or a mount point, whose parent is on another disk or none.
        let to = (dests.first()).and_then(|d| if whole { Some(d.as_path()) } else { d.parent() });
        let mut disks: Vec<String> = [from, to]
            .into_iter()
            .flatten()
            .flat_map(transfer::disks)
            .collect();
        disks.sort();
        disks.dedup();
        Self {
            how,
            sources,
            dests,
            on_clash,
            for_good: false,
            undo: None,
            says_done: false,
            within,
            whole,
            disks,
            origin,
            progress: Arc::default(),
            state: State::Queued,
            samples: VecDeque::new(),
        }
    }

    /// The job in words for its row: a verb, what it acts on, and the folder
    /// it puts things in; for an undo, the operation it undoes and no folder.
    fn parts(&self) -> (String, String, String) {
        if let Some((_, what)) = &self.undo {
            return (t!("job-undo"), what.clone(), String::new());
        }
        let verb = match self.how {
            Transfer::Copy => t!("job-copy"),
            Transfer::Move => t!("job-move"),
            Transfer::Extract => t!("job-extract"),
            Transfer::Pack => t!("job-pack"),
        };
        let what = match self.sources.as_slice() {
            [one] => one
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            many => t!("job-items", count = many.len()),
        };
        let to = (self.target()).map_or(String::new(), |d| d.display().to_string());
        (verb, what, to)
    }

    /// Where the job puts things, as its row names it: the archive a pack
    /// makes, else the folder [`Job::folder_of`] gives for its first
    /// destination.
    fn target(&self) -> Option<&Path> {
        let dest = self.dests.first()?;
        match self.how {
            Transfer::Pack => Some(dest),
            _ => self.folder_of(dest),
        }
    }

    /// The folder `dest`, one of the job's destinations, puts things in: the
    /// destination itself for an archive extracted whole, else the folder
    /// it's in.
    fn folder_of<'a>(&self, dest: &'a Path) -> Option<&'a Path> {
        if self.whole {
            Some(dest)
        } else {
            dest.parent()
        }
    }

    /// The job in words with `status` after it, as a screen reader says it:
    /// "copy 3 items to D:\backup: 42%", or for a pack "pack 3 items into
    /// D:\backup\photos.zip: done".
    fn described(&self, status: &str) -> String {
        let (verb, what, to) = self.parts();
        let id = match self.how {
            Transfer::Pack => "job-described-into",
            _ => "job-described",
        };
        match to.as_str() {
            "" => format!("{verb} {what}: {status}"),
            to => t!(id, verb = verb, what = what, to = to, status = status),
        }
    }

    /// What a copy, move, extraction or pack did, as undoing names it: "copy
    /// of a.txt to D:\backup".
    fn done_what(&self) -> String {
        let to = (self.target()).map_or(String::new(), |d| d.display().to_string());
        let id = match (self.how, self.sources.len()) {
            (Transfer::Copy, 1) => "done-copy",
            (Transfer::Copy, _) => "done-copy-many",
            (Transfer::Move, 1) => "done-move",
            (Transfer::Move, _) => "done-move-many",
            (Transfer::Extract, 1) => "done-extract",
            (Transfer::Extract, _) => "done-extract-many",
            (Transfer::Pack, 1) => "done-pack",
            (Transfer::Pack, _) => "done-pack-many",
        };
        let name = self.sources.first().and_then(|s| s.file_name());
        let name = name.unwrap_or_default().to_string_lossy();
        t!(id, name = name, count = self.sources.len(), to = to)
    }

    /// Items it left for the user to decide on, once finished.
    fn conflicts(&self) -> &[Conflict] {
        match &self.state {
            State::Finished(report) => &report.conflicts,
            _ => &[],
        }
    }

    /// Once finished, the items it failed on, then those it copied without
    /// keeping every detail, each with the reason and whether it failed.
    fn failures(&self) -> Vec<(&Path, &str, bool)> {
        let State::Finished(report) = &self.state else {
            return Vec::new();
        };
        let failed = report
            .failed
            .iter()
            .map(|(p, r)| (p.as_path(), r.as_str(), true));
        let lost = report
            .details_lost
            .iter()
            .map(|(p, r)| (p.as_path(), r.as_str(), false));
        failed.chain(lost).collect()
    }

    /// How much is done, from 0 to 1, and what the job is doing in words.
    fn status(&self) -> (f32, String) {
        let (done, total) = (
            self.progress.done.load(Relaxed),
            self.progress.total.load(Relaxed),
        );
        let fraction = if total == 0 {
            0.
        } else {
            done as f32 / total as f32
        };
        let paused = self.progress.paused.load(Relaxed);
        let status = match &self.state {
            State::Finished(report) => format!("! {report}"),
            State::Queued if paused => t!("job-paused"),
            State::Queued => t!("job-waiting"),
            State::Running if self.progress.cancelled.load(Relaxed) => t!("job-cancelling"),
            State::Running => {
                let percent = (fraction * 100.) as u32;
                let speed = self.speed();
                if paused {
                    t!("job-paused-at", percent = percent)
                } else if speed > 0. {
                    let left = total.saturating_sub(done) as f64 / speed;
                    t!(
                        "job-progress",
                        percent = percent,
                        speed = format_size(speed as u64),
                        left = clock(left)
                    )
                } else {
                    format!("{percent}%")
                }
            }
        };
        let fraction = if matches!(self.state, State::Finished(_)) {
            1.
        } else {
            fraction
        };
        (fraction, status)
    }

    /// Bytes per second over the recent readings; 0 until there are two.
    fn speed(&self) -> f64 {
        let (Some(first), Some(last)) = (self.samples.front(), self.samples.back()) else {
            return 0.;
        };
        let seconds = last.0.duration_since(first.0).as_secs_f64();
        if seconds == 0. {
            0.
        } else {
            last.1.saturating_sub(first.1) as f64 / seconds
        }
    }
}

/// `seconds` as `m:ss`, or `h:mm:ss` from an hour up.
fn clock(seconds: f64) -> String {
    let s = seconds.round() as u64;
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

impl Focusable for Jobs {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Jobs {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tones = ink::tones(cx);
        let focused = self.focus.is_focused(window);
        let rows: Vec<_> = self
            .list
            .iter()
            .enumerate()
            .map(|(ix, job)| self.render_row(ix, job, focused, cx))
            .collect();
        let conflicts = self
            .list
            .get(self.selected)
            .is_some_and(|job| !job.conflicts().is_empty());
        let theme = cx.theme();
        let jobs_key = self.key_cap(&ToggleJobs, window, cx).map(|(_, cap)| cap);
        let left = match self.quit {
            Quit::Asking => div()
                .id("quit-prompt")
                .track_focus(&self.quit_focus)
                .key_context(QUIT)
                .on_action(cx.listener(Self::confirm_quit))
                .on_action(cx.listener(Self::stay_open))
                .text_color(theme.danger)
                .child(t!("jobs-quit", count = self.active()))
                .test_support()
                .into_any_element(),
            _ if self.list.is_empty() => Empty.into_any_element(),
            Quit::Closing(_) => div()
                .id("jobs-strip")
                .child(t!("jobs-closing"))
                .test_support()
                .into_any_element(),
            Quit::No => h_flex()
                .id("jobs-strip")
                .gap_3()
                .child(self.summary())
                .children(self.fraction().map(|fraction| {
                    div()
                        .w(ink::scaled(140.))
                        .h(ink::scaled(2.))
                        .bg(rgb(tones.cursor))
                        .child(div().h_full().bg(theme.blue).w(relative(fraction)))
                }))
                .children(jobs_key)
                .test_support()
                .into_any_element(),
        };
        let words = (self.panes.iter())
            .filter_map(WeakEntity::upgrade)
            .find_map(|pane| Pane::footer_words(&pane, window, cx));
        let hints: Vec<_> = HINTS
            .iter()
            .enumerate()
            .filter_map(|(ix, &(word, action))| {
                let (key, cap) = self.key_cap(action, window, cx)?;
                Some((ix, word, key, cap))
            })
            .collect();
        // Each hint is its key cap, a gap and its word, after the footer's gap.
        let scaled = |pixels: f32| ink::scaled_px(pixels, window);
        let font = Font {
            family: theme.mono_font_family.clone(),
            ..window.text_style().font()
        };
        let width = |text: &str| text_width(window, text, font.clone(), theme.mono_font_size);
        let widths: Vec<Pixels> = hints
            .iter()
            .map(|(_, word, key, _)| {
                width(key)
                    + scaled(5. * 2.)
                    + scaled(5.)
                    + width(&t!(word))
                    + window.rem_size() * 0.75
            })
            .collect();
        let notice_width = (self.updates.as_ref())
            .and_then(|updates| update::notice_width(updates, width, window, cx))
            // The left side's `gap_3` before the notice when the vim words or the jobs strip
            // come first; counted with nothing before it too, which only drops a hint sooner.
            .map(|notice| notice + window.rem_size() * 0.75);
        let room = content_width(window) - scaled(20. * 2.) - notice_width.unwrap_or_default();
        let mut first = 0;
        while first < widths.len() && widths[first..].iter().fold(px(0.), |all, &w| all + w) > room
        {
            first += 1;
        }
        let hints = hints.into_iter().skip(first).map(|(ix, word, key, cap)| {
            let word = t!(word);
            h_flex()
                .id(("hint", ix))
                .aria_label(format!("{word} {key}"))
                .gap(ink::scaled(5.))
                .child(cap)
                .child(word)
                .test_support()
        });
        let footer = h_flex()
            .id("jobs-footer")
            .test_support()
            .flex_none()
            .h(ink::scaled(30.))
            .px(ink::scaled(20.))
            .gap_3()
            .font_family(theme.mono_font_family.clone())
            .text_size(theme.mono_font_size)
            .text_color(theme.muted_foreground)
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .gap_3()
                    .children(words)
                    .child(left)
                    .children(
                        (self.updates.as_ref()).and_then(|updates| update::notice(updates, cx)),
                    ),
            )
            .children(hints)
            // No role, so no accessibility node of its own: the region inside is the one a
            // screen reader meets.
            .child(
                div()
                    .id("job-said")
                    .absolute()
                    .size_0()
                    .overflow_hidden()
                    .aria_label(self.said.1.clone())
                    .test_support()
                    .child(LiveRegion::new(("said", self.said.0), self.said.1.clone())),
            );
        v_flex()
            .when(self.open, |this| {
                // As wide as the panes above it.
                this.child(
                    div().px(crate::layout::margin(window)).child(
                        v_flex()
                            .id("jobs-drawer")
                            .track_focus(&self.focus)
                            .key_context(CONTEXT)
                            .on_action(cx.listener(Self::close))
                            .on_action(cx.listener(Self::previous))
                            .on_action(cx.listener(Self::next))
                            .on_action(cx.listener(Self::pause))
                            .on_action(cx.listener(Self::cancel))
                            .on_action(cx.listener(|this, _: &Overwrite, _, cx| {
                                this.resolve(Clash::Overwrite, false, cx)
                            }))
                            .on_action(cx.listener(|this, _: &OverwriteOlder, _, cx| {
                                this.resolve(Clash::OverwriteOlder, false, cx)
                            }))
                            .on_action(cx.listener(|this, _: &KeepBoth, _, cx| {
                                this.resolve(Clash::KeepBoth, false, cx)
                            }))
                            .on_action(cx.listener(|this, _: &Skip, _, cx| {
                                this.resolve(Clash::Skip, false, cx)
                            }))
                            .on_action(cx.listener(|this, _: &OverwriteAll, _, cx| {
                                this.resolve(Clash::Overwrite, true, cx)
                            }))
                            .on_action(cx.listener(|this, _: &OverwriteOlderAll, _, cx| {
                                this.resolve(Clash::OverwriteOlder, true, cx)
                            }))
                            .on_action(cx.listener(|this, _: &KeepBothAll, _, cx| {
                                this.resolve(Clash::KeepBoth, true, cx)
                            }))
                            .on_action(cx.listener(|this, _: &SkipAll, _, cx| {
                                this.resolve(Clash::Skip, true, cx)
                            }))
                            .map(|drawer| ink::framed(drawer, focused, cx))
                            .child(
                                ink::on_top_line()
                                    .child(
                                        ink::legend(cx)
                                            .flex_none()
                                            .text_color(if focused {
                                                theme.blue
                                            } else {
                                                rgb(tones.quiet).into()
                                            })
                                            .child(t!("jobs-title")),
                                    )
                                    .child(div().flex_1())
                                    .children(conflicts.then(|| {
                                        let keys = t!(if keys::vim(cx) {
                                            VIM_CONFLICT_KEYS
                                        } else {
                                            CONFLICT_KEYS
                                        });
                                        ink::legend(cx)
                                            .id("conflict-keys")
                                            .aria_label(keys.clone())
                                            .overflow_hidden()
                                            .child(ink::hints(&keys, cx).flex_nowrap())
                                            .test_support()
                                    })),
                            )
                            .when(rows.is_empty(), |this| {
                                this.child(
                                    div()
                                        .px(ink::scaled(14.))
                                        .py_1()
                                        .text_color(theme.muted_foreground)
                                        .child(t!("jobs-none")),
                                )
                            })
                            .children(rows)
                            .test_support(),
                    ),
                )
            })
            .child(footer)
    }
}
