//! Reclaim staging buffers after a temporary burst of uploads.
use crate::core::time::{Duration, Instant};
use crate::graphics::Shell;

use rustc_hash::FxHashSet;

const GRACE: Duration = Duration::from_secs(2);
const MIN_STAGING_BYTES: u64 = 4 * 1024 * 1024;

/// Delay a shrink until the smaller workload survives the grace period.
#[derive(Debug, Default)]
pub struct Grace(Option<Instant>);

impl Grace {
    fn ready(&mut self, low: bool, request: &mut Option<Instant>) -> bool {
        if !low {
            self.0 = None;
            return false;
        }
        let now = Instant::now();
        let deadline = *self.0.get_or_insert_with(|| now + GRACE);
        if now >= deadline {
            self.0 = None;
            true
        } else {
            schedule(request, deadline);
            false
        }
    }

    /// A cached geometry buffer can shrink only when its contents are
    /// uploaded again. Ask for that upload once the grace has elapsed.
    pub fn due(&self, belt: &mut Belt) -> bool {
        self.0.is_some_and(|deadline| {
            if Instant::now() >= deadline {
                true
            } else {
                belt.request_trim(deadline);
                false
            }
        })
    }
}

fn schedule(request: &mut Option<Instant>, deadline: Instant) {
    *request = Some(request.map_or(deadline, |old| old.min(deadline)));
}

/// Wrap wgpu's belt, which has no API for trimming its free chunks.
/// Keep its existing suballocation and mapping lifecycle. Replace it only
/// after submission and recall, when no caller still writes to its chunks.
pub struct Belt {
    raw: wgpu::util::StagingBelt,
    chunk_size: u64,
    chunks: FxHashSet<wgpu::Buffer>,
    capacity: u64,
    written: u64,
    peak_written: u64,
    last_activity: Option<Instant>,
    grace: Grace,
    next_trim: Option<Instant>,
}

impl Belt {
    pub fn new(chunk_size: u64) -> Self {
        Self {
            raw: wgpu::util::StagingBelt::new(chunk_size),
            chunk_size,
            chunks: FxHashSet::default(),
            capacity: 0,
            written: 0,
            peak_written: 0,
            last_activity: None,
            grace: Grace::default(),
            next_trim: None,
        }
    }

    pub fn allocate(
        &mut self,
        size: wgpu::BufferSize,
        alignment: wgpu::BufferSize,
        device: &wgpu::Device,
    ) -> wgpu::BufferSlice<'_> {
        let slice = self.raw.allocate(size, alignment, device);
        self.written = self.written.saturating_add(size.get());
        // Offset zero is the first allocation in a chunk for this submission.
        // Track identities only at that boundary, not on each small write.
        if slice.offset() == 0 && !self.chunks.contains(slice.buffer()) {
            self.capacity += slice.buffer().size();
            let _ = self.chunks.insert(slice.buffer().clone());
        }
        slice
    }

    pub fn write_buffer(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::Buffer,
        offset: u64,
        size: wgpu::BufferSize,
        device: &wgpu::Device,
    ) -> wgpu::BufferViewMut {
        let slice = self.allocate(
            size,
            wgpu::BufferSize::new(wgpu::COPY_BUFFER_ALIGNMENT).unwrap(),
            device,
        );
        encoder.copy_buffer_to_buffer(
            slice.buffer(),
            slice.offset(),
            target,
            offset,
            size.get(),
        );
        slice.get_mapped_range_mut()
    }

    pub fn finish(&mut self) {
        self.raw.finish();
    }

    pub fn recall(&mut self) {
        self.raw.recall();
        let written = std::mem::take(&mut self.written);
        self.peak_written = self.peak_written.max(written);
        let large = self.capacity
            >= MIN_STAGING_BYTES.max(self.chunk_size.saturating_mul(4));
        if written > 0 && large {
            self.last_activity = Some(Instant::now());
        }
        // Compare with the actual upload burst as well as the allocated
        // capacity: several in-flight frames can need multiple chunks even
        // though the workload has not fallen.
        let excess = large && written <= self.peak_written / 4;
        if self.grace.ready(excess, &mut self.next_trim) {
            self.release();
        }
    }

    /// Worker and explicit image-load belts can be discarded during idle
    /// time without issuing any GPU writes. Returns the next useful deadline.
    pub fn trim_idle(&mut self) -> Option<Instant> {
        let deadline = self.last_activity? + GRACE;
        if Instant::now() >= deadline {
            self.release();
            None
        } else {
            Some(deadline)
        }
    }

    fn release(&mut self) {
        debug_assert_eq!(self.written, 0);
        // Pending map callbacks own their old chunks until the GPU finishes;
        // dropping the belt also drops its receiver, so they cannot recycle
        // chunks into the replacement belt. No device wait is needed.
        self.raw = wgpu::util::StagingBelt::new(self.chunk_size);
        self.chunks = FxHashSet::default();
        self.capacity = 0;
        self.peak_written = 0;
        self.last_activity = None;
        self.grace = Grace::default();
    }

    #[cfg(all(test, feature = "image", not(target_arch = "wasm32")))]
    pub(crate) fn capacity(&self) -> u64 {
        self.capacity
    }

    pub fn request_trim(&mut self, deadline: Instant) {
        schedule(&mut self.next_trim, deadline);
    }

    pub fn trim_ready(&mut self, grace: &mut Grace, low: bool) -> bool {
        grace.ready(low, &mut self.next_trim)
    }

    pub fn take_trim_deadline(&mut self) -> Option<Instant> {
        self.next_trim.take()
    }
}

/// A one-shot redraw for deferred trimming in a window that has settled.
/// No timer is scheduled in the absence of excess capacity.
#[derive(Default)]
pub struct Wake {
    #[cfg(not(target_arch = "wasm32"))]
    pending: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Wake {
    pub fn request(&self, _shell: &Shell, _deadline: Option<Instant>) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(deadline) = _deadline {
            use std::sync::{Arc, atomic::Ordering};
            if self.pending.swap(true, Ordering::Relaxed) {
                return;
            }
            let weak = Arc::downgrade(&self.pending);
            let shell = _shell.clone();
            let spawned = std::thread::Builder::new()
                .name("gpu-buffer-trim".into())
                .spawn(move || {
                    std::thread::sleep(
                        deadline.saturating_duration_since(Instant::now()),
                    );
                    if let Some(pending) = weak.upgrade() {
                        pending.store(false, Ordering::Relaxed);
                        shell.request_redraw();
                    }
                });
            if spawned.is_err() {
                self.pending.store(false, Ordering::Relaxed);
            }
        }
    }
}

#[cfg(all(test, feature = "image", not(target_arch = "wasm32")))]
mod tests;
