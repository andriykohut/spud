//! Noticing when anyone changes the folder a pane shows, so the pane can list
//! it again. The OS's change notices do it where they work. A folder on a
//! network mount, whose OS often hears nothing of changes made from other
//! machines, or one the OS can't watch, is instead looked at every few seconds.

use std::{
    path::PathBuf,
    sync::mpsc::{Receiver, RecvTimeoutError},
    time::Duration,
};

use futures::channel::mpsc::UnboundedSender;
use notify::{
    EventKind, RecursiveMode, Watcher as _,
    event::{AccessKind, AccessMode},
};

/// How often a folder without change notices is looked at.
const RECHECK: Duration = Duration::from_secs(3);

/// Watches the folder last received from `dirs` and sends `()` to `changed`
/// whenever it may have changed. Returns once `dirs` is closed or `changed`
/// has no receiver. Meant for a thread of its own: watching can block on a
/// slow or dead drive.
pub fn watch(dirs: Receiver<PathBuf>, changed: UnboundedSender<()>) {
    let notices = changed.clone();
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        // Listing the folder opens it, which Linux reports too; acting on
        // that would list the folder again and again.
        let looked_at = event.as_ref().is_ok_and(|e| {
            matches!(e.kind, EventKind::Access(kind) if kind != AccessKind::Close(AccessMode::Write))
        });
        if !looked_at {
            notices.unbounded_send(()).ok();
        }
    })
    .ok();
    let mut shown: Option<PathBuf> = None;
    let mut recheck = false;
    loop {
        let next = if recheck {
            dirs.recv_timeout(RECHECK)
        } else {
            dirs.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        let dir = match next {
            Ok(dir) => dirs.try_iter().last().unwrap_or(dir),
            Err(RecvTimeoutError::Timeout) => {
                if changed.unbounded_send(()).is_err() {
                    return;
                }
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if shown.as_ref() == Some(&dir) {
            continue;
        }
        if let (Some(watcher), Some(old)) = (&mut watcher, &shown) {
            watcher.unwatch(old).ok();
        }
        let watched = watcher
            .as_mut()
            .is_some_and(|w| w.watch(&dir, RecursiveMode::NonRecursive).is_ok());
        recheck = !watched || spud_core::on_network(&dir);
        shown = Some(dir);
        // The pane lists the folder while the watch starts, and a change made in
        // between sends no notice; one more listing, from now on, catches it.
        if changed.unbounded_send(()).is_err() {
            return;
        }
    }
}
