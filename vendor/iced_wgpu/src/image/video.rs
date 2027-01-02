use crate::core::{Size, image};
use crate::graphics::color;
use crate::image::atlas::{Allocation, Entry};

use rustc_hash::FxHashMap;
use std::sync::Arc;

// Yapfast port: sample shared video without uploading pixels.
/// A video frame already on this renderer's device.
#[cfg(any(windows, target_os = "linux"))]
pub struct SharedVideo {
    #[cfg(target_os = "linux")]
    gl: (wgpu::Texture, wgpu::Texture),
    entry: Entry,
    binding: Arc<wgpu::BindGroup>,
}

#[cfg(any(windows, target_os = "linux"))]
type Lease = Arc<dyn Send + Sync>;

pub struct Cache {
    #[cfg(any(windows, target_os = "linux"))]
    pub(crate) shared: FxHashMap<image::Id, (Arc<SharedVideo>, Lease)>,
    sources: FxHashMap<usize, Texture>,
    layout: wgpu::BindGroupLayout,
    layers: u32,
}

struct Texture {
    texture: wgpu::Texture,
    bind_group: Arc<wgpu::BindGroup>,
    entry: Entry,
    frame: Option<image::Id>,
    drawn: bool,
}

impl Cache {
    pub fn new(backend: wgpu::Backend, layout: wgpu::BindGroupLayout) -> Self {
        Self {
            #[cfg(any(windows, target_os = "linux"))]
            shared: FxHashMap::default(),
            sources: FxHashMap::default(),
            layout,
            // GL needs two layers to create a 2D array texture.
            layers: if backend == wgpu::Backend::Gl { 2 } else { 1 },
        }
    }

    #[cfg(any(windows, target_os = "linux"))]
    pub(crate) fn bind_shared(
        &self,
        device: &wgpu::Device,
        texture: &wgpu::Texture,
    ) -> SharedVideo {
        // GLES needs an array sampler for the image pipeline. EGL imports
        // a single 2D image, so blit to layer zero entirely on the GPU.
        #[cfg(target_os = "linux")]
        let array = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("DMA-BUF video array"),
            size: wgpu::Extent3d { depth_or_array_layers: 2, ..texture.size() },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: texture.format(),
            usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        SharedVideo {
            #[cfg(target_os = "linux")]
            binding: binding(device, &self.layout, &array),
            #[cfg(target_os = "linux")]
            gl: (texture.clone(), array),
            entry: Entry::Contiguous(Allocation::Texture(
                Size::new(texture.width(), texture.height()),
                false,
            )),
            #[cfg(windows)]
            binding: binding(device, &self.layout, texture),
        }
    }

    pub fn upload(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        belt: &mut crate::staging::Belt,
        source: usize,
        handle: &image::Handle,
    ) -> Option<(&Entry, &Arc<wgpu::BindGroup>)> {
        #[cfg(any(windows, target_os = "linux"))]
        if let Some((frame, lease)) = self.shared.get(&handle.id()) {
            // The worker may reuse the texture only after the last draw
            // sampling it has completed, including offscreen draws.
            #[cfg(target_os = "linux")]
            encoder.copy_texture_to_texture(
                frame.gl.0.as_image_copy(),
                frame.gl.1.as_image_copy(),
                frame.gl.0.size(),
            );
            let lease = Arc::clone(lease);
            encoder.on_submitted_work_done(move || drop(lease));
            return Some((&frame.entry, &frame.binding));
        }
        let image::Handle::Rgba {
            width,
            height,
            pixels,
            ..
        } = handle
        else {
            return None;
        };
        let (width, height) = (*width, *height);
        if width == 0 || height == 0 {
            return None;
        }
        // The worker packs Y over side-by-side U and V for GPU video.
        let planar = !color::GAMMA_CORRECTION
            && width % 2 == 0
            && height % 2 == 0
            && pixels.len() == width as usize * height as usize * 3 / 2;
        let rows = if planar { height + height / 2 } else { height };
        if rows > device.limits().max_texture_dimension_2d {
            return None;
        }
        let row = width as usize * if planar { 1 } else { 4 };
        if row.checked_mul(rows as usize) != Some(pixels.len()) {
            return None;
        }

        let make = || {
            Texture::new(
                device,
                &self.layout,
                self.layers,
                width,
                height,
                planar,
            )
        };
        let texture = self.sources.entry(source).or_insert_with(make);
        // All instances in this render pass sample one snapshot of a source.
        // A newer frame observed by another tile will be used on the next draw.
        if !texture.drawn {
            if texture.texture.width() != width
                || texture.texture.height() != rows
                || (texture.texture.format() == wgpu::TextureFormat::R8Unorm)
                    != planar
            {
                *texture = make();
            }
            if texture.frame != Some(handle.id()) {
                texture.write(device, encoder, belt, pixels, row);
                texture.frame = Some(handle.id());
            }
            texture.drawn = true;
        }
        Some((&texture.entry, &texture.bind_group))
    }

    pub fn trim(&mut self) {
        self.sources
            .retain(|_, texture| std::mem::take(&mut texture.drawn));
    }
}

fn binding(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    texture: &wgpu::Texture,
) -> Arc<wgpu::BindGroup> {
    let view = texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });
    Arc::new(device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("iced_wgpu video frame"),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(&view),
        }],
    }))
}

impl Texture {
    fn new(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        layers: u32,
        width: u32,
        height: u32,
        planar: bool,
    ) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("iced_wgpu video frame"),
            size: wgpu::Extent3d {
                width,
                height: if planar { height + height / 2 } else { height },
                depth_or_array_layers: layers,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: if planar {
                wgpu::TextureFormat::R8Unorm
            } else if color::GAMMA_CORRECTION {
                wgpu::TextureFormat::Rgba8UnormSrgb
            } else {
                wgpu::TextureFormat::Rgba8Unorm
            },
            usage: wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let bind_group = binding(device, layout, &texture);
        Self {
            texture,
            bind_group,
            entry: Entry::Contiguous(Allocation::Texture(
                Size::new(width, height),
                planar,
            )),
            frame: None,
            drawn: false,
        }
    }

    fn write(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        belt: &mut crate::staging::Belt,
        pixels: &[u8],
        row: usize,
    ) {
        let pitch =
            row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as usize);
        let height = self.texture.height();
        let slice = belt.allocate(
            wgpu::BufferSize::new((pitch * height as usize) as u64).unwrap(),
            wgpu::BufferSize::new(4).unwrap(),
            device,
        );
        let mut mapped = slice.get_mapped_range_mut();
        if row == pitch {
            mapped.copy_from_slice(pixels);
        } else {
            for (dst, src) in
                mapped.chunks_exact_mut(pitch).zip(pixels.chunks_exact(row))
            {
                dst[..row].copy_from_slice(src);
            }
        }
        drop(mapped);

        encoder.copy_buffer_to_texture(
            wgpu::TexelCopyBufferInfo {
                buffer: slice.buffer(),
                layout: wgpu::TexelCopyBufferLayout {
                    offset: slice.offset(),
                    bytes_per_row: Some(pitch as u32),
                    rows_per_image: Some(height),
                },
            },
            self.texture.as_image_copy(),
            wgpu::Extent3d {
                width: self.texture.width(),
                height,
                depth_or_array_layers: 1,
            },
        );
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
