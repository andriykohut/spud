//! The drive picker. Ctrl+Shift+D (⌘⇧D, and Finder's ⌘⇧C on a Mac) opens a
//! list of the OS's volumes where the command palette opens, for the pane
//! that had the focus. It lists them again every second while it's open, so
//! a stick plugged in or pulled shows at once, and asks each volume's
//! details (label, file system, space) on its own, so a share that doesn't
//! answer holds up only its own row. Picking one takes that pane to the
//! volume's root or opens it in a new tab.

use std::{cmp::Reverse, collections::HashMap, path::PathBuf, time::Duration};

use gpui_kit::{
    component::{
        ActiveTheme as _, IndexPath,
        command::{Command, CommandItem, CommandState},
        h_flex,
    },
    *,
};
use spud_core::{
    drives::{Details, Kind, Volume},
    format_size,
    settings::{TABS, short_path},
};

use crate::{palette, pane::Pane, settings::Store, theme as ink, workspace::Workspace};

actions!(drives, [GoInNewTab]);

pub(crate) const CONTEXT: &str = "DrivePicker";
/// How long an open picker waits between listings.
const RELIST: Duration = Duration::from_secs(1);

/// An open picker.
pub struct Picker {
    state: Entity<CommandState>,
    /// The pane it acts on, and which one that is: "left" or "right".
    pub pane: Entity<Pane>,
    side: &'static str,
    query: String,
    /// The volumes as last listed.
    volumes: Vec<Volume>,
    /// The details that have arrived, by root.
    details: HashMap<PathBuf, Details>,
    /// The volumes as last drawn, so a picked row maps back to its volume.
    shown: Vec<Volume>,
    /// The cursor's volume and row when the list last changed; the next
    /// frame puts the cursor back on that volume, or on that row if it went.
    hold: Option<(PathBuf, usize)>,
    _focus_out: Subscription,
    _listing: Task<()>,
    /// The reads of the listed volumes' details, by root.
    _asking: HashMap<PathBuf, Task<()>>,
}

impl Picker {
    /// Opens a picker, focused, that acts on `pane`, the `side` one; it
    /// closes itself when focus moves elsewhere, such as on a click.
    pub fn open(
        pane: Entity<Pane>,
        side: &'static str,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Self {
        let state = cx.new(|cx| CommandState::new(window, cx));
        let field = state.focus_handle(cx);
        field.focus(window, cx);
        let focus_out = Workspace::close_on_focus_out(&field, Workspace::close_drives, window, cx);
        let listing = cx.spawn_in(window, async move |this, cx| {
            loop {
                let Ok(listing) = this.update(cx, |_, cx| source::list(cx)) else {
                    return;
                };
                let volumes = listing.await;
                let listed = this.update(cx, |this, cx| {
                    if let Some(picker) = &mut this.drives {
                        picker.listed(volumes, cx);
                    }
                });
                if listed.is_err() {
                    return;
                }
                cx.background_executor().timer(RELIST).await;
            }
        });
        Self {
            state,
            pane,
            side,
            query: String::new(),
            volumes: Vec::new(),
            details: HashMap::new(),
            shown: Vec::new(),
            hold: None,
            _focus_out: focus_out,
            _listing: listing,
            _asking: HashMap::new(),
        }
    }

    /// Takes in a new listing: asks for the details of volumes new to it,
    /// and again of drives that were empty, forgets those of volumes gone
    /// from it, and keeps the cursor's volume.
    fn listed(&mut self, volumes: Vec<Volume>, cx: &mut Context<Workspace>) {
        // An empty drive answers at once, so a disc or card put in shows by the next listing.
        let empty: Vec<PathBuf> = (self.details.iter())
            .filter(|(_, details)| **details == Details::NoMedia)
            .map(|(root, _)| root.clone())
            .collect();
        for root in &empty {
            self._asking.remove(root);
        }
        if volumes == self.volumes && empty.is_empty() {
            return;
        }
        if let Some(row) = self.state.read(cx).selected_index().map(|ix| ix.row)
            && let Some(volume) = self.shown.get(row)
        {
            self.hold = Some((volume.root.clone(), row));
        }
        let listed = |root: &PathBuf| volumes.iter().any(|v| &v.root == root);
        self.details.retain(|root, _| listed(root));
        self._asking.retain(|root, _| listed(root));
        // An offline drive isn't asked: it would only wait out the network.
        for volume in volumes.iter().filter(|v| !v.offline) {
            if self._asking.contains_key(&volume.root) {
                continue;
            }
            let asked = source::details(volume, cx);
            let root = volume.root.clone();
            let task = cx.spawn(async move |this, cx| {
                let details = asked.await;
                this.update(cx, |this, cx| {
                    if let Some(picker) = &mut this.drives {
                        picker.details.insert(root, details);
                        cx.notify();
                    }
                })
                .ok();
            });
            self._asking.insert(volume.root.clone(), task);
        }
        self.volumes = volumes;
        cx.notify();
    }

    /// The volume in `row`, or in the highlighted row with `None`, and its
    /// details if they've arrived.
    pub fn picked(&self, row: Option<usize>, cx: &App) -> Option<(Volume, Option<Details>)> {
        let row = row.or_else(|| Some(self.state.read(cx).selected_index()?.row))?;
        let volume = self.shown.get(row)?.clone();
        let details = self.details.get(&volume.root).cloned();
        Some((volume, details))
    }

    /// The picker, listing the volumes matching what's typed, best first,
    /// with a line under them naming its keys.
    pub fn render(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> impl IntoElement + use<> {
        self.shown = ranked(&self.volumes, &self.details, &self.query);
        if let Some((root, row)) = self.hold.take() {
            let last = self.shown.len().saturating_sub(1);
            let want = self
                .shown
                .iter()
                .position(|v| v.root == root)
                .unwrap_or(row.min(last));
            let state = self.state.clone();
            // The new rows reach the list as this frame draws; the cursor follows after.
            window.defer(cx, move |window, cx| {
                state.update(cx, |state, cx| {
                    state.set_selected_index(Some(IndexPath::new(want)), window, cx);
                });
            });
        }
        let items = self.shown.iter().enumerate().map(|(i, volume)| {
            let row = row(volume, self.details.get(&volume.root));
            CommandItem::new()
                .label(row.title.clone())
                .child(move |_, _| row.element(i))
        });
        let hint = if cfg!(target_os = "macos") {
            ["⏎ go", "⌘⏎ new tab"]
        } else {
            ["Enter go", "Ctrl+Enter new tab"]
        };
        let hint = if Store::get(cx).switch(&TABS) {
            hint.join(" · ")
        } else {
            hint[0].to_string()
        };
        let this = cx.entity().downgrade();
        let (on_query, on_confirm, on_cancel, on_new_tab) =
            (this.clone(), this.clone(), this.clone(), this);
        let origin = self.pane.focus_handle(cx);
        let placeholder = format!("Go to a drive in the {} pane", self.side);
        let theme = cx.theme();
        div()
            .absolute()
            .top(ink::scaled(48.))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .child(
                div()
                    .id("drive-picker")
                    .aria_label(placeholder.clone())
                    .key_context(CONTEXT)
                    .on_action(move |_: &GoInNewTab, window, cx| {
                        on_new_tab
                            .update(cx, |this, cx| this.go_to_drive(None, true, window, cx))
                            .ok();
                    })
                    .occlude()
                    .w(ink::scaled(640.))
                    .bg(theme.popover)
                    .shadow_lg()
                    .child(
                        Command::new(&self.state)
                            .filterable(false)
                            .placeholder(placeholder)
                            .items(items)
                            .on_query(move |query, _, cx| {
                                let query = query.to_string();
                                on_query
                                    .update(cx, |this, cx| {
                                        if let Some(picker) = &mut this.drives {
                                            picker.query = query;
                                            cx.notify();
                                        }
                                    })
                                    .ok();
                            })
                            .on_confirm(move |picked, window, cx| {
                                on_confirm
                                    .update(cx, |this, cx| {
                                        this.go_to_drive(Some(picked.row), false, window, cx)
                                    })
                                    .ok();
                            })
                            .on_cancel(move |window, cx| {
                                origin.focus(window, cx);
                                let this = on_cancel.clone();
                                // The picker is mid-update here; it goes once that's over.
                                window.defer(cx, move |_, cx| {
                                    this.update(cx, |this, cx| this.close_drives(cx)).ok();
                                });
                            }),
                    )
                    .child(
                        div()
                            .id("drive-keys")
                            .aria_label(hint.clone())
                            .px(ink::scaled(12.))
                            .py(ink::scaled(4.))
                            .text_color(rgb(ink::FAINT))
                            .child(hint)
                            .test_support(),
                    )
                    .test_support(),
            )
    }
}

/// The volumes matching `query` by title or folder, best match first; a
/// match on the title goes before an equally good one on the folder, and
/// equal matches stay in their order.
fn ranked(volumes: &[Volume], details: &HashMap<PathBuf, Details>, query: &str) -> Vec<Volume> {
    let mut ranked: Vec<(i32, bool, &Volume)> = volumes
        .iter()
        .filter_map(|volume| {
            let row = row(volume, details.get(&volume.root));
            let title = palette::score(query, &row.title);
            let place = palette::score(query, &row.place);
            let best = title.max(place)?;
            Some((best, title != Some(best), volume))
        })
        .collect();
    ranked.sort_by_key(|&(score, on_place, _)| (Reverse(score), on_place));
    ranked.into_iter().map(|(_, _, v)| v.clone()).collect()
}

/// One picker row's parts as drawn; any of them may be empty.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Row {
    /// `E: KINGSTON` for a drive letter, else the volume's name.
    pub title: String,
    /// The folder it's mounted at, where the title doesn't already say it.
    pub place: String,
    pub file_system: String,
    pub space: String,
    /// `offline` or `no disc`.
    pub state: &'static str,
    pub tag: &'static str,
}

impl Row {
    /// The row as one line: its non-empty parts, separated by spaces.
    pub fn label(&self) -> String {
        [
            self.title.as_str(),
            &self.place,
            &self.file_system,
            &self.space,
            self.state,
            self.tag,
        ]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
    }

    fn element(&self, ix: usize) -> impl IntoElement + use<> {
        let quiet = |text: &str| {
            (!text.is_empty()).then(|| {
                div()
                    .flex_none()
                    .text_color(rgb(ink::QUIET))
                    .child(text.to_string())
            })
        };
        let faint = |text: &str| {
            (!text.is_empty()).then(|| {
                div()
                    .flex_none()
                    .text_color(rgb(ink::FAINT))
                    .child(text.to_string())
            })
        };
        h_flex()
            .id(("drive", ix))
            .aria_label(self.label())
            .w_full()
            .gap(ink::scaled(12.))
            .child(div().flex_none().child(self.title.clone()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(rgb(ink::QUIET))
                    .child(self.place.clone()),
            )
            .children(quiet(&self.file_system))
            .children(quiet(&self.space))
            .children(faint(self.state))
            .children(faint(self.tag))
            .test_support()
    }
}

/// How the picker shows `volume`, with its `details` if they've arrived.
pub(crate) fn row(volume: &Volume, details: Option<&Details>) -> Row {
    let (label, file_system, space) = match details {
        Some(Details::Ready {
            label,
            file_system,
            space,
        }) => (label.as_deref(), file_system.as_deref(), *space),
        _ => (None, None, None),
    };
    let named = if volume.name.is_empty() {
        label.unwrap_or_default()
    } else {
        &volume.name
    };
    let title = match volume.letter {
        Some(letter) if named.is_empty() => format!("{letter}:"),
        Some(letter) => format!("{letter}: {named}"),
        None => named.to_string(),
    };
    let place = match volume.letter {
        Some(_) => String::new(),
        None => Some(short_path(&volume.root))
            .filter(|place| *place != title)
            .unwrap_or_default(),
    };
    let silent = volume.kind == Kind::Network && details == Some(&Details::Unreachable);
    let state = if volume.offline || silent {
        "offline"
    } else if details == Some(&Details::NoMedia) {
        "no disc"
    } else {
        ""
    };
    Row {
        title,
        place,
        file_system: file_system
            .or(volume.file_system.as_deref())
            .unwrap_or_default()
            .to_string(),
        space: space.map_or_else(String::new, |s| {
            format!("{} free of {}", format_size(s.free), format_size(s.total))
        }),
        state,
        tag: volume.kind.tag(),
    }
}

/// The OS behind the picker, off the UI thread.
#[cfg(not(test))]
pub mod source {
    use gpui_kit::{App, Task};
    use spud_core::drives::{self, Details, Volume};

    /// The volumes the OS has now.
    pub fn list(cx: &App) -> Task<Vec<Volume>> {
        cx.background_executor().spawn(async { drives::list() })
    }

    /// The details of `volume`, however long the OS takes to give them.
    pub fn details(volume: &Volume, cx: &App) -> Task<Details> {
        let volume = volume.clone();
        let (sender, receiver) = futures::channel::oneshot::channel();
        // Its own thread: a read of a hard-mounted share that's gone never returns, and
        // dropping the task can't stop it, so it mustn't hold one of GPUI's shared threads.
        std::thread::spawn(move || sender.send(drives::details(&volume)));
        cx.background_executor()
            .spawn(async move { receiver.await.unwrap_or(Details::Unreachable) })
    }
}

/// A per-thread stand-in for the OS, whose volumes a test sets, since tests
/// can't plug in sticks.
#[cfg(test)]
pub mod source {
    use futures::channel::oneshot;
    use gpui_kit::{App, Task};
    use spud_core::drives::{Details, Volume};
    use std::{
        cell::RefCell,
        collections::HashMap,
        path::{Path, PathBuf},
    };

    thread_local! {
        static VOLUMES: RefCell<Vec<Volume>> = RefCell::default();
        static DETAILS: RefCell<HashMap<PathBuf, Details>> = RefCell::default();
        /// Roots whose details wait for [`set_details`], with the read waiting, if any.
        static HELD: RefCell<HashMap<PathBuf, Option<oneshot::Sender<Details>>>> = RefCell::default();
    }

    /// The volumes [`set_volumes`] last gave.
    pub fn list(_: &App) -> Task<Vec<Volume>> {
        Task::ready(VOLUMES.with_borrow(Clone::clone))
    }

    /// The details [`set_details`] gave `volume`, empty ones if none; for a
    /// [`hold`]ed volume, only once they're given.
    pub fn details(volume: &Volume, cx: &App) -> Task<Details> {
        let held = HELD.with_borrow(|held| held.contains_key(&volume.root));
        if held {
            let (sender, receiver) = oneshot::channel();
            HELD.with_borrow_mut(|held| held.insert(volume.root.clone(), Some(sender)));
            return cx
                .background_executor()
                .spawn(async move { receiver.await.unwrap_or(Details::Unreachable) });
        }
        let given = DETAILS.with_borrow(|details| details.get(&volume.root).cloned());
        Task::ready(given.unwrap_or(Details::Ready {
            label: None,
            file_system: None,
            space: None,
        }))
    }

    /// Makes the volumes the OS has `volumes`.
    pub fn set_volumes(volumes: Vec<Volume>) {
        VOLUMES.set(volumes);
    }

    /// Gives the volume at `root` `details`, handing them to a read that's
    /// waiting for them.
    pub fn set_details(root: &Path, details: Details) {
        DETAILS.with_borrow_mut(|given| given.insert(root.to_path_buf(), details.clone()));
        if let Some(Some(waiting)) = HELD.with_borrow_mut(|held| held.remove(root)) {
            let _ = waiting.send(details);
        }
    }

    /// Makes reads of the details of the volume at `root` wait until
    /// [`set_details`] gives them, as a share that's slow to answer does.
    pub fn hold(root: &Path) {
        HELD.with_borrow_mut(|held| held.insert(root.to_path_buf(), None));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // `gpui_kit::*` brings GPUI's `test` macro into scope; plain tests need the built-in one.
    use ::core::prelude::v1::test;
    use spud_core::drives::{Kind, Space};

    fn volume(root: &str, letter: Option<char>, name: &str, kind: Kind) -> Volume {
        Volume {
            root: root.into(),
            letter,
            name: name.into(),
            kind,
            file_system: None,
            offline: false,
        }
    }

    fn ready(label: Option<&str>, file_system: &str, space: Option<Space>) -> Details {
        Details::Ready {
            label: label.map(Into::into),
            file_system: Some(file_system.into()),
            space,
        }
    }

    const SPACE: Option<Space> = Some(Space {
        free: 1536,
        total: 4096,
    });

    #[test]
    fn a_drive_letter_row_reads_letter_label_space_and_tag() {
        let stick = volume(r"E:\", Some('E'), "", Kind::External);
        let details = ready(Some("KINGSTON"), "exFAT", SPACE);
        assert_eq!(
            row(&stick, Some(&details)).label(),
            "E: KINGSTON exFAT 1.5k free of 4.0k ext"
        );
        let share = volume(r"Y:\", Some('Y'), "nas/media", Kind::Network);
        let labelled = ready(Some("media"), "NTFS", None);
        assert_eq!(
            row(&share, Some(&labelled)).label(),
            "Y: nas/media NTFS net"
        );
        assert_eq!(row(&stick, None).label(), "E: ext");
    }

    #[test]
    fn a_mounted_folder_row_reads_name_then_folder() {
        let stick = volume("/Volumes/KINGSTON", None, "KINGSTON", Kind::External);
        assert_eq!(
            row(&stick, Some(&ready(None, "exfat", SPACE))).label(),
            "KINGSTON /Volumes/KINGSTON exfat 1.5k free of 4.0k ext"
        );
        let mut mac = volume("/", None, "Macintosh HD", Kind::Internal);
        mac.file_system = Some("apfs".into());
        assert_eq!(row(&mac, None).label(), "Macintosh HD / apfs");
        let linux = volume("/", None, "/", Kind::Internal);
        assert_eq!(row(&linux, None).label(), "/");
    }

    #[test]
    fn typing_finds_a_drive_by_its_folder_too() {
        let disk = volume("/", None, "/", Kind::Internal);
        let nas = volume("/mnt/media", None, "nas", Kind::Network);
        assert_eq!(
            ranked(&[disk, nas.clone()], &HashMap::new(), "media"),
            [nas]
        );
    }

    #[test]
    fn rows_say_offline_and_no_disc() {
        let mut gone = volume(r"Z:\", Some('Z'), "nas/backup", Kind::Network);
        gone.offline = true;
        assert_eq!(row(&gone, None).label(), "Z: nas/backup offline net");
        let silent = volume("/mnt/nas", None, "nas", Kind::Network);
        assert_eq!(
            row(&silent, Some(&Details::Unreachable)).label(),
            "nas /mnt/nas offline net"
        );
        let dvd = volume(r"F:\", Some('F'), "", Kind::Disc);
        assert_eq!(
            row(&dvd, Some(&Details::NoMedia)).label(),
            "F: no disc disc"
        );
        let disk = volume(r"D:\", Some('D'), "", Kind::Internal);
        assert_eq!(row(&disk, Some(&Details::Unreachable)).label(), "D:");
    }
}
