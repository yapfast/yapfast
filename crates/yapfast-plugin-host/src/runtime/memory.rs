//! How much linear memory each plugin's instance holds, counted as wasmtime
//! makes and grows it.
//!
//! Extism keeps the store to itself, so nothing outside it can ask an instance
//! how many pages it has. What it does let a caller choose is the wasmtime
//! config, and a config can name the code that makes every linear memory
//! ([`wasmtime::Config::with_host_memory`]). This module is that code: each
//! memory is one reservation of address space, made readable as the guest
//! grows it, exactly as wasmtime's own memories are, and each keeps a counter
//! that belongs to the plugin whose instance made it. Reading a plugin's size
//! is one atomic load, growing a memory is one atomic add, and nothing at all
//! happens per call.
//!
//! Which plugin a memory belongs to is known only on the thread making it: a
//! worker sets [`attribute`] around everything that can instantiate (Extism
//! instantiates the guest lazily, on its first call), and a memory made with no
//! plugin named counts nowhere. Copy-on-write initialization is turned off with
//! it, because wasmtime only maps a module's data that way into memories of its
//! own; the data is copied in at instantiation instead, which for a plugin's
//! few hundred kilobytes is well under a millisecond.
//!
//! Linux only: the reservation is `mmap` and `mprotect`, through the `libc` the
//! sandbox already uses. Elsewhere the config is wasmtime's own and a plugin's
//! memory reads as unknown.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// One plugin's memory, in bytes: what its instances' linear memories hold
/// now, the guest's and Extism's own together.
#[derive(Debug, Default)]
pub struct Counter(AtomicU64);

impl Counter {
    pub fn bytes(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }

    #[cfg_attr(
        not(target_os = "linux"),
        allow(dead_code, reason = "only Linux makes the memories it counts")
    )]
    fn add(&self, bytes: usize) {
        self.0.fetch_add(bytes as u64, Ordering::Relaxed);
    }

    #[cfg_attr(
        not(target_os = "linux"),
        allow(dead_code, reason = "only Linux makes the memories it counts")
    )]
    fn sub(&self, bytes: usize) {
        // Saturating: a counter can't go below what was added to it, but a
        // wrap here would show a plugin holding 16 EiB.
        let _ = self
            .0
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |held| {
                Some(held.saturating_sub(bytes as u64))
            });
    }
}

std::thread_local! {
    /// The plugin whose instance this thread may be making a memory for.
    static CURRENT: std::cell::RefCell<Option<Arc<Counter>>> = const { std::cell::RefCell::new(None) };
}

/// Names `counter` as the owner of any memory this thread makes until the
/// guard drops.
pub fn attribute(counter: &Arc<Counter>) -> Attributed {
    let before = CURRENT.with(|current| current.replace(Some(Arc::clone(counter))));
    Attributed { before }
}

/// Puts back whoever was named before, so a nested call leaves it as it was.
pub struct Attributed {
    before: Option<Arc<Counter>>,
}

impl Drop for Attributed {
    fn drop(&mut self) {
        let before = self.before.take();
        CURRENT.with(|current| *current.borrow_mut() = before);
    }
}

/// The wasmtime config every plugin is compiled with on Linux: the counting
/// memories. Elsewhere Extism's own default stands.
#[cfg(target_os = "linux")]
pub fn config() -> wasmtime::Config {
    let mut config = wasmtime::Config::new();
    config.with_host_memory(Arc::new(linux::Creator));
    // wasmtime maps a module's data copy-on-write only into memories it made
    // itself; with these it copies the data in instead.
    config.memory_init_cow(false);
    config
}

/// Whether memory is measured on this system at all.
pub const MEASURED: bool = cfg!(target_os = "linux");

#[cfg(target_os = "linux")]
mod linux {
    use super::{CURRENT, Counter};
    use std::sync::Arc;

    use wasmtime::{LinearMemory, MemoryCreator, MemoryType};

    /// Makes the counted memories.
    pub(super) struct Creator;

    /// The most a memory with no reservation and no maximum can grow to: the
    /// whole 32-bit address space, which is what a wasm32 guest can index.
    const UNBOUNDED: usize = 4 << 30;

    fn page() -> usize {
        // SAFETY: sysconf reads a constant of the system and has no
        // preconditions; a failure is -1, which is replaced below.
        let size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        usize::try_from(size)
            .ok()
            .filter(|size| *size > 0)
            .unwrap_or(4096)
    }

    fn round_up(bytes: usize, page: usize) -> Option<usize> {
        bytes.checked_add(page - 1).map(|bytes| bytes / page * page)
    }

    /// One linear memory: a reservation of `mapped` bytes, of which the first
    /// `size` are the memory, readable and writable, the rest up to
    /// `capacity` made so as it grows, and the guard after that never.
    struct Counted {
        base: *mut u8,
        /// The memory's size as the guest sees it.
        size: usize,
        /// What is readable and writable now: `size`, rounded up to pages.
        open: usize,
        /// The most it can grow to without moving.
        capacity: usize,
        /// The whole reservation, guard included.
        mapped: usize,
        page: usize,
        counter: Option<Arc<Counter>>,
    }

    // SAFETY: the pointer is to a mapping this value owns alone; wasmtime is
    // the only reader and writer of what it points at, and it synchronizes
    // its own access to a memory.
    unsafe impl Send for Counted {}
    // SAFETY: as above; `&self` only reads the sizes.
    unsafe impl Sync for Counted {}

    impl Drop for Counted {
        fn drop(&mut self) {
            // SAFETY: `base` and `mapped` are exactly what mmap returned and was
            // asked for, and nothing uses the mapping after its memory drops.
            unsafe {
                libc::munmap(self.base.cast(), self.mapped);
            }
            if let Some(counter) = &self.counter {
                counter.sub(self.size);
            }
        }
    }

    // SAFETY: the memory never moves (its whole capacity is reserved at once),
    // what is beyond `open` faults, and `byte_size`/`byte_capacity` say
    // exactly what is mapped readable and what can be without a move.
    unsafe impl LinearMemory for Counted {
        fn byte_size(&self) -> usize {
            self.size
        }

        fn byte_capacity(&self) -> usize {
            self.capacity
        }

        fn grow_to(&mut self, new_size: usize) -> wasmtime::Result<()> {
            let Some(open) = round_up(new_size, self.page).filter(|open| *open <= self.capacity)
            else {
                wasmtime::bail!("the memory can't grow past its reservation");
            };
            if open > self.open {
                // SAFETY: the range is inside the reservation this value owns,
                // page-aligned at both ends.
                let failed = unsafe {
                    libc::mprotect(
                        self.base.add(self.open).cast(),
                        open - self.open,
                        libc::PROT_READ | libc::PROT_WRITE,
                    )
                } != 0;
                if failed {
                    wasmtime::bail!(
                        "the memory couldn't grow: {}",
                        std::io::Error::last_os_error()
                    );
                }
                self.open = open;
            }
            if let Some(counter) = &self.counter {
                counter.add(new_size.saturating_sub(self.size));
            }
            self.size = new_size;
            Ok(())
        }

        fn as_ptr(&self) -> *mut u8 {
            self.base
        }
    }

    // SAFETY: each memory is zero-filled (anonymous mappings are), reserves
    // `reserved_size_in_bytes` plus the guard when wasmtime asks for one, and
    // leaves the guard unmapped, which is what lets wasmtime's code skip the
    // bounds checks it skips for its own memories.
    unsafe impl MemoryCreator for Creator {
        fn new_memory(
            &self,
            _ty: MemoryType,
            minimum: usize,
            maximum: Option<usize>,
            reserved_size_in_bytes: Option<usize>,
            guard_size_in_bytes: usize,
        ) -> Result<Box<dyn LinearMemory>, String> {
            let page = page();
            let capacity = reserved_size_in_bytes
                .unwrap_or_else(|| maximum.unwrap_or(UNBOUNDED))
                .max(minimum);
            let capacity = round_up(capacity, page).ok_or("the memory is too large")?;
            let mapped = capacity
                .checked_add(guard_size_in_bytes)
                .ok_or("the memory is too large")?;
            // SAFETY: an anonymous private mapping with no address asked for;
            // the result is checked before use.
            let base = unsafe {
                libc::mmap(
                    std::ptr::null_mut(),
                    mapped,
                    libc::PROT_NONE,
                    libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_NORESERVE,
                    -1,
                    0,
                )
            };
            if base == libc::MAP_FAILED {
                return Err(format!(
                    "couldn't reserve the memory: {}",
                    std::io::Error::last_os_error()
                ));
            }
            let mut memory = Counted {
                base: base.cast(),
                size: 0,
                open: 0,
                capacity,
                mapped,
                page,
                counter: CURRENT.with(|current| current.borrow().clone()),
            };
            memory.grow_to(minimum).map_err(|error| error.to_string())?;
            Ok(Box::new(memory))
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_memory_counts_what_it_grows_to_and_gives_it_back() {
            let counter = Arc::new(Counter::default());
            let memory = {
                let _named = super::super::attribute(&counter);
                Creator
                    .new_memory(MemoryType::new(1, None), 65536, None, Some(1 << 20), 4096)
                    .expect("a memory")
            };
            assert_eq!(counter.bytes(), 65536);
            let mut memory = memory;
            memory.grow_to(3 * 65536).expect("it grows");
            assert_eq!(counter.bytes(), 3 * 65536);
            // What it holds is readable and writable, and zero.
            // SAFETY: the memory is 3 pages long and this reads inside it.
            let last = unsafe { *memory.as_ptr().add(3 * 65536 - 1) };
            assert_eq!(last, 0);
            assert!(memory.grow_to(2 << 20).is_err(), "past its reservation");
            drop(memory);
            assert_eq!(counter.bytes(), 0, "a dropped memory gives its bytes back");
        }

        #[test]
        fn a_memory_made_with_nobody_named_counts_nowhere() {
            let counter = Arc::new(Counter::default());
            {
                let _named = super::super::attribute(&counter);
            }
            let memory = Creator
                .new_memory(MemoryType::new(1, None), 65536, None, Some(1 << 20), 0)
                .expect("a memory");
            assert_eq!(counter.bytes(), 0);
            drop(memory);
        }
    }
}
