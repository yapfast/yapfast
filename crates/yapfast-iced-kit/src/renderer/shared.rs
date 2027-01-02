//! DX12 render targets opened by the stream worker's D3D11 video processor.
use iced_wgpu::{SharedVideo, wgpu};
use std::sync::Arc;
use windows::{
    Win32::{
        Foundation::{CloseHandle, GENERIC_ALL, HANDLE},
        Graphics::{
            Direct3D12::*,
            Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC},
        },
    },
    core::HSTRING,
};

pub struct Target {
    handle: usize,
    frame: Arc<SharedVideo>,
    pub token: u64,
    pub size: (u32, u32),
}

impl Drop for Target {
    fn drop(&mut self) {
        // SAFETY: the target owns the named NT handle returned by CreateSharedHandle.
        unsafe {
            let _ = CloseHandle(HANDLE(self.handle as *mut _));
        }
    }
}

impl Target {
    pub fn new(renderer: &iced::Renderer, token: u64, size: (u32, u32)) -> Option<Self> {
        let iced::Renderer::Primary(renderer) = renderer else {
            return None;
        };
        let device = renderer.video_device();
        let (width, height) = size;
        let name = HSTRING::from(format!("Local\\Yapfast-{token:016x}"));
        let extent = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let format = wgpu::TextureFormat::Bgra8Unorm;
        let dimension = wgpu::TextureDimension::D2;
        // SAFETY: the native device belongs to this renderer. Committed
        // resources are zero-initialized, and both descriptors describe
        // the same single-mip BGRA texture. Simultaneous access permits
        // decay to COMMON between submissions. The frame lease excludes
        // the worker until every draw using the texture has completed.
        unsafe {
            let hal = device.as_hal::<wgpu::hal::api::Dx12>()?;
            let dx = hal.raw_device();
            let mut resource: Option<ID3D12Resource> = None;
            dx.CreateCommittedResource(
                &D3D12_HEAP_PROPERTIES {
                    Type: D3D12_HEAP_TYPE_DEFAULT,
                    CreationNodeMask: 1,
                    VisibleNodeMask: 1,
                    ..Default::default()
                },
                D3D12_HEAP_FLAG_SHARED,
                &D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                    Width: width.into(),
                    Height: height,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET
                        | D3D12_RESOURCE_FLAG_ALLOW_SIMULTANEOUS_ACCESS,
                    ..Default::default()
                },
                D3D12_RESOURCE_STATE_COMMON,
                None,
                &mut resource,
            )
            .ok()?;
            let resource = resource?;
            let handle = dx
                .CreateSharedHandle(&resource, None, GENERIC_ALL.0, &name)
                .ok()?;
            drop(hal);
            let raw = wgpu::hal::dx12::Device::texture_from_raw(
                resource, format, dimension, extent, 1, 1,
            );
            let texture = device.create_texture_from_hal::<wgpu::hal::api::Dx12>(
                raw,
                &wgpu::TextureDescriptor {
                    label: Some("Go Live shared video"),
                    size: extent,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension,
                    format,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                },
            );
            Some(Self {
                handle: handle.0 as usize,
                frame: renderer.bind_video(&texture),
                token,
                size,
            })
        }
    }

    pub fn bind(
        &self,
        renderer: &mut iced::Renderer,
        id: iced::advanced::image::Id,
        lease: Arc<dyn Send + Sync>,
    ) {
        if let iced::Renderer::Primary(renderer) = renderer {
            renderer.use_shared_video(id, self.frame.clone(), lease);
        }
    }
}
