//! Copies and moves running in the background. Jobs on different disks run at
//! once; jobs sharing a disk wait their turn. A strip at the bottom of the
//! window sums them up while any are left, and Ctrl+J opens a drawer above it
//! with one row per job to pause or cancel it.

use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{Arc, atomic::Ordering::Relaxed},
    time::{Duration, Instant},
};

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    component::{ActiveTheme as _, h_flex, v_flex},
    *,
};
use spud_core::{
    format_size,
    transfer::{self, Progress, Report, Transfer},
};

use crate::pane::Pane;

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
        StayOpen
    ]
);

const CONTEXT: &str = "Jobs";
const QUIT: &str = "QuitPrompt";
/// How often running jobs' progress is read for the strip and the drawer.
const TICK: Duration = Duration::from_millis(250);
/// Readings kept for the speed, so it averages over the last three seconds.
const SAMPLES: usize = 12;

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-j", ToggleJobs, Some(crate::workspace::CONTEXT)),
        KeyBinding::new("up", PreviousJob, Some(CONTEXT)),
        KeyBinding::new("down", NextJob, Some(CONTEXT)),
        KeyBinding::new("space", PauseJob, Some(CONTEXT)),
        KeyBinding::new("delete", CancelJob, Some(CONTEXT)),
        KeyBinding::new("escape", CloseJobs, Some(CONTEXT)),
        KeyBinding::new("enter", ConfirmQuit, Some(QUIT)),
        KeyBinding::new("escape", StayOpen, Some(QUIT)),
        KeyBinding::new("tab", NoAction, Some(QUIT)),
    ]);
}

/// A job ended. `finished` are the sources from `origin`'s folder that made
/// it; `changed` are the folders that gained or lost items.
pub struct JobDone {
    pub origin: WeakEntity<Pane>,
    pub finished: Vec<PathBuf>,
    pub changed: Vec<PathBuf>,
}

struct Job {
    how: Transfer,
    sources: Vec<PathBuf>,
    dests: Vec<PathBuf>,
    disks: Vec<String>,
    origin: WeakEntity<Pane>,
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
    focus: FocusHandle,
    /// Where focus goes back to when the drawer or the quit question closes.
    came_from: Option<FocusHandle>,
    quit: Quit,
    quit_focus: FocusHandle,
    ticking: bool,
}

impl EventEmitter<JobDone> for Jobs {}

impl Jobs {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            list: Vec::new(),
            open: false,
            selected: 0,
            focus: cx.focus_handle(),
            came_from: None,
            quit: Quit::No,
            quit_focus: cx.focus_handle(),
            ticking: false,
        }
    }

    /// Queues copying or moving `sources` to `dests` for `origin`, starting
    /// it right away unless a job using one of the same disks is ahead of it.
    pub fn add(
        &mut self,
        how: Transfer,
        sources: Vec<PathBuf>,
        dests: Vec<PathBuf>,
        origin: WeakEntity<Pane>,
        cx: &mut Context<Self>,
    ) {
        let folders = [sources.first(), dests.first()];
        let mut disks: Vec<String> = folders
            .into_iter()
            .flatten()
            .filter_map(|p| p.parent())
            .flat_map(transfer::disks)
            .collect();
        disks.sort();
        disks.dedup();
        self.list.push(Job {
            how,
            sources,
            dests,
            disks,
            origin,
            progress: Arc::default(),
            state: State::Queued,
            samples: VecDeque::new(),
        });
        self.schedule(cx);
        cx.notify();
    }

    fn active(&self) -> usize {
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
        let progress = job.progress.clone();
        let running = cx
            .background_executor()
            .spawn(async move { transfer::run(&sources, &dests, how, &progress) });
        let progress = job.progress.clone();
        cx.spawn(async move |this, cx| {
            let report = running.await;
            this.update(cx, |this, cx| this.finish(&progress, report, cx))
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

    fn finish(&mut self, progress: &Arc<Progress>, report: Report, cx: &mut Context<Self>) {
        let Some(ix) = self
            .list
            .iter()
            .position(|j| Arc::ptr_eq(&j.progress, progress))
        else {
            return;
        };
        let job = &self.list[ix];
        let moved_from = job.sources.iter().filter(|_| job.how == Transfer::Move);
        let mut changed: Vec<PathBuf> = job
            .dests
            .iter()
            .chain(moved_from)
            .filter_map(|p| p.parent().map(Path::to_path_buf))
            .collect();
        changed.sort();
        changed.dedup();
        cx.emit(JobDone {
            origin: job.origin.clone(),
            finished: report.finished.clone(),
            changed,
        });
        if report.has_problems() {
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

    fn remove(&mut self, ix: usize) {
        self.list.remove(ix);
        self.selected = self.selected.min(self.list.len().saturating_sub(1));
    }

    /// Opens the drawer and focuses it, or closes it and puts focus back.
    pub fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.open {
            self.close(&CloseJobs, window, cx);
        } else {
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

    fn previous(&mut self, _: &PreviousJob, _: &mut Window, cx: &mut Context<Self>) {
        self.selected = self.selected.saturating_sub(1);
        cx.notify();
    }

    fn next(&mut self, _: &NextJob, _: &mut Window, cx: &mut Context<Self>) {
        self.selected = (self.selected + 1).min(self.list.len().saturating_sub(1));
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
        let theme = cx.theme();
        let (fraction, status) = job.status();
        let verb = match job.how {
            Transfer::Copy => "Copy",
            Transfer::Move => "Move",
        };
        let what = match job.sources.as_slice() {
            [one] => one
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            many => format!("{} items", many.len()),
        };
        let to = job
            .dests
            .first()
            .and_then(|d| d.parent())
            .map_or(String::new(), |d| d.display().to_string());
        let finished = matches!(job.state, State::Finished(_));
        let fill = if finished || job.progress.paused.load(Relaxed) {
            theme.warning
        } else {
            theme.primary
        };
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
        h_flex()
            .id(("job", ix))
            .aria_label(format!("{verb} {what} to {to}: {status}"))
            .px_3()
            .py_1()
            .gap_3()
            .text_sm()
            .when(focused && ix == self.selected, |row| row.bg(theme.accent))
            .child(
                div()
                    .w(px(36.))
                    .text_color(theme.muted_foreground)
                    .child(verb.to_lowercase()),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .whitespace_nowrap()
                    .child(
                        div()
                            .max_w(px(260.))
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(what),
                    )
                    .child("→")
                    // The end of a path names the folder, so a long one loses its start.
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis_start()
                            .child(to),
                    ),
            )
            .child(
                div()
                    .w(px(120.))
                    .h(px(4.))
                    .rounded_full()
                    .bg(theme.muted)
                    .child(div().h_full().rounded_full().bg(fill).w(relative(fraction))),
            )
            .child(
                div()
                    .w(px(240.))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_color(if finished {
                        theme.warning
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
            .test_support()
    }

    /// The one-line summary at the bottom of the window.
    fn summary(&self) -> String {
        let active = self.active();
        let problems = self.list.len() - active;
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
            let jobs = if active == 1 { "job" } else { "jobs" };
            parts.push(format!("⇅ {active} {jobs}"));
            if let Some(percent) = (done * 100).checked_div(total) {
                parts.push(format!("{percent}%"));
            }
            if speed > 0. {
                parts.push(format!("{}/s", format_size(speed as u64)));
                let left = (total.saturating_sub(done)) as f64 / speed;
                parts.push(format!("{} left", clock(left)));
            }
        }
        if problems > 0 {
            let with = if active > 0 {
                "with problems"
            } else {
                "finished with problems"
            };
            parts.push(format!("⚠ {problems} {with}"));
        }
        parts.join(" · ")
    }
}

impl Job {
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
            State::Finished(report) => format!("⚠ {report}"),
            State::Queued if paused => "paused".into(),
            State::Queued => "waiting for the disk".into(),
            State::Running if self.progress.cancelled.load(Relaxed) => "cancelling...".into(),
            State::Running => {
                let percent = (fraction * 100.) as u32;
                let speed = self.speed();
                if paused {
                    format!("paused · {percent}%")
                } else if speed > 0. {
                    let left = total.saturating_sub(done) as f64 / speed;
                    format!(
                        "{percent}% · {}/s · {}",
                        format_size(speed as u64),
                        clock(left)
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

impl Render for Jobs {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus.is_focused(window);
        let rows: Vec<_> = self
            .list
            .iter()
            .enumerate()
            .map(|(ix, job)| self.render_row(ix, job, focused, cx))
            .collect();
        let theme = cx.theme();
        let strip = match self.quit {
            Quit::Asking => Some(
                div()
                    .id("quit-prompt")
                    .track_focus(&self.quit_focus)
                    .key_context(QUIT)
                    .on_action(cx.listener(Self::confirm_quit))
                    .on_action(cx.listener(Self::stay_open))
                    .px_3()
                    .py_1()
                    .text_sm()
                    .bg(theme.danger.opacity(0.12))
                    .text_color(theme.danger)
                    .child(format!(
                        "{} still running. Quit and cancel them?   Enter quit · Esc stay",
                        match self.active() {
                            1 => "1 job is".to_string(),
                            n => format!("{n} jobs are"),
                        }
                    ))
                    .test_support(),
            ),
            _ if self.list.is_empty() => None,
            Quit::Closing(_) => Some(
                div()
                    .id("jobs-strip")
                    .px_3()
                    .py_1()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child("Cancelling jobs before closing...")
                    .test_support(),
            ),
            Quit::No => Some(
                h_flex()
                    .id("jobs-strip")
                    .px_3()
                    .py_1()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .justify_between()
                    .child(self.summary())
                    .child("Ctrl+J")
                    .test_support(),
            ),
        };
        v_flex()
            .when(self.open || strip.is_some(), |this| {
                this.border_t_1().border_color(theme.border)
            })
            .when(self.open, |this| {
                this.child(
                    v_flex()
                        .id("jobs-drawer")
                        .track_focus(&self.focus)
                        .key_context(CONTEXT)
                        .on_action(cx.listener(Self::close))
                        .on_action(cx.listener(Self::previous))
                        .on_action(cx.listener(Self::next))
                        .on_action(cx.listener(Self::pause))
                        .on_action(cx.listener(Self::cancel))
                        .py_1()
                        .when(rows.is_empty(), |this| {
                            this.child(
                                div()
                                    .px_3()
                                    .py_1()
                                    .text_sm()
                                    .text_color(theme.muted_foreground)
                                    .child("No jobs"),
                            )
                        })
                        .children(rows)
                        .test_support(),
                )
            })
            .children(strip)
    }
}
