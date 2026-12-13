//! Noticing when anyone changes a folder: the one a pane shows, so the pane
//! can list it again, or the settings folder, so the settings file can be read
//! again. The OS's change notices do it where they work: `notify` on macOS
//! and Linux, and on Windows spud's own [`spud_core::watch::Watcher`], which
//! lets go of the folder whenever another program needs it or a folder above
//! it. A folder on a network mount, whose OS often hears nothing of changes
//! made from other machines, or one that can't be watched (on Windows, any
//! folder on a share), is instead looked at every second and listed again
//! every few seconds. On Windows, whose notices say nothing when a drive is
//! pulled out, every folder is looked at to see that it's still there.

use std::{
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, RecvTimeoutError},
    time::{Duration, Instant, SystemTime},
};

use futures::channel::mpsc::UnboundedSender;
#[cfg(not(windows))]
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
/// whenever it may have changed; for a place inside an archive, it watches
/// the folder holding the archive file, so a change to the archive is heard.
/// Returns once `dirs` is closed or `changed` has no receiver. Meant for a
/// thread of its own: watching can block on a slow or dead drive.
pub fn watch(dirs: Receiver<PathBuf>, changed: UnboundedSender<()>) {
    #[cfg(not(windows))]
    let mut watcher = {
        let notices = changed.clone();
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
    #[cfg(windows)]
    let mut watcher: Option<spud_core::watch::Watcher> = None;
    let mut shown: Option<PathBuf> = None;
    let mut recheck = false;
    // The shown folder's modified time when last sent for, `None` while it's gone.
    let mut stamp = None;
    let mut sent = Instant::now();
    loop {
        let next = if recheck || cfg!(windows) {
            dirs.recv_timeout(GLANCE)
        } else {
            dirs.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        let dir = match next {
            Ok(dir) => {
                let dir = dirs.try_iter().last().unwrap_or(dir);
                spud_core::archive::boundary(&dir)
                    .and_then(|(file, _)| file.parent().map(Path::to_path_buf))
                    .unwrap_or(dir)
            }
            Err(RecvTimeoutError::Timeout) => {
                let now = shown.as_deref().and_then(modified);
                let look = if recheck {
                    now != stamp || sent.elapsed() >= RECHECK
                } else {
                    now.is_some() != stamp.is_some()
                };
                if look {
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
        #[cfg(not(windows))]
        let watched = {
            if let (Some(watcher), Some(old)) = (&mut watcher, &shown) {
                watcher.unwatch(old).ok();
            }
            watcher
                .as_mut()
                .is_some_and(|w| w.watch(&dir, RecursiveMode::NonRecursive).is_ok())
        };
        #[cfg(windows)]
        let watched = {
            drop(watcher.take());
            let notices = changed.clone();
            watcher = spud_core::watch::Watcher::new(&dir, move || {
                notices.unbounded_send(()).ok();
            })
            .ok();
            watcher.is_some()
        };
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
