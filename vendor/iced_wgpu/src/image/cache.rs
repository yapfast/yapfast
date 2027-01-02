use crate::core::{self, Size};
use crate::graphics::Shell;
use crate::image::atlas::{self, Atlas};

#[cfg(all(feature = "image", not(target_arch = "wasm32")))]
use worker::Worker;

#[cfg(feature = "image")]
use std::collections::HashMap;

use std::sync::Arc;

#[cfg(feature = "image")]
const MAX_SYNC_SIZE: usize = 3840 * 2160 * 4 + 1;

#[cfg(all(feature = "image", not(target_arch = "wasm32")))]
fn large_rgba(handle: &core::image::Handle) -> bool {
    matches!(handle, core::image::Handle::Rgba { pixels, .. } if pixels.len() >= MAX_SYNC_SIZE)
}

pub struct Cache {
    atlas: Atlas,
    #[cfg(feature = "image")]
    raster: Raster,
    #[cfg(feature = "image")]
    pub(crate) video: super::video::Cache,
    #[cfg(feature = "svg")]
    vector: crate::image::vector::Cache,
    #[cfg(all(feature = "image", not(target_arch = "wasm32")))]
    worker: Worker,
}

impl Cache {
    pub fn new(
        _device: &wgpu::Device,
        _queue: &wgpu::Queue,
        backend: wgpu::Backend,
        layout: wgpu::BindGroupLayout,
        _shell: &Shell,
    ) -> Self {
        #[cfg(all(feature = "image", not(target_arch = "wasm32")))]
        let worker =
            Worker::new(_device, _queue, backend, layout.clone(), _shell);

        Self {
            #[cfg(feature = "image")]
            video: super::video::Cache::new(backend, layout.clone()),
            atlas: Atlas::new(backend, layout),
            #[cfg(feature = "image")]
            raster: Raster {
                cache: crate::image::raster::Cache::default(),
                pending: HashMap::new(),
                belt: crate::staging::Belt::new(2 * 1024 * 1024),
            },
            #[cfg(feature = "svg")]
            vector: crate::image::vector::Cache::default(),
            #[cfg(all(feature = "image", not(target_arch = "wasm32")))]
            worker,
        }
    }

    #[cfg(feature = "image")]
    pub fn allocate_image(
        &mut self,
        handle: &core::image::Handle,
        callback: impl FnOnce(Result<core::image::Allocation, core::image::Error>)
        + Send
        + 'static,
    ) {
        use crate::image::raster::Memory;

        self.receive();
        let callback = Box::new(callback);

        if let Some(pending) = self.raster.pending.get_mut(&handle.id()) {
            pending.callbacks.push(callback);
            return;
        }

        if let Some(Memory::Device {
            allocation, entry, ..
        }) = self.raster.cache.get_mut(handle)
        {
            if let Some(allocation) = allocation
                .as_ref()
                .and_then(core::image::Allocation::upgrade)
            {
                callback(Ok(allocation));
                return;
            }

            #[allow(unsafe_code)]
            let new = unsafe { core::image::allocate(handle, entry.size()) };
            *allocation = Some(new.downgrade());
            callback(Ok(new));

            return;
        }

        #[cfg(not(target_arch = "wasm32"))]
        if let Some(ticket) = self.worker.load(handle) {
            let mut pending = Pending::new(ticket, false);
            pending.callbacks.push(callback);
            let _ = self.raster.pending.insert(handle.id(), pending);
            return;
        }
        callback(Err(core::image::Error::OutOfMemory));
    }

    #[cfg(feature = "image")]
    pub fn load_image(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        handle: &core::image::Handle,
    ) -> Result<core::image::Allocation, core::image::Error> {
        let pending = self.raster.pending.remove(&handle.id());
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(pending) = &pending {
            worker::cancel(&pending.ticket);
            self.worker.prune();
        }
        let result = self.load_image_now(device, queue, handle);
        if let Some(pending) = pending {
            for callback in pending.callbacks {
                callback(result.clone());
            }
        }
        result
    }

    #[cfg(feature = "image")]
    fn load_image_now(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        handle: &core::image::Handle,
    ) -> Result<core::image::Allocation, core::image::Error> {
        use crate::image::raster::Memory;

        if !self.raster.cache.contains(handle) {
            self.raster.cache.insert(handle, Memory::load(handle));
        }

        match self.raster.cache.get_mut(handle).unwrap() {
            Memory::Host(image) => {
                let mut encoder = device.create_command_encoder(
                    &wgpu::CommandEncoderDescriptor {
                        label: Some("raster image upload"),
                    },
                );

                let entry = self.atlas.upload(
                    device,
                    &mut encoder,
                    &mut self.raster.belt,
                    image.width(),
                    image.height(),
                    image,
                );

                self.raster.belt.finish();
                let submission = queue.submit([encoder.finish()]);
                self.raster.belt.recall();

                let Some(entry) = entry else {
                    return Err(core::image::Error::OutOfMemory);
                };

                let _ = device.poll(wgpu::PollType::Wait {
                    submission_index: Some(submission),
                    timeout: None,
                });

                #[allow(unsafe_code)]
                let allocation = unsafe {
                    core::image::allocate(
                        handle,
                        Size::new(image.width(), image.height()),
                    )
                };

                self.raster.cache.insert(
                    handle,
                    Memory::Device {
                        entry,
                        bind_group: None,
                        allocation: Some(allocation.downgrade()),
                    },
                );

                Ok(allocation)
            }
            Memory::Device {
                entry, allocation, ..
            } => {
                if let Some(allocation) = allocation
                    .as_ref()
                    .and_then(core::image::Allocation::upgrade)
                {
                    return Ok(allocation);
                }

                #[allow(unsafe_code)]
                let new =
                    unsafe { core::image::allocate(handle, entry.size()) };

                *allocation = Some(new.downgrade());

                Ok(new)
            }
            Memory::Error(error) => Err(error.clone()),
        }
    }

    #[cfg(feature = "image")]
    pub fn measure_image(
        &mut self,
        handle: &core::image::Handle,
    ) -> Option<Size<u32>> {
        self.receive();

        // The pixels already belong to the handle. Large raw images go
        // straight to the worker, so measuring one must not pin its data
        // in the raster cache while admission is deferred.
        #[cfg(not(target_arch = "wasm32"))]
        if large_rgba(handle) && !self.raster.cache.contains(handle) {
            if let Some(pending) = self.raster.pending.get_mut(&handle.id()) {
                pending.observe(false);
            }
            return Some(
                crate::image::raster::Memory::load(handle).dimensions(),
            );
        }

        let image = load_image(
            &mut self.raster.cache,
            &mut self.raster.pending,
            #[cfg(not(target_arch = "wasm32"))]
            &self.worker,
            handle,
            false,
        )?;

        Some(image.dimensions())
    }

    #[cfg(feature = "svg")]
    pub fn measure_svg(&mut self, handle: &core::svg::Handle) -> Size<u32> {
        // TODO: Concurrency
        self.vector.load(handle).viewport_dimensions()
    }

    #[cfg(feature = "image")]
    pub fn upload_raster(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        belt: &mut crate::staging::Belt,
        handle: &core::image::Handle,
    ) -> Option<(&atlas::Entry, &Arc<wgpu::BindGroup>)> {
        use crate::image::raster::Memory;

        self.receive();

        #[cfg(not(target_arch = "wasm32"))]
        if large_rgba(handle) && !self.raster.cache.contains(handle) {
            if let Some(pending) = self.raster.pending.get_mut(&handle.id()) {
                pending.observe(true);
            } else {
                match crate::graphics::image::load(handle) {
                    Ok(image) => {
                        if let Some(ticket) = self.worker.upload(handle, image)
                        {
                            let _ = self.raster.pending.insert(
                                handle.id(),
                                Pending::new(ticket, true),
                            );
                        }
                    }
                    Err(error) => {
                        self.raster.cache.insert(handle, Memory::Error(error))
                    }
                }
            }
            return None;
        }

        let memory = load_image(
            &mut self.raster.cache,
            &mut self.raster.pending,
            #[cfg(not(target_arch = "wasm32"))]
            &self.worker,
            handle,
            true,
        )?;

        if let Memory::Device {
            entry, bind_group, ..
        } = memory
        {
            return Some((
                entry,
                bind_group.as_ref().unwrap_or_else(|| self.atlas.bind_group()),
            ));
        }

        // A pending explicit allocation or large upload owns the next
        // result. Do not upload the same handle into a second texture.
        if self.raster.pending.contains_key(&handle.id()) {
            return None;
        }

        let image = memory.host()?;

        // Yapfast port: images above this size go to the upload worker;
        // smaller ones upload in the frame that draws them.
        // TODO: Concurrent Wasm support
        if image.len() < MAX_SYNC_SIZE || cfg!(target_arch = "wasm32") {
            let entry = self.atlas.upload(
                device,
                encoder,
                belt,
                image.width(),
                image.height(),
                &image,
            )?;

            *memory = Memory::Device {
                entry,
                bind_group: None,
                allocation: None,
            };

            if let Memory::Device { entry, .. } = memory {
                return Some((entry, self.atlas.bind_group()));
            }
        }

        #[cfg(not(target_arch = "wasm32"))]
        if !self.raster.pending.contains_key(&handle.id())
            && let Some(ticket) = self.worker.upload(handle, image)
        {
            let _ = self
                .raster
                .pending
                .insert(handle.id(), Pending::new(ticket, true));
        }

        None
    }

    #[cfg(feature = "image")]
    pub fn upload_video(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        belt: &mut crate::staging::Belt,
        source: usize,
        frame: &core::image::Handle,
    ) -> Option<(&atlas::Entry, &Arc<wgpu::BindGroup>)> {
        if let core::image::Handle::Rgba { width, height, .. } = frame {
            let limit = device.limits().max_texture_dimension_2d;
            if *width > limit || *height > limit {
                return self.upload_raster(device, encoder, belt, frame);
            }
        }
        self.video.upload(device, encoder, belt, source, frame)
    }

    #[cfg(feature = "svg")]
    pub fn upload_vector(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        belt: &mut crate::staging::Belt,
        handle: &core::svg::Handle,
        color: Option<core::Color>,
        size: Size,
        scale: f32,
    ) -> Option<(&atlas::Entry, &Arc<wgpu::BindGroup>)> {
        // TODO: Concurrency
        self.vector
            .upload(
                device,
                encoder,
                belt,
                handle,
                color,
                size,
                scale,
                &mut self.atlas,
            )
            .map(|entry| (entry, self.atlas.bind_group()))
    }

    pub fn trim(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        _frame_belt: &mut crate::staging::Belt,
    ) {
        #[cfg(feature = "image")]
        {
            if let Some(deadline) = self.raster.belt.trim_idle() {
                _frame_belt.request_trim(deadline);
            }
            self.video.trim();
            #[cfg(not(target_arch = "wasm32"))]
            {
                let mut cancelled = false;
                self.raster.pending.retain(|id, pending| {
                    if pending.obsolete() {
                        worker::cancel(&pending.ticket);
                        self.raster.cache.forget_host(id);
                        cancelled = true;
                        false
                    } else {
                        true
                    }
                });
                if cancelled {
                    self.worker.prune();
                }
            }
            self.receive();
            self.raster.cache.trim(&mut self.atlas, drop);
        }

        #[cfg(feature = "svg")]
        self.vector.trim(&mut self.atlas); // TODO: Concurrency

        self.atlas.trim(device, encoder);
    }

    #[cfg(feature = "image")]
    fn receive(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        while let Some(work) = self.worker.try_recv() {
            use crate::image::raster::Memory;
            let worker::Work {
                handle,
                ticket,
                result,
            } = work;
            let id = handle.id();
            if !self
                .raster
                .pending
                .get(&id)
                .is_some_and(|pending| Arc::ptr_eq(&pending.ticket, &ticket))
            {
                continue;
            }
            let pending =
                self.raster.pending.remove(&id).expect("pending image");
            match result {
                Ok((entry, bind_group)) => {
                    let allocation = if !pending.callbacks.is_empty() {
                        #[allow(unsafe_code)]
                        let allocation = unsafe {
                            core::image::allocate(&handle, entry.size())
                        };

                        let reference = allocation.downgrade();

                        for callback in pending.callbacks {
                            callback(Ok(allocation.clone()));
                        }

                        Some(reference)
                    } else {
                        None
                    };

                    self.raster.cache.insert(
                        &handle,
                        Memory::Device {
                            entry,
                            bind_group: Some(bind_group),
                            allocation,
                        },
                    );
                }
                Err(error) => {
                    for callback in pending.callbacks {
                        callback(Err(error.clone()));
                    }

                    self.raster.cache.insert(&handle, Memory::Error(error));
                }
            }
        }
    }
}

#[cfg(all(feature = "image", not(target_arch = "wasm32")))]
impl Drop for Cache {
    fn drop(&mut self) {
        for pending in self.raster.pending.values() {
            worker::cancel(&pending.ticket);
        }
        self.worker.quit();
        for (_, pending) in self.raster.pending.drain() {
            for callback in pending.callbacks {
                callback(Err(core::image::Error::Unsupported));
            }
        }
    }
}

#[cfg(feature = "image")]
struct Raster {
    cache: crate::image::raster::Cache,
    pending: HashMap<core::image::Id, Pending>,
    belt: crate::staging::Belt,
}

#[cfg(feature = "image")]
type Callback =
    Box<dyn FnOnce(Result<core::image::Allocation, core::image::Error>) + Send>;

#[cfg(feature = "image")]
struct Pending {
    #[cfg(not(target_arch = "wasm32"))]
    ticket: worker::Ticket,
    callbacks: Vec<Callback>,
    visible: bool,
    seen: bool,
}

#[cfg(feature = "image")]
impl Pending {
    #[cfg(not(target_arch = "wasm32"))]
    fn new(ticket: worker::Ticket, visible: bool) -> Self {
        Self {
            ticket,
            callbacks: Vec::new(),
            visible,
            seen: true,
        }
    }

    fn observe(&mut self, visible: bool) {
        self.visible |= visible;
        self.seen = true;
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn obsolete(&mut self) -> bool {
        let seen = std::mem::take(&mut self.seen);
        // A layout-only request may have no drawable bounds until its
        // measurement arrives. Explicit allocation callbacks must finish.
        self.visible && !seen && self.callbacks.is_empty()
    }
}

#[cfg(feature = "image")]
fn load_image<'a>(
    cache: &'a mut crate::image::raster::Cache,
    pending: &mut HashMap<core::image::Id, Pending>,
    #[cfg(not(target_arch = "wasm32"))] worker: &Worker,
    handle: &core::image::Handle,
    visible: bool,
) -> Option<&'a mut crate::image::raster::Memory> {
    use crate::image::raster::Memory;

    if let Some(pending) = pending.get_mut(&handle.id()) {
        pending.observe(visible);
    } else if !cache.contains(handle) {
        if cfg!(target_arch = "wasm32") {
            // TODO: Concurrent support for Wasm
            cache.insert(handle, Memory::load(handle));
        } else if let core::image::Handle::Rgba { .. } = handle {
            // Load RGBA handles synchronously, since it's very cheap
            cache.insert(handle, Memory::load(handle));
        } else {
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(ticket) = worker.load(handle) {
                let _ =
                    pending.insert(handle.id(), Pending::new(ticket, visible));
            }
        }
    }

    cache.get_mut(handle)
}

#[cfg(all(feature = "image", not(target_arch = "wasm32")))]
mod worker;

#[cfg(all(test, feature = "image", not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    #[test]
    fn only_unseen_draw_requests_without_callbacks_are_cancelled() {
        let ticket = || Arc::new(AtomicBool::new(false));
        let mut layout = Pending::new(ticket(), false);
        assert!(!layout.obsolete());
        assert!(!layout.obsolete());
        layout.observe(true);
        assert!(!layout.obsolete());
        assert!(layout.obsolete());

        let mut explicit = Pending::new(ticket(), true);
        explicit.callbacks.push(Box::new(|_| {}));
        assert!(!explicit.obsolete());
        assert!(!explicit.obsolete());
        explicit.callbacks.clear();
        assert!(explicit.obsolete());
    }
}
