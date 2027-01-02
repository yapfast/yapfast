//! An outgoing XDND source. The selection exists only for the duration of
//! a drag, on its own connection, independent of the user's clipboard.

use std::{
    ffi::c_void,
    ptr::NonNull,
    time::{Duration, Instant},
};

use anyhow::{Result, ensure};
use x11rb::{
    connection::Connection,
    protocol::{
        Event,
        xproto::{
            Atom, AtomEnum, ClientMessageEvent, ConnectionExt, CreateWindowAux, EventMask,
            GrabMode, GrabStatus, KeyButMask, PropMode, SELECTION_NOTIFY_EVENT,
            SelectionNotifyEvent, SelectionRequestEvent, Timestamp, Window, WindowClass,
        },
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        XdndAware, XdndProxy, XdndSelection, XdndEnter, XdndLeave, XdndPosition,
        XdndStatus, XdndDrop, XdndFinished, XdndActionCopy, TARGETS,
        UTF8_STRING, URI_LIST: b"text/uri-list", TEXT_PLAIN: b"text/plain",
    }
}

pub fn start(display: NonNull<c_void>, origin: Window, link: &str) -> Result<()> {
    let (connection, _) = x11rb::connect(None)?;
    let root = connection.query_tree(origin)?.reply()?.root;
    let pointer = connection.query_pointer(root)?.reply()?;
    if !pointer.mask.contains(KeyButMask::BUTTON1) {
        return Ok(());
    }

    let atoms = Atoms::new(&connection)?.reply()?;
    let source = connection.generate_id()?;
    connection
        .create_window(
            0,
            source,
            root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_ONLY,
            0,
            &CreateWindowAux::new(),
        )?
        .check()?;

    // Winit owns the implicit grab from the press. Release it on its own
    // Xlib connection before acquiring the drag on our dedicated connection.
    let xlib = x11_dl::xlib::Xlib::open()?;
    // SAFETY: the borrowed display belongs to the live window, and neither
    // call closes it or takes ownership of it.
    unsafe {
        (xlib.XUngrabPointer)(display.as_ptr().cast(), 0);
        (xlib.XSync)(display.as_ptr().cast(), 0);
    }

    let mask = EventMask::POINTER_MOTION | EventMask::BUTTON_RELEASE;
    let grabbed = connection
        .grab_pointer(
            false,
            root,
            mask,
            GrabMode::ASYNC,
            GrabMode::ASYNC,
            x11rb::NONE,
            x11rb::NONE,
            x11rb::CURRENT_TIME,
        )?
        .reply()?;
    ensure!(
        grabbed.status == GrabStatus::SUCCESS,
        "could not grab X11 pointer"
    );
    if !connection
        .query_pointer(root)?
        .reply()?
        .mask
        .contains(KeyButMask::BUTTON1)
    {
        return Ok(());
    }
    let keyboard = connection
        .grab_keyboard(
            false,
            root,
            x11rb::CURRENT_TIME,
            GrabMode::ASYNC,
            GrabMode::ASYNC,
        )?
        .reply()?;
    ensure!(
        keyboard.status == GrabStatus::SUCCESS,
        "could not grab X11 keyboard"
    );

    connection
        .set_selection_owner(source, atoms.XdndSelection, x11rb::CURRENT_TIME)?
        .check()?;
    ensure!(
        connection
            .get_selection_owner(atoms.XdndSelection)?
            .reply()?
            .owner
            == source,
        "could not own XDND selection"
    );
    let mut drag = Drag {
        connection,
        root,
        origin,
        source,
        atoms,
        link: link.to_owned(),
        target: None,
        pending: None,
        awaiting: false,
        accepted: false,
    };
    std::thread::Builder::new()
        .name("yapfast-link-drag".into())
        .stack_size(256 * 1024)
        .spawn(move || {
            if let Err(error) = drag.run() {
                tracing::debug!(%error, "X11 link drag failed");
            }
        })?;
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Target {
    window: Window,
    proxy: Window,
    version: u32,
}

#[derive(Clone, Copy)]
struct Position {
    x: i16,
    y: i16,
    time: Timestamp,
}

struct Drag {
    connection: RustConnection,
    root: Window,
    origin: Window,
    source: Window,
    atoms: Atoms,
    link: String,
    target: Option<Target>,
    pending: Option<Position>,
    awaiting: bool,
    accepted: bool,
}

impl Drag {
    fn run(&mut self) -> Result<()> {
        let pointer = self.connection.query_pointer(self.root)?.reply()?;
        self.position(Position {
            x: pointer.root_x,
            y: pointer.root_y,
            time: x11rb::CURRENT_TIME,
        })?;
        let mut released = None;
        loop {
            if released.is_some_and(|(_, deadline)| Instant::now() >= deadline) {
                return self.leave();
            }
            if let Some((time, _)) = released
                && !self.awaiting
            {
                return self.finish(time);
            }
            let event = if released.is_some() {
                self.connection.poll_for_event()?
            } else {
                Some(self.connection.wait_for_event()?)
            };
            let Some(event) = event else {
                std::thread::sleep(Duration::from_millis(8));
                continue;
            };
            match event {
                Event::MotionNotify(event) if released.is_none() => {
                    self.position(Position {
                        x: event.root_x,
                        y: event.root_y,
                        time: event.time,
                    })?;
                }
                Event::ButtonRelease(event) if event.detail == 1 => {
                    self.connection.ungrab_pointer(event.time)?;
                    self.connection.ungrab_keyboard(event.time)?;
                    self.connection.flush()?;
                    released = Some((event.time, Instant::now() + Duration::from_secs(1)));
                }
                Event::KeyPress(event) if self.escape(event.detail)? => return self.leave(),
                Event::ClientMessage(event) if event.type_ == self.atoms.XdndStatus => {
                    let data = event.data.as_data32();
                    if self.target.is_some_and(|target| target.window == data[0]) {
                        self.awaiting = false;
                        self.accepted = data[1] & 1 != 0;
                        if let Some(position) = self.pending.take() {
                            self.send_position(position)?;
                        }
                    }
                }
                Event::SelectionRequest(event) => self.selection(event)?,
                Event::SelectionClear(_) => return self.leave(),
                _ => (),
            }
        }
    }

    fn escape(&self, key: u8) -> Result<bool> {
        let mapping = self.connection.get_keyboard_mapping(key, 1)?.reply()?;
        Ok(mapping.keysyms.first() == Some(&0xff1b))
    }

    fn position(&mut self, position: Position) -> Result<()> {
        let target = self.target_under_pointer()?;
        if target != self.target {
            self.leave()?;
            self.target = target;
            if let Some(target) = target {
                self.message(
                    target,
                    self.atoms.XdndEnter,
                    [
                        target.version << 24,
                        self.atoms.URI_LIST,
                        self.atoms.UTF8_STRING,
                        self.atoms.TEXT_PLAIN,
                    ],
                )?;
            }
        }
        if self.awaiting {
            self.pending = Some(position);
        } else {
            self.send_position(position)?;
        }
        Ok(())
    }

    fn target_under_pointer(&self) -> Result<Option<Target>> {
        let mut window = self.root;
        loop {
            let child = self.connection.query_pointer(window)?.reply()?.child;
            if child == x11rb::NONE || child == self.origin {
                return Ok(None);
            }
            let proxy = self
                .property(child, self.atoms.XdndProxy, AtomEnum::WINDOW.into())
                .filter(|proxy| {
                    self.property(*proxy, self.atoms.XdndProxy, AtomEnum::WINDOW.into())
                        == Some(*proxy)
                })
                .unwrap_or(child);
            if let Some(version) = self.property(proxy, self.atoms.XdndAware, AtomEnum::ATOM.into())
                && version >= 3
            {
                return Ok(Some(Target {
                    window: child,
                    proxy,
                    version: version.min(5),
                }));
            }
            window = child;
        }
    }

    fn property(&self, window: Window, atom: Atom, kind: Atom) -> Option<u32> {
        self.connection
            .get_property(false, window, atom, kind, 0, 1)
            .ok()?
            .reply()
            .ok()?
            .value32()?
            .next()
    }

    fn send_position(&mut self, position: Position) -> Result<()> {
        if let Some(target) = self.target {
            let packed = (u32::from(position.x as u16) << 16) | u32::from(position.y as u16);
            self.message(
                target,
                self.atoms.XdndPosition,
                [0, packed, position.time, self.atoms.XdndActionCopy],
            )?;
            self.awaiting = true;
        }
        Ok(())
    }

    fn leave(&mut self) -> Result<()> {
        self.awaiting = false;
        self.accepted = false;
        self.pending = None;
        if let Some(target) = self.target.take() {
            self.message(target, self.atoms.XdndLeave, [0; 4])?;
        }
        Ok(())
    }

    fn finish(&mut self, time: Timestamp) -> Result<()> {
        let Some(target) = self.target.filter(|_| self.accepted) else {
            return self.leave();
        };
        // Keep the selection alive until the destination has fetched the URL
        // and acknowledged the drop.
        self.message(target, self.atoms.XdndDrop, [0, time, 0, 0])?;
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            match self.connection.poll_for_event()? {
                Some(Event::SelectionRequest(event)) => self.selection(event)?,
                Some(Event::ClientMessage(event))
                    if event.type_ == self.atoms.XdndFinished
                        && event.data.as_data32()[0] == target.window =>
                {
                    break;
                }
                Some(Event::SelectionClear(_)) => break,
                Some(_) => (),
                None => std::thread::sleep(Duration::from_millis(8)),
            }
        }
        Ok(())
    }

    fn message(&self, target: Target, kind: Atom, data: [u32; 4]) -> Result<()> {
        let event = ClientMessageEvent::new(
            32,
            target.window,
            kind,
            [self.source, data[0], data[1], data[2], data[3]],
        );
        self.connection
            .send_event(false, target.proxy, EventMask::NO_EVENT, event)?;
        self.connection.flush()?;
        Ok(())
    }

    fn selection(&self, request: SelectionRequestEvent) -> Result<()> {
        let property = if request.property == x11rb::NONE {
            request.target
        } else {
            request.property
        };
        let mut sent = false;
        if request.selection == self.atoms.XdndSelection {
            if request.target == self.atoms.TARGETS {
                self.connection
                    .change_property32(
                        PropMode::REPLACE,
                        request.requestor,
                        property,
                        AtomEnum::ATOM,
                        &[
                            self.atoms.TARGETS,
                            self.atoms.URI_LIST,
                            self.atoms.UTF8_STRING,
                            self.atoms.TEXT_PLAIN,
                        ],
                    )?
                    .check()?;
                sent = true;
            } else if request.target == self.atoms.URI_LIST {
                let uri = format!("{}\r\n", self.link);
                self.connection
                    .change_property8(
                        PropMode::REPLACE,
                        request.requestor,
                        property,
                        request.target,
                        uri.as_bytes(),
                    )?
                    .check()?;
                sent = true;
            } else if [self.atoms.UTF8_STRING, self.atoms.TEXT_PLAIN].contains(&request.target) {
                self.connection
                    .change_property8(
                        PropMode::REPLACE,
                        request.requestor,
                        property,
                        request.target,
                        self.link.as_bytes(),
                    )?
                    .check()?;
                sent = true;
            }
        }
        self.connection.send_event(
            false,
            request.requestor,
            EventMask::NO_EVENT,
            SelectionNotifyEvent {
                response_type: SELECTION_NOTIFY_EVENT,
                sequence: 0,
                time: request.time,
                requestor: request.requestor,
                selection: request.selection,
                target: request.target,
                property: if sent { property } else { x11rb::NONE },
            },
        )?;
        self.connection.flush()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Run against a private X server: the test synthesizes real pointer input.
    #[test]
    #[ignore = "requires an isolated X server with the XTEST extension"]
    fn exports_a_url_to_another_x11_client() -> Result<()> {
        use x11_dl::{xlib, xtest};
        use x11rb::COPY_DEPTH_FROM_PARENT;

        let xlib = xlib::Xlib::open()?;
        let xtest = xtest::Xf86vmode::open()?;
        // SAFETY: a null display name selects the test's private X server.
        let display = NonNull::new(unsafe { (xlib.XOpenDisplay)(std::ptr::null()) })
            .ok_or_else(|| anyhow::anyhow!("no X display"))?;
        // SAFETY: the display is non-null and remains open for the test.
        let root = unsafe { (xlib.XDefaultRootWindow)(display.as_ptr()) };
        // SAFETY: the root belongs to this display, and the created window
        // is used only on the same connection while it remains open.
        let origin = unsafe {
            let origin =
                (xlib.XCreateSimpleWindow)(display.as_ptr(), root, 10, 10, 100, 100, 0, 0, 0);
            (xlib.XSelectInput)(
                display.as_ptr(),
                origin,
                xlib::ButtonPressMask | xlib::ButtonReleaseMask,
            );
            (xlib.XMapWindow)(display.as_ptr(), origin);
            (xlib.XSync)(display.as_ptr(), 0);
            origin
        };
        let result = (|| -> Result<()> {
            let (receiver, screen) = x11rb::connect(None)?;
            let target = receiver.generate_id()?;
            let atoms = Atoms::new(&receiver)?.reply()?;
            receiver
                .create_window(
                    COPY_DEPTH_FROM_PARENT,
                    target,
                    receiver.setup().roots[screen].root,
                    200,
                    10,
                    100,
                    100,
                    0,
                    WindowClass::INPUT_OUTPUT,
                    0,
                    &CreateWindowAux::new(),
                )?
                .check()?;
            receiver
                .change_property32(
                    PropMode::REPLACE,
                    target,
                    atoms.XdndAware,
                    AtomEnum::ATOM,
                    &[5],
                )?
                .check()?;
            receiver.map_window(target)?.check()?;

            // SAFETY: XTEST injects input into the private server opened above.
            unsafe {
                (xtest.XTestFakeMotionEvent)(display.as_ptr(), -1, 30, 30, 0);
                (xtest.XTestFakeButtonEvent)(display.as_ptr(), 1, 1, 0);
                (xlib.XSync)(display.as_ptr(), 0);
            }
            let link = "https://example.org/a?q=one%20two#here";
            start(display.cast(), origin as u32, link)?;
            // SAFETY: the private X display remains open and XTEST moves
            // its pointer into the receiving window.
            unsafe {
                (xtest.XTestFakeMotionEvent)(display.as_ptr(), -1, 230, 30, 0);
                (xlib.XSync)(display.as_ptr(), 0);
            }

            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                match receiver.poll_for_event()? {
                    Some(Event::ClientMessage(event)) if event.type_ == atoms.XdndPosition => {
                        let source = event.data.as_data32()[0];
                        receiver
                            .send_event(
                                false,
                                source,
                                EventMask::NO_EVENT,
                                ClientMessageEvent::new(
                                    32,
                                    source,
                                    atoms.XdndStatus,
                                    [target, 1, 0, 0, atoms.XdndActionCopy],
                                ),
                            )?
                            .check()?;
                        // SAFETY: the same live X display receives the
                        // release of the button pressed earlier by the test.
                        unsafe {
                            (xtest.XTestFakeButtonEvent)(display.as_ptr(), 1, 0, 0);
                            (xlib.XSync)(display.as_ptr(), 0);
                        }
                    }
                    Some(Event::ClientMessage(event)) if event.type_ == atoms.XdndDrop => {
                        receiver
                            .convert_selection(
                                target,
                                atoms.XdndSelection,
                                atoms.URI_LIST,
                                atoms.URI_LIST,
                                event.data.as_data32()[2],
                            )?
                            .check()?;
                    }
                    Some(Event::SelectionNotify(event)) => {
                        let received = receiver
                            .get_property(false, target, event.property, atoms.URI_LIST, 0, 1024)?
                            .reply()?;
                        let source = receiver
                            .get_selection_owner(atoms.XdndSelection)?
                            .reply()?
                            .owner;
                        receiver
                            .send_event(
                                false,
                                source,
                                EventMask::NO_EVENT,
                                ClientMessageEvent::new(
                                    32,
                                    source,
                                    atoms.XdndFinished,
                                    [target, 1, atoms.XdndActionCopy, 0, 0],
                                ),
                            )?
                            .check()?;
                        ensure!(
                            received.value == format!("{link}\r\n").as_bytes(),
                            "XDND target received a different URL"
                        );
                        return Ok(());
                    }
                    Some(_) => (),
                    None => std::thread::sleep(Duration::from_millis(10)),
                }
            }
            anyhow::bail!("X11 target did not receive the URL")
        })();
        // SAFETY: the test finishes with its original display and button released.
        unsafe {
            (xtest.XTestFakeButtonEvent)(display.as_ptr(), 1, 0, 0);
            (xlib.XCloseDisplay)(display.as_ptr());
        }
        result
    }
}
