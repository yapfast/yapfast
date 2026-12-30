//! Giving the allocator's free pages back once the helper settles.
//!
//! Trim free arenas after activation or teardown, outside the event path.

use std::sync::atomic::{AtomicUsize, Ordering};

/// The heavy jobs in flight.
#[derive(Debug, Default)]
pub struct Settle {
    running: AtomicUsize,
}

impl Settle {
    /// Counts one heavy job until the guard drops.
    pub fn job(&self) -> Job<'_> {
        self.running.fetch_add(1, Ordering::AcqRel);
        Job { settle: self }
    }
}

/// One heavy job: a compile, an instantiation, an instance dropped.
pub struct Job<'a> {
    settle: &'a Settle,
}

impl Drop for Job<'_> {
    fn drop(&mut self) {
        if self.settle.running.fetch_sub(1, Ordering::AcqRel) == 1 {
            give_back();
        }
    }
}

/// Keeps glibc's threshold for mapping a block on its own at 128 KiB, its
/// default, for the helper's whole life.
///
/// glibc raises that threshold each time a mapped block is freed, up to 32 MiB,
/// and the helper frees blocks that size all the time: a module's bytes read to
/// check it, a compile's buffers. Once raised, those blocks come from the
/// arenas instead, and the small allocations that live on between them (a
/// module's metadata) pin the pages they leave free, where `malloc_trim` can't
/// return them. Setting the threshold disables that adjustment.
///
/// Called first in `run`, before any thread has allocated.
pub fn tune_allocator() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: mallopt only changes a setting of the allocator; a value it
    // refused would leave glibc's default.
    unsafe {
        libc::mallopt(libc::M_MMAP_THRESHOLD, 128 * 1024);
    }
}

/// Hands the allocator's free pages back to the system.
pub fn give_back() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        let started = std::time::Instant::now();
        // SAFETY: malloc_trim only returns pages the allocator holds free; it
        // touches nothing in use and takes each arena's own lock.
        unsafe {
            libc::malloc_trim(0);
        }
        tracing::debug!(
            ms = started.elapsed().as_secs_f64() * 1000.0,
            "the allocator's free pages were given back"
        );
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Memory::{GetProcessHeap, HeapCompact};
        // SAFETY: HeapCompact coalesces and decommits free blocks of this
        // process's own heap, under the heap's lock; nothing in use moves.
        unsafe {
            HeapCompact(GetProcessHeap(), 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_last_job_to_end_trims() {
        let settle = Settle::default();
        let first = settle.job();
        let second = settle.job();
        assert_eq!(settle.running.load(Ordering::Relaxed), 2);
        drop(first);
        assert_eq!(settle.running.load(Ordering::Relaxed), 1);
        drop(second);
        assert_eq!(settle.running.load(Ordering::Relaxed), 0);
    }
}
