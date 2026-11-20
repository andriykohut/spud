//! Noticing when anyone changes the folder a pane shows, so the pane can list
//! it again. The OS's change notices do it where they work. A folder on a
//! network mount, whose OS often hears nothing of changes made from other
//! machines, or one the OS can't watch, is instead looked at every second and
//! listed again every few seconds. Windows always takes that second way: a
//! watch there keeps a handle open on the folder, so Windows refuses to rename,
//! move or bin any folder above it, spud's own operations from the other pane
//! included, and it sends no notice when the folder itself is moved away or an
//! empty one is deleted.

use std::{
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, RecvTimeoutError},
    time::{Duration, Instant, SystemTime},
};

use futures::channel::mpsc::UnboundedSender;
use notify::{
    EventKind, RecursiveMode, Watcher as _,
    event::{AccessKind, AccessMode},
};

/// How often a folder without change notices is listed again, which catches
/// files changing in place.
const RECHECK: Duration = Duration::from_secs(3);

/// How often a folder without change notices has its own modified time looked
/// at. The time moves as soon as an item is added, removed or renamed, so those
/// show before the next listing; the folder going away shows too.
const GLANCE: Duration = Duration::from_secs(1);

/// Watches the folder last received from `dirs` and sends `()` to `changed`
/// whenever it may have changed. Returns once `dirs` is closed or `changed`
/// has no receiver. Meant for a thread of its own: watching can block on a
/// slow or dead drive.
pub fn watch(dirs: Receiver<PathBuf>, changed: UnboundedSender<()>) {
    let notices = changed.clone();
    let mut watcher = if cfg!(windows) {
        None
    } else {
        notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            // Listing the folder opens it, which Linux reports too; acting on
            // that would list the folder again and again.
            let looked_at = event.as_ref().is_ok_and(|e| {
                matches!(e.kind, EventKind::Access(kind) if kind != AccessKind::Close(AccessMode::Write))
            });
            if !looked_at {
                notices.unbounded_send(()).ok();
            }
        })
        .ok()
    };
    let mut shown: Option<PathBuf> = None;
    let mut recheck = false;
    // The shown folder's modified time when last sent for, `None` while it's gone.
    let mut stamp = None;
    let mut sent = Instant::now();
    loop {
        let next = if recheck {
            dirs.recv_timeout(GLANCE)
        } else {
            dirs.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        let dir = match next {
            Ok(dir) => dirs.try_iter().last().unwrap_or(dir),
            Err(RecvTimeoutError::Timeout) => {
                let now = shown.as_deref().and_then(modified);
                if now != stamp || sent.elapsed() >= RECHECK {
                    (stamp, sent) = (now, Instant::now());
                    if changed.unbounded_send(()).is_err() {
                        return;
                    }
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
        (stamp, sent) = (modified(&dir), Instant::now());
        shown = Some(dir);
        // The pane lists the folder while the watch starts, and a change made in
        // between sends no notice; one more listing, from now on, catches it.
        if changed.unbounded_send(()).is_err() {
            return;
        }
    }
}

/// When `dir` was last modified, or `None` when it can't be read, as when it's gone.
fn modified(dir: &Path) -> Option<SystemTime> {
    std::fs::metadata(dir).and_then(|m| m.modified()).ok()
}
