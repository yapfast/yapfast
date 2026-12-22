use crate::core::{Bytes, image, time::Instant};
use crate::graphics::Shell;
use crate::image::atlas::{self, Atlas};
use crate::image::raster;
use crate::staging::Belt;

use std::collections::VecDeque;
use std::sync::{
    Arc, Condvar, Mutex, MutexGuard,
    atomic::{AtomicBool, Ordering},
};

const BYTE_LIMIT: usize = 64 * 1024 * 1024;
const JOB_LIMIT: usize = 128;
const READY_LIMIT: usize = 16;

pub type Ticket = Arc<AtomicBool>;

fn cancelled(ticket: &Ticket) -> bool {
    ticket.load(Ordering::Relaxed)
}

pub fn cancel(ticket: &Ticket) {
    ticket.store(true, Ordering::Relaxed);
}

/// The byte budget applies to items waiting in the queue. An oversized
/// item can use an otherwise empty queue, to support large images.
struct Budget<T> {
    items: VecDeque<(usize, T)>,
    bytes: usize,
    limit: usize,
}

impl<T> Budget<T> {
    fn new(limit: usize) -> Self {
        Self {
            items: VecDeque::new(),
            bytes: 0,
            limit,
        }
    }

    fn fits(&self, bytes: usize) -> bool {
        self.items.is_empty()
            || (self.items.len() < self.limit
                && self.bytes <= BYTE_LIMIT
                && bytes <= BYTE_LIMIT.saturating_sub(self.bytes))
    }

    fn push(&mut self, bytes: usize, item: T) -> bool {
        if !self.fits(bytes) {
            return false;
        }
        self.items.push_back((bytes, item));
        self.bytes += bytes;
        true
    }

    fn pop(&mut self) -> Option<T> {
        let (bytes, item) = self.items.pop_front()?;
        self.bytes -= bytes;
        Some(item)
    }

    fn retain(&mut self, mut keep: impl FnMut(&T) -> bool) {
        self.items.retain(|(bytes, item)| {
            if keep(item) {
                true
            } else {
                self.bytes -= bytes;
                false
            }
        });
    }
}

struct State {
    jobs: Budget<Job>,
    ready: Budget<Work>,
    quit: bool,
    retry: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            jobs: Budget::new(JOB_LIMIT),
            ready: Budget::new(READY_LIMIT),
            quit: false,
            retry: false,
        }
    }
}

#[derive(Default)]
struct Mailbox {
    state: Mutex<State>,
    changed: Condvar,
}

impl Mailbox {
    fn enqueue(&self, job: Job) -> bool {
        let mut state = self.state.lock().expect("image work");
        let accepted = !state.quit && state.jobs.push(job.bytes(), job);
        if accepted {
            self.changed.notify_one();
        } else {
            state.retry = true;
        }
        accepted
    }

    /// Waits for a change, and gives the worker's upload buffers back once
    /// no upload has used them for a while.
    fn wait<'a>(
        &'a self,
        state: MutexGuard<'a, State>,
        belt: &mut Belt,
    ) -> MutexGuard<'a, State> {
        let Some(deadline) = belt.trim_idle() else {
            return self.changed.wait(state).expect("image work");
        };
        let left = deadline.saturating_duration_since(Instant::now());
        let (state, waited) =
            self.changed.wait_timeout(state, left).expect("image work");
        if !waited.timed_out() {
            return state;
        }
        // Free the buffers without holding up the window's thread.
        drop(state);
        let _ = belt.trim_idle();
        self.state.lock().expect("image work")
    }

    fn next(&self, belt: &mut Belt) -> Option<Job> {
        let mut state = self.state.lock().expect("image work");
        loop {
            if state.quit {
                return None;
            }
            if let Some(job) = state.jobs.pop() {
                return Some(job);
            }
            state = self.wait(state, belt);
        }
    }

    fn publish(
        &self,
        work: Work,
        bytes: usize,
        shell: &Shell,
        layout: bool,
        belt: &mut Belt,
    ) {
        let mut state = self.state.lock().expect("image work");
        while !state.quit
            && !cancelled(&work.ticket)
            && !state.ready.fits(bytes)
        {
            state = self.wait(state, belt);
        }
        if state.quit {
            return;
        }
        if !cancelled(&work.ticket) {
            assert!(state.ready.push(bytes, work));
        }
        let retry = std::mem::take(&mut state.retry);
        drop(state);
        if layout || retry {
            shell.invalidate_layout();
        } else {
            shell.request_redraw();
        }
    }

    fn receive(&self) -> Option<Work> {
        let mut state = self.state.lock().expect("image work");
        let work = state.ready.pop()?;
        self.changed.notify_one();
        Some(work)
    }

    fn prune(&self, shell: &Shell) {
        let mut state = self.state.lock().expect("image work");
        state.jobs.retain(|job| !cancelled(&job.ticket));
        state.ready.retain(|work| !cancelled(&work.ticket));
        let retry = std::mem::take(&mut state.retry);
        drop(state);
        self.changed.notify_all();
        if retry {
            shell.invalidate_layout();
        }
    }

    fn quit(&self) {
        let mut state = self.state.lock().expect("image work");
        state.quit = true;
        state.jobs.retain(|_| false);
        state.ready.retain(|_| false);
        self.changed.notify_all();
    }
}

pub struct Worker {
    mailbox: Arc<Mailbox>,
    shell: Shell,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Worker {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        backend: wgpu::Backend,
        texture_layout: wgpu::BindGroupLayout,
        shell: &Shell,
    ) -> Self {
        let mailbox = Arc::new(Mailbox::default());
        let instance = Instance {
            device: device.clone(),
            queue: queue.clone(),
            backend,
            texture_layout,
            shell: shell.clone(),
            mailbox: mailbox.clone(),
            belt: Belt::new(4 * 1024 * 1024),
        };
        let thread = std::thread::spawn(move || instance.run());
        Self {
            mailbox,
            shell: shell.clone(),
            thread: Some(thread),
        }
    }

    fn enqueue(&self, handle: &image::Handle, kind: Kind) -> Option<Ticket> {
        let ticket = Arc::new(AtomicBool::new(false));
        let job = Job {
            handle: handle.clone(),
            ticket: ticket.clone(),
            kind,
        };
        self.mailbox.enqueue(job).then_some(ticket)
    }

    pub fn load(&self, handle: &image::Handle) -> Option<Ticket> {
        self.enqueue(handle, Kind::Load)
    }

    pub fn upload(
        &self,
        handle: &image::Handle,
        image: raster::Image,
    ) -> Option<Ticket> {
        self.enqueue(
            handle,
            Kind::Upload {
                width: image.width(),
                height: image.height(),
                rgba: image.into_raw(),
            },
        )
    }

    pub fn prune(&self) {
        self.mailbox.prune(&self.shell);
    }

    pub fn try_recv(&self) -> Option<Work> {
        self.mailbox.receive()
    }

    pub fn quit(&mut self) {
        self.mailbox.quit();
        let _ = self.thread.take().map(std::thread::JoinHandle::join);
    }
}

struct Job {
    handle: image::Handle,
    ticket: Ticket,
    kind: Kind,
}

enum Kind {
    Load,
    Upload {
        width: u32,
        height: u32,
        rgba: Bytes,
    },
}

fn handle_bytes(handle: &image::Handle) -> usize {
    match handle {
        image::Handle::Path(_, path) => {
            path.as_os_str().as_encoded_bytes().len()
        }
        image::Handle::Bytes(_, bytes)
        | image::Handle::Rgba { pixels: bytes, .. } => bytes.len(),
    }
}

impl Job {
    fn bytes(&self) -> usize {
        let handle_size = handle_bytes(&self.handle);
        match (&self.kind, &self.handle) {
            (Kind::Upload { rgba, .. }, image::Handle::Rgba { pixels, .. })
                if rgba.as_ptr() == pixels.as_ptr()
                    && rgba.len() == pixels.len() =>
            {
                handle_size
            }
            (Kind::Upload { rgba, .. }, _) => {
                handle_size.saturating_add(rgba.len())
            }
            (Kind::Load, _) => handle_size,
        }
    }
}

pub struct Work {
    pub handle: image::Handle,
    pub ticket: Ticket,
    pub result: Result<(atlas::Entry, Arc<wgpu::BindGroup>), image::Error>,
}

struct Instance {
    device: wgpu::Device,
    queue: wgpu::Queue,
    backend: wgpu::Backend,
    texture_layout: wgpu::BindGroupLayout,
    shell: Shell,
    mailbox: Arc<Mailbox>,
    belt: Belt,
}

impl Instance {
    fn run(mut self) {
        while let Some(job) = self.mailbox.next(&mut self.belt) {
            let Job {
                handle,
                ticket,
                kind,
            } = job;
            let layout = matches!(&kind, Kind::Load);
            if cancelled(&ticket) {
                continue;
            }
            let pixels = match kind {
                Kind::Load => {
                    crate::graphics::image::load(&handle).map(|image| {
                        (image.width(), image.height(), image.into_raw())
                    })
                }
                Kind::Upload {
                    width,
                    height,
                    rgba,
                } => Ok((width, height, rgba)),
            };
            if cancelled(&ticket) {
                continue;
            }
            let result = pixels.and_then(|(width, height, rgba)| {
                self.upload(width, height, &rgba)
            });
            let (result, texture_bytes) = match result {
                Ok((entry, bind_group, bytes)) => {
                    (Ok((entry, bind_group)), bytes)
                }
                Err(error) => (Err(error), 0),
            };
            let bytes = handle_bytes(&handle).saturating_add(texture_bytes);
            self.mailbox.publish(
                Work {
                    handle,
                    ticket,
                    result,
                },
                bytes,
                &self.shell,
                layout,
                &mut self.belt,
            );
        }
    }

    fn upload(
        &mut self,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<(atlas::Entry, Arc<wgpu::BindGroup>, usize), image::Error> {
        if width == 0 || height == 0 {
            return Err(image::Error::Empty);
        }
        let mut encoder = self.device.create_command_encoder(
            &wgpu::CommandEncoderDescriptor {
                label: Some("raster image upload"),
            },
        );
        let mut atlas = Atlas::with_size(
            self.backend,
            self.texture_layout.clone(),
            width.max(height),
        );
        let entry = atlas
            .upload(
                &self.device,
                &mut encoder,
                &mut self.belt,
                width,
                height,
                rgba,
            )
            .ok_or(image::Error::OutOfMemory)?;
        self.belt.finish();
        let submission = self.queue.submit([encoder.finish()]);
        self.belt.recall();
        let _ = self
            .device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: None,
            })
            .map_err(|_| image::Error::OutOfMemory)?;
        Ok((entry, atlas.bind_group().clone(), atlas.texture_bytes()))
    }
}

#[cfg(test)]
mod tests;
