pub mod entry;

mod allocation;
mod allocator;
mod layer;

pub use allocation::Allocation;
pub use entry::Entry;
pub use layer::Layer;

use allocator::Allocator;

pub const DEFAULT_SIZE: u32 = 2048;
pub const MAX_SIZE: u32 = 2048;

use crate::core::Size;
use crate::core::time::{Duration, Instant};
use crate::graphics::color;

use std::sync::Arc;

#[derive(Debug)]
pub struct Atlas {
    size: u32,
    backend: wgpu::Backend,
    backing: Option<Backing>,
    texture_layout: wgpu::BindGroupLayout,
    layers: Vec<Layer>,
    last_resize: Instant,
}

#[derive(Debug)]
struct Backing {
    texture: wgpu::Texture,
    bind_group: Arc<wgpu::BindGroup>,
}

impl Atlas {
    pub fn new(
        backend: wgpu::Backend,
        texture_layout: wgpu::BindGroupLayout,
    ) -> Self {
        Self::with_size(backend, texture_layout, DEFAULT_SIZE)
    }

    pub fn with_size(
        backend: wgpu::Backend,
        texture_layout: wgpu::BindGroupLayout,
        size: u32,
    ) -> Self {
        let size = size.min(MAX_SIZE);

        let layers = match backend {
            // On the GL backend we start with 2 layers, to help wgpu figure
            // out that this texture is `GL_TEXTURE_2D_ARRAY` rather than `GL_TEXTURE_2D`
            // https://github.com/gfx-rs/wgpu/blob/004e3efe84a320d9331371ed31fa50baa2414911/wgpu-hal/src/gles/mod.rs#L371
            wgpu::Backend::Gl => vec![Layer::Empty, Layer::Empty],
            _ => vec![Layer::Empty],
        };

        Atlas {
            size,
            backend,
            backing: None,
            texture_layout,
            layers,
            last_resize: Instant::now(),
        }
    }

    pub fn bind_group(&self) -> &Arc<wgpu::BindGroup> {
        &self.backing.as_ref().expect("Uploaded atlas entry").bind_group
    }

    #[cfg(all(feature = "image", not(target_arch = "wasm32")))]
    pub(super) fn texture_bytes(&self) -> usize {
        let Some(backing) = &self.backing else {
            return 0;
        };
        let size = backing.texture.size();
        (size.width as usize)
            .saturating_mul(size.height as usize)
            .saturating_mul(size.depth_or_array_layers as usize)
            .saturating_mul(4)
    }

    pub fn upload(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        belt: &mut wgpu::util::StagingBelt,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> Option<Entry> {
        let entry = {
            let current_size = self.layers.len();
            let entry = self.allocate(width, height)?;

            // Yapfast port: allocate the GPU texture on the first upload,
            // at the number of layers this image actually needs.
            if self.backing.is_none() || self.layers.len() > current_size {
                self.resize(device, encoder, current_size);
            }

            entry
        };

        log::debug!("Allocated atlas entry: {entry:?}");

        match &entry {
            Entry::Contiguous(allocation) => {
                self.upload_allocation(
                    pixels, width, 0, allocation, device, encoder, belt,
                );
            }
            Entry::Fragmented { fragments, .. } => {
                for fragment in fragments {
                    let (x, y) = fragment.position;
                    let offset = 4 * (y * width + x) as usize;

                    self.upload_allocation(
                        pixels,
                        width,
                        offset,
                        &fragment.allocation,
                        device,
                        encoder,
                        belt,
                    );
                }
            }
        }

        if log::log_enabled!(log::Level::Debug) {
            log::debug!(
                "Atlas layers: {} (busy: {}, allocations: {})",
                self.layers.len(),
                self.layers.iter().filter(|layer| !layer.is_empty()).count(),
                self.layers.iter().map(Layer::allocations).sum::<usize>(),
            );
        }

        Some(entry)
    }

    pub fn remove(&mut self, entry: &Entry) {
        log::debug!("Removing atlas entry: {entry:?}");

        match entry {
            Entry::Contiguous(allocation) => {
                self.deallocate(allocation);
            }
            Entry::Fragmented { fragments, .. } => {
                for fragment in fragments {
                    self.deallocate(&fragment.allocation);
                }
            }
        }
    }

    // Yapfast port: reclaim trailing empty layers without changing the
    // indices of any live entries. Keep room for new images and avoid
    // repeatedly resizing while a stream or a scrolling list fills the atlas.
    pub fn trim(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
    ) {
        if let Some(keep) = layers_to_keep(self.backend, &self.layers)
            && self.last_resize.elapsed() >= Duration::from_secs(2)
        {
            self.layers.truncate(keep);
            self.resize(device, encoder, keep);
        }
    }

    fn allocate(&mut self, width: u32, height: u32) -> Option<Entry> {
        // Allocate one layer if texture fits perfectly
        if width == self.size && height == self.size {
            let mut empty_layers = self
                .layers
                .iter_mut()
                .enumerate()
                .filter(|(_, layer)| layer.is_empty());

            if let Some((i, layer)) = empty_layers.next() {
                *layer = Layer::Full;

                return Some(Entry::Contiguous(Allocation::Full {
                    layer: i,
                    size: self.size,
                }));
            }

            self.layers.push(Layer::Full);

            return Some(Entry::Contiguous(Allocation::Full {
                layer: self.layers.len() - 1,
                size: self.size,
            }));
        }

        // Split big textures across multiple layers
        if width > self.size || height > self.size {
            let mut fragments = Vec::new();
            let mut y = 0;

            while y < height {
                let height = std::cmp::min(height - y, self.size);
                let mut x = 0;

                while x < width {
                    let width = std::cmp::min(width - x, self.size);

                    let allocation = self.allocate(width, height)?;

                    if let Entry::Contiguous(allocation) = allocation {
                        fragments.push(entry::Fragment {
                            position: (x, y),
                            allocation,
                        });
                    }

                    x += width;
                }

                y += height;
            }

            return Some(Entry::Fragmented {
                size: Size::new(width, height),
                fragments,
            });
        }

        // Try allocating on an existing layer
        for (i, layer) in self.layers.iter_mut().enumerate() {
            match layer {
                Layer::Empty => {
                    let mut allocator = Allocator::new(self.size);

                    if let Some(region) = allocator.allocate(width, height) {
                        *layer = Layer::Busy(allocator);

                        return Some(Entry::Contiguous(Allocation::Partial {
                            region,
                            layer: i,
                            atlas_size: self.size,
                        }));
                    }
                }
                Layer::Busy(allocator) => {
                    if let Some(region) = allocator.allocate(width, height) {
                        return Some(Entry::Contiguous(Allocation::Partial {
                            region,
                            layer: i,
                            atlas_size: self.size,
                        }));
                    }
                }
                Layer::Full => {}
            }
        }

        // Create new layer with atlas allocator
        let mut allocator = Allocator::new(self.size);

        if let Some(region) = allocator.allocate(width, height) {
            self.layers.push(Layer::Busy(allocator));

            return Some(Entry::Contiguous(Allocation::Partial {
                region,
                layer: self.layers.len() - 1,
                atlas_size: self.size,
            }));
        }

        // We ran out of memory (?)
        None
    }

    fn deallocate(&mut self, allocation: &Allocation) {
        log::debug!("Deallocating atlas: {allocation:?}");

        match allocation {
            Allocation::Texture(_) => {
                unreachable!("Standalone texture is not in the atlas")
            }
            Allocation::Full { layer, .. } => {
                self.layers[*layer] = Layer::Empty;
            }
            Allocation::Partial { layer, region, .. } => {
                let layer = &mut self.layers[*layer];

                if let Layer::Busy(allocator) = layer {
                    allocator.deallocate(region);

                    if allocator.is_empty() {
                        *layer = Layer::Empty;
                    }
                }
            }
        }
    }

    fn upload_allocation(
        &self,
        pixels: &[u8],
        image_width: u32,
        offset: usize,
        allocation: &Allocation,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        belt: &mut wgpu::util::StagingBelt,
    ) {
        let (x, y) = allocation.position();
        let Size { width, height } = allocation.size();
        let layer = allocation.layer();
        let padding = allocation.padding();

        // It is a webgpu requirement that:
        //   BufferCopyView.layout.bytes_per_row % wgpu::COPY_BYTES_PER_ROW_ALIGNMENT == 0
        // So we calculate bytes_per_row by rounding width up to the next
        // multiple of wgpu::COPY_BYTES_PER_ROW_ALIGNMENT.
        let bytes_per_row = (4 * (width + padding.width * 2))
            .next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            as usize;
        let total_bytes =
            bytes_per_row * (height + padding.height * 2) as usize;

        let buffer_slice = belt.allocate(
            wgpu::BufferSize::new(total_bytes as u64).unwrap(),
            wgpu::BufferSize::new(8 * 4).unwrap(),
            device,
        );

        const PIXEL: usize = 4;

        let mut fragment = buffer_slice.get_mapped_range_mut();
        let w = width as usize;
        let h = height as usize;
        let pad_w = padding.width as usize;
        let pad_h = padding.height as usize;
        let stride = PIXEL * w;

        // Copy image rows
        for row in 0..h {
            let src = offset + row * PIXEL * image_width as usize;
            let dst = (row + pad_h) * bytes_per_row;

            fragment[dst + PIXEL * pad_w..dst + PIXEL * pad_w + stride]
                .copy_from_slice(&pixels[src..src + stride]);

            // Add padding to the sides, if needed
            for i in 0..pad_w {
                fragment[dst + PIXEL * i..dst + PIXEL * (i + 1)]
                    .copy_from_slice(&pixels[src..src + PIXEL]);

                fragment[dst + stride + PIXEL * (pad_w + i)
                    ..dst + stride + PIXEL * (pad_w + i + 1)]
                    .copy_from_slice(
                        &pixels[src + stride - PIXEL..src + stride],
                    );
            }
        }

        // Add padding on top and bottom
        for row in 0..pad_h {
            let dst_top = row * bytes_per_row;
            let dst_bottom = (pad_h + h + row) * bytes_per_row;
            let src_top = offset;
            let src_bottom = offset + (h - 1) * PIXEL * image_width as usize;

            // Top
            fragment[dst_top + PIXEL * pad_w..dst_top + PIXEL * (pad_w + w)]
                .copy_from_slice(&pixels[src_top..src_top + PIXEL * w]);

            // Bottom
            fragment
                [dst_bottom + PIXEL * pad_w..dst_bottom + PIXEL * (pad_w + w)]
                .copy_from_slice(&pixels[src_bottom..src_bottom + PIXEL * w]);

            // Corners
            for i in 0..pad_w {
                // Top left
                fragment[dst_top + PIXEL * i..dst_top + PIXEL * (i + 1)]
                    .copy_from_slice(&pixels[offset..offset + PIXEL]);

                // Top right
                fragment[dst_top + PIXEL * (w + pad_w + i)
                    ..dst_top + PIXEL * (w + pad_w + i + 1)]
                    .copy_from_slice(
                        &pixels[offset + PIXEL * (w - 1)..offset + PIXEL * w],
                    );

                // Bottom left
                fragment[dst_bottom + PIXEL * i..dst_bottom + PIXEL * (i + 1)]
                    .copy_from_slice(&pixels[src_bottom..src_bottom + PIXEL]);

                // Bottom right
                fragment[dst_bottom + PIXEL * (w + pad_w + i)
                    ..dst_bottom + PIXEL * (w + pad_w + i + 1)]
                    .copy_from_slice(
                        &pixels[src_bottom + PIXEL * (w - 1)
                            ..src_bottom + PIXEL * w],
                    );
            }
        }

        // Copy actual image
        encoder.copy_buffer_to_texture(
            wgpu::TexelCopyBufferInfo {
                buffer: buffer_slice.buffer(),
                layout: wgpu::TexelCopyBufferLayout {
                    offset: buffer_slice.offset(),
                    bytes_per_row: Some(bytes_per_row as u32),
                    rows_per_image: Some(height + padding.height * 2),
                },
            },
            wgpu::TexelCopyTextureInfo {
                texture: &self.backing.as_ref().expect("Atlas texture").texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: x - padding.width,
                    y: y - padding.height,
                    z: layer as u32,
                },
                aspect: wgpu::TextureAspect::default(),
            },
            wgpu::Extent3d {
                width: width + padding.width * 2,
                height: height + padding.height * 2,
                depth_or_array_layers: 1,
            },
        );
    }

    fn resize(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        copy_layers: usize,
    ) {
        // On the GL backend if layers.len() is a multiple of 6 we need to help wgpu figure out that this texture
        // is still a `GL_TEXTURE_2D_ARRAY` rather than `GL_TEXTURE_CUBE_MAP` or `GL_TEXTURE_CUBE_ARRAY`.
        // This will over-allocate some unused memory on GL, but it's better than not being able to
        // grow the atlas past multiples of 6!
        // https://github.com/gfx-rs/wgpu/blob/004e3efe84a320d9331371ed31fa50baa2414911/wgpu-hal/src/gles/mod.rs#L371
        let depth_or_array_layers = match self.backend {
            wgpu::Backend::Gl if self.layers.len().is_multiple_of(6) => {
                self.layers.len() as u32 + 1
            }
            _ => self.layers.len() as u32,
        };

        let new_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("iced_wgpu::image texture atlas"),
            size: wgpu::Extent3d {
                width: self.size,
                height: self.size,
                depth_or_array_layers,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: if color::GAMMA_CORRECTION {
                wgpu::TextureFormat::Rgba8UnormSrgb
            } else {
                wgpu::TextureFormat::Rgba8Unorm
            },
            usage: wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });

        if let Some(old) = &self.backing {
            for (i, layer) in self.layers.iter().take(copy_layers).enumerate() {
                if layer.is_empty() {
                    continue;
                }
                encoder.copy_texture_to_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &old.texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d {
                            x: 0,
                            y: 0,
                            z: i as u32,
                        },
                        aspect: wgpu::TextureAspect::default(),
                    },
                    wgpu::TexelCopyTextureInfo {
                        texture: &new_texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d {
                            x: 0,
                            y: 0,
                            z: i as u32,
                        },
                        aspect: wgpu::TextureAspect::default(),
                    },
                    wgpu::Extent3d {
                        width: self.size,
                        height: self.size,
                        depth_or_array_layers: 1,
                    },
                );
            }
        }

        let texture_view =
            new_texture.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                ..Default::default()
            });

        let bind_group =
            Arc::new(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("iced_wgpu::image texture atlas bind group"),
                layout: &self.texture_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(
                        &texture_view,
                    ),
                }],
            }));
        self.backing = Some(Backing { texture: new_texture, bind_group });
        self.last_resize = Instant::now();
    }
}

fn layers_to_keep(backend: wgpu::Backend, layers: &[Layer]) -> Option<usize> {
    let minimum = if backend == wgpu::Backend::Gl { 2 } else { 1 };
    let used = layers.iter().rposition(|layer| !layer.is_empty());
    let Some(last) = used else {
        return (layers.len() > minimum).then_some(minimum);
    };

    // Leave one spare layer after the last live allocation. Copying the live
    // layers is worthwhile only if at least four layers and half the atlas
    // can be released.
    let keep = (last + 2).max(minimum);
    (layers.len().saturating_sub(keep) >= 4 && keep <= layers.len() / 2)
        .then_some(keep)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_atlas_keeps_the_backend_minimum() {
        let layers = [Layer::Empty, Layer::Empty, Layer::Empty];
        assert_eq!(layers_to_keep(wgpu::Backend::Dx12, &layers), Some(1));
        assert_eq!(layers_to_keep(wgpu::Backend::Gl, &layers), Some(2));
        assert_eq!(layers_to_keep(wgpu::Backend::Gl, &layers[..2]), None);
    }

    #[test]
    fn shrink_only_reclaims_a_large_empty_tail() {
        let mut layers = [
            Layer::Full,
            Layer::Empty,
            Layer::Empty,
            Layer::Empty,
            Layer::Empty,
            Layer::Empty,
            Layer::Empty,
            Layer::Empty,
        ];
        assert_eq!(layers_to_keep(wgpu::Backend::Dx12, &layers), Some(2));
        assert_eq!(layers_to_keep(wgpu::Backend::Dx12, &layers[..5]), None);

        layers[3] = Layer::Full;
        assert_eq!(layers_to_keep(wgpu::Backend::Dx12, &layers), None);
        layers[7] = Layer::Full;
        assert_eq!(layers_to_keep(wgpu::Backend::Dx12, &layers), None);
    }

    #[test]
    #[ignore = "requires a graphics adapter"]
    #[cfg(not(target_arch = "wasm32"))]
    fn shrinks_a_gpu_atlas_and_preserves_live_pixels() {
        use crate::graphics::futures::futures::executor::block_on;

        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::from_env()
                .unwrap_or(wgpu::Backends::PRIMARY),
            ..Default::default()
        });
        let adapter = block_on(
            instance.request_adapter(&wgpu::RequestAdapterOptions::default()),
        )
        .expect("GPU adapter");
        let (device, queue) =
            block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                memory_hints: wgpu::MemoryHints::MemoryUsage,
                ..Default::default()
            }))
            .expect("GPU device");
        let backend = adapter.get_info().backend;
        let layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: None,
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float {
                            filterable: true,
                        },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                }],
            });
        let mut atlas = Atlas::new(backend, layout);
        let mut encoder = device.create_command_encoder(&Default::default());
        let mut belt = wgpu::util::StagingBelt::new(1024 * 1024);
        let pixels = vec![0x5a; (DEFAULT_SIZE * DEFAULT_SIZE * 4) as usize];
        let live = atlas
            .upload(
                &device,
                &mut encoder,
                &mut belt,
                DEFAULT_SIZE,
                DEFAULT_SIZE,
                &pixels,
            )
            .expect("live image");

        let original_layers = atlas.layers.len();
        let discarded: Vec<_> = (0..7)
            .map(|_| {
                atlas
                    .allocate(DEFAULT_SIZE, DEFAULT_SIZE)
                    .expect("image allocation")
            })
            .collect();
        atlas.resize(&device, &mut encoder, original_layers);
        belt.finish();
        let submission = queue.submit([encoder.finish()]);
        belt.recall();
        let _ = device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: None,
            })
            .unwrap();
        drop(belt);

        for entry in &discarded {
            atlas.remove(entry);
        }
        let before = atlas_layers(&atlas);
        assert_eq!(before, 8);
        let allocation_before = device.generate_allocator_report();

        let mut encoder = device.create_command_encoder(&Default::default());
        atlas.last_resize = Instant::now();
        atlas.trim(&device, &mut encoder);
        assert_eq!(atlas_layers(&atlas), before, "resize cooldown");
        atlas.last_resize = Instant::now() - Duration::from_secs(2);
        let started = Instant::now();
        atlas.trim(&device, &mut encoder);
        let after = atlas_layers(&atlas);
        assert_eq!(after, 2);
        let submission = queue.submit([encoder.finish()]);
        let _ = device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: None,
            })
            .unwrap();
        let allocation_after = device.generate_allocator_report();
        println!(
            "{backend:?}: atlas layers {before} -> {after} (128 MiB -> 32 MiB), resize and wait {:?}",
            started.elapsed()
        );
        if let (Some(before), Some(after)) =
            (allocation_before, allocation_after)
        {
            println!(
                "GPU allocator live bytes {} -> {}; reserved bytes {} -> {}",
                before.total_allocated_bytes,
                after.total_allocated_bytes,
                before.total_reserved_bytes,
                after.total_reserved_bytes
            );
        }

        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 256,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            atlas.backing.as_ref().unwrap().texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: None,
                    rows_per_image: None,
                },
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        let submission = queue.submit([encoder.finish()]);
        let slice = readback.slice(..);
        let (sender, receiver) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            sender.send(result).unwrap()
        });
        let _ = device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: None,
            })
            .unwrap();
        receiver.recv().unwrap().unwrap();
        assert_eq!(&slice.get_mapped_range()[..4], &[0x5a; 4]);
        readback.unmap();
        atlas.remove(&live);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn atlas_layers(atlas: &Atlas) -> u32 {
        let backing = atlas.backing.as_ref().expect("atlas texture");
        backing.texture.depth_or_array_layers()
    }

    #[test]
    #[ignore = "requires a graphics adapter"]
    #[cfg(not(target_arch = "wasm32"))]
    fn creates_backing_on_first_upload() {
        use crate::graphics::futures::futures::executor::block_on;

        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::from_env()
                .unwrap_or(wgpu::Backends::PRIMARY),
            ..Default::default()
        });
        let adapter = block_on(
            instance.request_adapter(&wgpu::RequestAdapterOptions::default()),
        )
        .expect("GPU adapter");
        let (device, queue) =
            block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                memory_hints: wgpu::MemoryHints::MemoryUsage,
                ..Default::default()
            }))
            .expect("GPU device");
        let backend = adapter.get_info().backend;
        let layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: None,
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float {
                            filterable: true,
                        },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                }],
            });
        let allocated = || {
            device
                .generate_allocator_report()
                .map(|report| report.total_allocated_bytes)
        };
        let before = allocated();
        let mut atlas = Atlas::new(backend, layout);
        assert!(atlas.backing.is_none());
        assert_eq!(allocated(), before);

        let mut encoder = device.create_command_encoder(&Default::default());
        let mut belt = wgpu::util::StagingBelt::new(1024);
        let entry = atlas
            .upload(&device, &mut encoder, &mut belt, 2, 2, &[0x5a; 16])
            .expect("first upload");
        let Entry::Contiguous(allocation) = entry else {
            panic!("small image fits in one layer");
        };
        let (x, y) = allocation.position();
        belt.finish();
        let submission = queue.submit([encoder.finish()]);
        belt.recall();
        let _ = device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: None,
            })
            .unwrap();
        drop(belt);
        let backing = atlas.backing.as_ref().unwrap();
        let layers = backing.texture.depth_or_array_layers();
        assert_eq!(layers, if backend == wgpu::Backend::Gl { 2 } else { 1 });
        println!(
            "{backend:?}: empty atlas has no texture; first upload allocated {} MiB of texture",
            layers * DEFAULT_SIZE * DEFAULT_SIZE * 4 / (1024 * 1024)
        );
        if let (Some(before), Some(after)) = (before, allocated()) {
            println!(
                "GPU allocator live bytes before atlas creation and after first upload: {before} -> {after}"
            );
        }
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 256,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                origin: wgpu::Origin3d {
                    x,
                    y,
                    z: allocation.layer() as u32,
                },
                ..backing.texture.as_image_copy()
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: None,
                    rows_per_image: None,
                },
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        let submission = queue.submit([encoder.finish()]);
        let slice = readback.slice(..);
        let (sender, receiver) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            sender.send(result).unwrap()
        });
        let _ = device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: None,
            })
            .unwrap();
        receiver.recv().unwrap().unwrap();
        assert_eq!(&slice.get_mapped_range()[..4], &[0x5a; 4]);
        readback.unmap();

        if backend == wgpu::Backend::Dx12 {
            let (width, height) = (2 * DEFAULT_SIZE, DEFAULT_SIZE);
            let pixels = vec![0x5a; (width * height * 4) as usize];
            let measure_upload = |eager| {
                let start = allocated().expect("DX12 allocator report");
                let mut atlas =
                    Atlas::new(backend, atlas.texture_layout.clone());
                let mut encoder =
                    device.create_command_encoder(&Default::default());
                let mut belt = wgpu::util::StagingBelt::new(1024);
                if eager {
                    // Reproduce the old constructor's initial texture before
                    // the same upload forces the atlas to grow.
                    atlas.resize(&device, &mut encoder, 0);
                }
                let entry = atlas.upload(
                    &device,
                    &mut encoder,
                    &mut belt,
                    width,
                    height,
                    &pixels,
                );
                assert!(matches!(entry, Some(Entry::Fragmented { .. })));
                let peak = allocated().unwrap() - start;
                belt.finish();
                let submission = queue.submit([encoder.finish()]);
                belt.recall();
                let _ = device
                    .poll(wgpu::PollType::Wait {
                        submission_index: Some(submission),
                        timeout: None,
                    })
                    .unwrap();
                peak
            };
            if allocated().is_some() {
                let eager = measure_upload(true);
                let lazy = measure_upload(false);
                assert_eq!(eager - lazy, 16 * 1024 * 1024);
                println!(
                    "First large upload, eager -> lazy live allocator bytes: {eager} -> {lazy}"
                );
            }
        }
    }
}
