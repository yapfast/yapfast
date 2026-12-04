use std::{
    ffi::c_void,
    ptr::NonNull,
    sync::atomic::{AtomicBool, Ordering},
};

use super::{MOUSE_4, MOUSE_5, Matcher, Reach, Report, Sink, Status, Watched};

unsafe extern "C" {
    fn yapfast_key_tap_new(
        callback: extern "C" fn(*mut c_void, u32, bool, bool),
        context: *mut c_void,
        watch_mouse: bool,
    ) -> *mut c_void;
    fn yapfast_key_tap_drop(tap: *mut c_void);
    fn yapfast_request_input_monitoring();
}

pub(super) struct Tap {
    native: NonNull<c_void>,
    state: NonNull<(Matcher, Sink)>,
}

impl Tap {
    pub(super) fn start(watched: &[Watched], sink: Sink, report: &Report) -> Option<Self> {
        let matcher = Matcher::new(watched);
        let watch_mouse =
            matcher.position(MOUSE_4).is_some() || matcher.position(MOUSE_5).is_some();
        let state = NonNull::from(Box::leak(Box::new((matcher, sink))));
        // SAFETY: the app starts and drops its watcher on the event loop.
        // The callback has exclusive access to the boxed state until removal.
        let native = NonNull::new(unsafe {
            yapfast_key_tap_new(key_event, state.cast().as_ptr(), watch_mouse)
        });
        let Some(native) = native else {
            // SAFETY: no tap was installed, so only this code owns the box.
            drop(unsafe { Box::from_raw(state.as_ptr()) });
            static REQUESTED: AtomicBool = AtomicBool::new(false);
            if !REQUESTED.swap(true, Ordering::Relaxed) {
                // SAFETY: this asks macOS to show its Input Monitoring prompt.
                unsafe { yapfast_request_input_monitoring() };
            }
            report(Status {
                reach: Reach::Focused("Allow Yapfast in macOS Input Monitoring, then reopen it"),
                given: Default::default(),
            });
            return None;
        };
        report(Status {
            reach: Reach::Everywhere,
            given: Default::default(),
        });
        Some(Self { native, state })
    }
}

impl Drop for Tap {
    fn drop(&mut self) {
        // SAFETY: this removes the tap from its event loop before state drops.
        unsafe { yapfast_key_tap_drop(self.native.as_ptr()) };
        // SAFETY: the tap is gone, and this is the only owner of the box.
        let mut state = unsafe { Box::from_raw(self.state.as_ptr()) };
        let (matcher, sink) = &mut *state;
        matcher.release_all(&mut |action, down| sink.act(action, down));
    }
}

extern "C" fn key_event(context: *mut c_void, code: u32, down: bool, mouse: bool) {
    let code = if mouse {
        // Core Graphics numbers buttons from zero, as AppKit does.
        match code {
            3 => MOUSE_4,
            4 => MOUSE_5,
            _ => return,
        }
    } else {
        code
    };
    // SAFETY: AppKit calls on the event loop where the watcher owns the context.
    let (matcher, sink) = unsafe { &mut *context.cast::<(Matcher, Sink)>() };
    let out = &mut |action, down| sink.act(action, down);
    if code == u32::MAX {
        matcher.release_all(out);
    } else {
        matcher.key(code, down, out);
    }
}
