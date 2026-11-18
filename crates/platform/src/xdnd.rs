//! Dragging files out of an X11 window to other apps over XDND, which GPUI
//! doesn't do on X11. The drag runs on an X connection and an invisible
//! window of its own, so all it needs from the toolkit is its window's id.
//! It follows the pointer by polling, as the toolkit's window holds the
//! pointer grab of the press that started the drag, and offers the files as a
//! `text/uri-list` to copy.

use std::{
    error::Error,
    os::unix::ffi::OsStrExt,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

use x11rb::{
    CURRENT_TIME, NONE,
    connection::Connection,
    protocol::{
        Event,
        xproto::{
            Atom, AtomEnum, ClientMessageEvent, ConnectionExt as _, CreateWindowAux, EventMask,
            KeyButMask, PropMode, SELECTION_NOTIFY_EVENT, SelectionNotifyEvent,
            SelectionRequestEvent, Window, WindowClass,
        },
    },
    wrapper::ConnectionExt as _,
};

use crate::DragOutcome;

type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        XdndAware,
        XdndSelection,
        XdndEnter,
        XdndPosition,
        XdndStatus,
        XdndLeave,
        XdndDrop,
        XdndFinished,
        XdndActionCopy,
        TARGETS,
        UriList: b"text/uri-list",
    }
}

/// The XDND version spoken; a target that speaks an older one, from 3 up, gets that.
const VERSION: u32 = 5;
/// How often the drag looks at the pointer.
const TICK: Duration = Duration::from_millis(16);

/// The pointer as a drag sees it: where it is on the root window, and
/// whether the left button is still down.
pub(crate) struct Pointer {
    pub x: i16,
    pub y: i16,
    pub held: bool,
}

/// Drags `paths` out of the X11 window `own` until the left button comes up,
/// and drops them on the window under the pointer if it takes files. Dropping
/// on `own`, on nothing, or on a window that refuses cancels the drag. Blocks
/// for the whole drag, so call it off the UI thread.
pub fn drag_files_out(own: u32, paths: &[PathBuf]) -> Result<DragOutcome> {
    let (conn, screen) = x11rb::connect(None)?;
    let root = conn.setup().roots[screen].root;
    drag(&conn, root, own, paths, |conn| {
        let at = conn.query_pointer(root)?.reply()?;
        let held = u16::from(at.mask) & u16::from(KeyButMask::BUTTON1) != 0;
        Ok(Pointer {
            x: at.root_x,
            y: at.root_y,
            held,
        })
    })
}

/// Runs a drag of `paths` over the windows under `root`, reading the pointer
/// with `pointer` every tick until its button is up; `own` is never a target.
pub(crate) fn drag<C: Connection>(
    conn: &C,
    root: Window,
    own: Window,
    paths: &[PathBuf],
    mut pointer: impl FnMut(&C) -> Result<Pointer>,
) -> Result<DragOutcome> {
    let atoms = Atoms::new(conn)?.reply()?;
    let source = conn.generate_id()?;
    let aux = CreateWindowAux::new();
    conn.create_window(
        0,
        source,
        root,
        -1,
        -1,
        1,
        1,
        0,
        WindowClass::INPUT_ONLY,
        0,
        &aux,
    )?;
    conn.set_selection_owner(source, atoms.XdndSelection, CURRENT_TIME)?;
    let mut drag = Drag {
        conn,
        atoms,
        source,
        uris: uri_list(paths),
        target: None,
        accepted: false,
        waiting: false,
        finished: false,
    };
    let outcome = drag.follow(root, own, &mut pointer);
    conn.destroy_window(source)?;
    conn.flush()?;
    outcome
}

struct Drag<'a, C> {
    conn: &'a C,
    atoms: Atoms,
    /// The invisible window that owns the drag.
    source: Window,
    uris: Vec<u8>,
    /// The window under the pointer that takes drops, with the version spoken to it.
    target: Option<(Window, u32)>,
    /// Whether the target said it would take the drop at the last position.
    accepted: bool,
    /// Whether a position was sent that the target hasn't answered yet.
    waiting: bool,
    /// Whether the target said it is done with the drop.
    finished: bool,
}

impl<C: Connection> Drag<'_, C> {
    fn follow(
        &mut self,
        root: Window,
        own: Window,
        pointer: &mut impl FnMut(&C) -> Result<Pointer>,
    ) -> Result<DragOutcome> {
        loop {
            self.answer()?;
            let at = pointer(self.conn)?;
            let target = find_target(self.conn, &self.atoms, root, own, at.x, at.y)?;
            if target.map(|t| t.0) != self.target.map(|t| t.0) {
                self.leave()?;
                if let Some(target) = target {
                    self.enter(target)?;
                }
            }
            if !at.held {
                return self.drop_here();
            }
            // XDND sends the next position only once the target answered the last one.
            if !self.waiting {
                self.position(at.x, at.y)?;
            }
            self.conn.flush()?;
            thread::sleep(TICK);
        }
    }

    fn send(&self, kind: Atom, data: [u32; 5]) -> Result<()> {
        if let Some((target, _)) = self.target {
            let message = ClientMessageEvent::new(32, target, kind, data);
            self.conn
                .send_event(false, target, EventMask::NO_EVENT, message)?;
        }
        Ok(())
    }

    fn enter(&mut self, target: (Window, u32)) -> Result<()> {
        self.target = Some(target);
        (self.accepted, self.waiting) = (false, false);
        let types = self.atoms.UriList;
        self.send(
            self.atoms.XdndEnter,
            [self.source, target.1 << 24, types, 0, 0],
        )
    }

    fn position(&mut self, x: i16, y: i16) -> Result<()> {
        if self.target.is_none() {
            return Ok(());
        }
        self.waiting = true;
        let at = (u32::from(x as u16) << 16) | u32::from(y as u16);
        let action = self.atoms.XdndActionCopy;
        self.send(
            self.atoms.XdndPosition,
            [self.source, 0, at, CURRENT_TIME, action],
        )
    }

    fn leave(&mut self) -> Result<()> {
        self.send(self.atoms.XdndLeave, [self.source, 0, 0, 0, 0])?;
        self.target = None;
        Ok(())
    }

    /// Ends the drag where the button came up: drops on a target that took
    /// the last position, or else leaves it.
    fn drop_here(&mut self) -> Result<DragOutcome> {
        self.wait_until(|drag| !drag.waiting, Duration::from_millis(500))?;
        if self.target.is_none() || !self.accepted {
            self.leave()?;
            self.conn.flush()?;
            return Ok(DragOutcome::Cancelled);
        }
        self.send(self.atoms.XdndDrop, [self.source, 0, CURRENT_TIME, 0, 0])?;
        // The target asks for the paths, then says it's done; one that never says so
        // still had them offered, so the drop counts.
        self.wait_until(|drag| drag.finished, Duration::from_secs(10))?;
        Ok(DragOutcome::Dropped)
    }

    fn wait_until(&mut self, done: impl Fn(&Self) -> bool, limit: Duration) -> Result<()> {
        self.conn.flush()?;
        let start = Instant::now();
        while !done(self) && start.elapsed() < limit {
            self.answer()?;
            thread::sleep(Duration::from_millis(5));
        }
        Ok(())
    }

    /// Handles what targets sent: answers to positions, the end of a drop,
    /// and requests for the paths.
    fn answer(&mut self) -> Result<()> {
        while let Some(event) = self.conn.poll_for_event()? {
            match event {
                Event::ClientMessage(message)
                    if Some(message.data.as_data32()[0]) == self.target.map(|t| t.0) =>
                {
                    if message.type_ == self.atoms.XdndStatus {
                        self.accepted = message.data.as_data32()[1] & 1 != 0;
                        self.waiting = false;
                    } else if message.type_ == self.atoms.XdndFinished {
                        self.finished = true;
                    }
                }
                Event::SelectionRequest(request)
                    if request.selection == self.atoms.XdndSelection =>
                {
                    self.give(request)?
                }
                _ => {}
            }
        }
        self.conn.flush()?;
        Ok(())
    }

    /// Answers a request for the dragged paths, as a `text/uri-list` or as
    /// the list of types offered.
    fn give(&self, request: SelectionRequestEvent) -> Result<()> {
        // Clients older than ICCCM 2 send no property and mean the target's name.
        let property = match request.property {
            NONE => request.target,
            property => property,
        };
        let given = if request.target == self.atoms.UriList {
            let kind = self.atoms.UriList;
            self.conn.change_property8(
                PropMode::REPLACE,
                request.requestor,
                property,
                kind,
                &self.uris,
            )?;
            true
        } else if request.target == self.atoms.TARGETS {
            let types = [self.atoms.TARGETS, self.atoms.UriList];
            self.conn.change_property32(
                PropMode::REPLACE,
                request.requestor,
                property,
                AtomEnum::ATOM,
                &types,
            )?;
            true
        } else {
            false
        };
        let notify = SelectionNotifyEvent {
            response_type: SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: request.time,
            requestor: request.requestor,
            selection: request.selection,
            target: request.target,
            property: if given { property } else { NONE },
        };
        self.conn
            .send_event(false, request.requestor, EventMask::NO_EVENT, notify)?;
        Ok(())
    }
}

/// The window under the root position (`x`, `y`) that takes XDND drops, with
/// the version to speak to it; `None` under `own` or a window that takes none.
fn find_target<C: Connection>(
    conn: &C,
    atoms: &Atoms,
    root: Window,
    own: Window,
    x: i16,
    y: i16,
) -> Result<Option<(Window, u32)>> {
    let mut window = root;
    loop {
        let child = conn
            .translate_coordinates(root, window, x, y)?
            .reply()?
            .child;
        if child == NONE || child == own {
            return Ok(None);
        }
        let aware = conn
            .get_property(false, child, atoms.XdndAware, AtomEnum::ATOM, 0, 1)?
            .reply()?;
        if let Some(version) = aware.value32().and_then(|mut v| v.next()) {
            return Ok((version >= 3).then_some((child, version.min(VERSION))));
        }
        window = child;
    }
}

/// `paths` as a `text/uri-list`: `file://` URIs with every byte outside the
/// unreserved characters and `/` percent-encoded, each line ending in CRLF.
fn uri_list(paths: &[PathBuf]) -> Vec<u8> {
    let mut list = Vec::new();
    for path in paths {
        list.extend_from_slice(b"file://");
        for &b in path.as_os_str().as_bytes() {
            if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) {
                list.push(b);
            } else {
                list.extend_from_slice(format!("%{b:02X}").as_bytes());
            }
        }
        list.extend_from_slice(b"\r\n");
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Mutex, mpsc};
    use x11rb::protocol::xproto::MapState;

    /// One drag at a time: each one takes over the XDND selection.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

    fn connect() -> (x11rb::rust_connection::RustConnection, Window) {
        let (conn, screen) =
            x11rb::connect(None).expect("these tests need an X server: set DISPLAY");
        let root = conn.setup().roots[screen].root;
        (conn, root)
    }

    /// Runs a 200 x 200 window at (`x`, 100) on its own connection that
    /// takes XDND drops if `accept`, sends its id to `ready`, and returns what
    /// happened to it, in order, within `limit`.
    fn target(x: i16, accept: bool, limit: Duration, ready: mpsc::Sender<Window>) -> Vec<String> {
        let (conn, root) = connect();
        let atoms = Atoms::new(&conn).unwrap().reply().unwrap();
        let window = conn.generate_id().unwrap();
        let aux = CreateWindowAux::new().override_redirect(1);
        conn.create_window(
            0,
            window,
            root,
            x,
            100,
            200,
            200,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &aux,
        )
        .unwrap();
        conn.change_property32(
            PropMode::REPLACE,
            window,
            atoms.XdndAware,
            AtomEnum::ATOM,
            &[5],
        )
        .unwrap();
        conn.map_window(window).unwrap();
        conn.flush().unwrap();
        while conn
            .get_window_attributes(window)
            .unwrap()
            .reply()
            .unwrap()
            .map_state
            != MapState::VIEWABLE
        {
            thread::sleep(Duration::from_millis(5));
        }
        ready.send(window).unwrap();
        let mut got = Vec::new();
        let mut source = NONE;
        let start = Instant::now();
        while start.elapsed() < limit {
            let Some(event) = conn.poll_for_event().unwrap() else {
                thread::sleep(Duration::from_millis(5));
                continue;
            };
            match event {
                Event::ClientMessage(m) => {
                    let data = m.data.as_data32();
                    if m.type_ == atoms.XdndEnter {
                        let uris = data[2..].contains(&atoms.UriList);
                        got.push(format!("enter, offering text/uri-list: {uris}"));
                    } else if m.type_ == atoms.XdndPosition {
                        if got.last().is_none_or(|g| g != "position") {
                            got.push("position".into());
                        }
                        let status = [window, u32::from(accept), 0, 0, atoms.XdndActionCopy];
                        let message =
                            ClientMessageEvent::new(32, data[0], atoms.XdndStatus, status);
                        conn.send_event(false, data[0], EventMask::NO_EVENT, message)
                            .unwrap();
                        conn.flush().unwrap();
                    } else if m.type_ == atoms.XdndLeave {
                        got.push("leave".into());
                        break;
                    } else if m.type_ == atoms.XdndDrop {
                        got.push("drop".into());
                        source = data[0];
                        conn.convert_selection(
                            window,
                            atoms.XdndSelection,
                            atoms.UriList,
                            atoms.XdndSelection,
                            data[2],
                        )
                        .unwrap();
                        conn.flush().unwrap();
                    }
                }
                Event::SelectionNotify(n) => {
                    let value = conn
                        .get_property(true, window, n.property, AtomEnum::ANY, 0, 1 << 16)
                        .unwrap()
                        .reply()
                        .unwrap()
                        .value;
                    got.push(String::from_utf8(value).unwrap());
                    let done = [window, 1, atoms.XdndActionCopy, 0, 0];
                    let message = ClientMessageEvent::new(32, source, atoms.XdndFinished, done);
                    conn.send_event(false, source, EventMask::NO_EVENT, message)
                        .unwrap();
                    // A round trip: XWayland can drop an event from a client that hangs up at once.
                    conn.sync().unwrap();
                    break;
                }
                _ => {}
            }
        }
        conn.destroy_window(window).unwrap();
        conn.flush().unwrap();
        got
    }

    /// Drags `paths` over the window at (`x`, 100) and lets go there.
    fn drag_onto(
        x: i16,
        own_is_target: bool,
        accept: bool,
        limit: Duration,
        paths: &[PathBuf],
    ) -> (DragOutcome, Vec<String>) {
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let (ready, window) = mpsc::channel();
        let target = thread::spawn(move || target(x, accept, limit, ready));
        let window = window.recv().unwrap();
        let (conn, root) = connect();
        let own = if own_is_target { window } else { NONE };
        let mut steps = [
            (x + 50, 150, true),
            (x + 60, 160, true),
            (x + 70, 170, false),
        ]
        .into_iter();
        let outcome = drag(&conn, root, own, paths, |_| {
            let (x, y, held) = steps.next().expect("the drag ends at the release");
            Ok(Pointer { x, y, held })
        })
        .unwrap();
        (outcome, target.join().unwrap())
    }

    #[test]
    fn files_dropped_on_a_window_that_takes_them_arrive_as_a_uri_list() {
        let paths = [PathBuf::from("/tmp/a b.txt"), PathBuf::from("/tmp/ü")];
        let (outcome, got) = drag_onto(100, false, true, Duration::from_secs(10), &paths);
        assert_eq!(outcome, DragOutcome::Dropped);
        assert_eq!(
            got,
            [
                "enter, offering text/uri-list: true",
                "position",
                "drop",
                "file:///tmp/a%20b.txt\r\nfile:///tmp/%C3%BC\r\n",
            ]
        );
    }

    #[test]
    fn a_window_that_refuses_the_files_gets_none_and_the_drag_is_cancelled() {
        let paths = [PathBuf::from("/tmp/a.txt")];
        let (outcome, got) = drag_onto(400, false, false, Duration::from_secs(10), &paths);
        assert_eq!(outcome, DragOutcome::Cancelled);
        assert_eq!(
            got,
            ["enter, offering text/uri-list: true", "position", "leave"]
        );
    }

    #[test]
    fn letting_go_over_the_window_the_drag_came_from_cancels_it() {
        let paths = [PathBuf::from("/tmp/a.txt")];
        let (outcome, got) = drag_onto(700, true, true, Duration::from_millis(500), &paths);
        assert_eq!(outcome, DragOutcome::Cancelled);
        assert!(got.is_empty(), "{got:?}");
    }
}
