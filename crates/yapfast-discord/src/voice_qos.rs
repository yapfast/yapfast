//! Optional packet priority for the Discord call's UDP socket.

#[cfg(not(windows))]
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};

use tokio::net::UdpSocket;

static ENABLED: AtomicBool = AtomicBool::new(false);

/// Requests priority for media packets when opening new Discord call sockets.
pub fn set_enabled(enabled: bool) {
    ENABLED.store(enabled, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

pub(crate) fn apply(socket: &UdpSocket) -> Option<Priority> {
    if !enabled() {
        return None;
    }
    match Priority::new(socket) {
        Ok(priority) => Some(priority),
        Err(error) => {
            tracing::debug!(%error, "could not prioritize Discord call packets");
            None
        }
    }
}

#[cfg(not(windows))]
pub(crate) struct Priority;

#[cfg(target_os = "linux")]
impl Priority {
    fn new(socket: &UdpSocket) -> io::Result<Self> {
        use std::{mem::size_of_val, os::fd::AsRawFd};

        let (level, option) = if socket.peer_addr()?.is_ipv4() {
            (libc::IPPROTO_IP, libc::IP_TOS)
        } else {
            (libc::IPPROTO_IPV6, libc::IPV6_TCLASS)
        };
        // Expedited Forwarding (DSCP 46), leaving the two ECN bits clear.
        let class: libc::c_int = 46 << 2;
        // SAFETY: The socket is live and class is an int valid for both options.
        let result = unsafe {
            libc::setsockopt(
                socket.as_raw_fd(),
                level,
                option,
                (&raw const class).cast(),
                size_of_val(&class) as libc::socklen_t,
            )
        };
        if result == 0 {
            Ok(Self)
        } else {
            Err(io::Error::last_os_error())
        }
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
impl Priority {
    fn new(_: &UdpSocket) -> io::Result<Self> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

#[cfg(windows)]
pub(crate) use windows::Priority;

#[cfg(windows)]
mod windows {
    use std::{ffi::c_void, io, os::windows::io::AsRawSocket, ptr};

    use tokio::net::UdpSocket;

    #[repr(C)]
    struct Version {
        major: u16,
        minor: u16,
    }

    #[link(name = "qwave")]
    unsafe extern "system" {
        fn QOSCreateHandle(version: *const Version, handle: *mut *mut c_void) -> i32;
        fn QOSAddSocketToFlow(
            handle: *mut c_void,
            socket: usize,
            destination: *const c_void,
            traffic_type: i32,
            flags: u32,
            flow: *mut u32,
        ) -> i32;
        fn QOSCloseHandle(handle: *mut c_void) -> i32;
    }

    const VOICE: i32 = 4;
    const NON_ADAPTIVE: u32 = 2;

    // Store the handle as an address so ownership can move with the connection
    // between Tokio workers. Only qWAVE accesses the underlying handle.
    pub(crate) struct Priority(usize);

    impl Priority {
        pub(super) fn new(socket: &UdpSocket) -> io::Result<Self> {
            let mut handle = ptr::null_mut();
            let version = Version { major: 1, minor: 0 };
            // SAFETY: qWAVE writes a handle to the provided out pointer.
            if unsafe { QOSCreateHandle(&version, &mut handle) } == 0 {
                return Err(io::Error::last_os_error());
            }
            let priority = Self(handle.expose_provenance());
            let mut flow = 0;
            // SAFETY: The handle and socket are live. A connected UDP socket
            // can use a null destination.
            let result = unsafe {
                QOSAddSocketToFlow(
                    handle,
                    socket.as_raw_socket() as usize,
                    ptr::null(),
                    VOICE,
                    NON_ADAPTIVE,
                    &mut flow,
                )
            };
            if result == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(priority)
        }
    }

    impl Drop for Priority {
        fn drop(&mut self) {
            // SAFETY: This is the sole owner of the handle from QOSCreateHandle.
            unsafe { QOSCloseHandle(ptr::with_exposed_provenance_mut(self.0)) };
        }
    }
}
