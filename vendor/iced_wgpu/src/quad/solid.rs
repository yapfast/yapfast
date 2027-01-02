use crate::Buffer;
use crate::graphics::color;
use crate::quad::{self, Quad};

use bytemuck::{Pod, Zeroable};
use std::ops::Range;

/// A quad filled with a solid color.
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
#[repr(C)]
pub struct Solid {
    /// The background color data of the quad.
    pub color: color::Packed,

    /// The [`Quad`] data of the [`Solid`].
    pub quad: Quad,
}

#[derive(Debug)]
pub struct Layer {
    instances: Buffer<Solid>,
    instance_count: usize,
    previous: Vec<Solid>,
}

impl Layer {
    pub fn new(device: &wgpu::Device) -> Self {
        let instances = Buffer::new(
            device,
            "iced_wgpu.quad.solid.buffer",
            quad::INITIAL_INSTANCES,
            wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        );

        Self {
            instances,
            instance_count: 0,
            previous: Vec::new(),
        }
    }

    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        belt: &mut crate::staging::Belt,
        instances: &[Solid],
    ) {
        let replaced = self.instances.resize(device, instances.len(), belt);
        self.instance_count = instances.len();
        // Yapfast port: video redraws often leave a whole layer unchanged.
        // Compare all instance bytes. The transform is a separate uniform. A new
        // GPU buffer has no contents even when the geometry is unchanged.
        if instances.len() < 32 || instances.len() > 1024 {
            self.previous = Vec::new();
        } else {
            if !replaced
                && bytemuck::cast_slice::<_, u8>(&self.previous)
                    == bytemuck::cast_slice::<_, u8>(instances)
            {
                return;
            }
            self.previous.clear();
            self.previous.reserve_exact(instances.len());
            self.previous.extend_from_slice(instances);
        }
        if !instances.is_empty() {
            let _ = self.instances.write(device, encoder, belt, 0, instances);
        }
    }

    pub(super) fn capacity(&self) -> u64 {
        self.instances.capacity()
    }
}

#[derive(Debug, Clone)]
pub struct Pipeline {
    pipeline: wgpu::RenderPipeline,
}

impl Pipeline {
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        constants_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("iced_wgpu.quad.solid.pipeline"),
                push_constant_ranges: &[],
                bind_group_layouts: &[constants_layout],
            });

        let shader =
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("iced_wgpu.quad.solid.shader"),
                source: wgpu::ShaderSource::Wgsl(std::borrow::Cow::Borrowed(
                    concat!(
                        include_str!("../shader/color.wgsl"),
                        "\n",
                        include_str!("../shader/quad.wgsl"),
                        "\n",
                        include_str!("../shader/vertex.wgsl"),
                        "\n",
                        include_str!("../shader/quad/solid.wgsl"),
                    ),
                )),
            });

        let pipeline =
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("iced_wgpu.quad.solid.pipeline"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("solid_vs_main"),
                    buffers: &[wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<Solid>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &wgpu::vertex_attr_array!(
                            // Color
                            0 => Float32x4,
                            // Position
                            1 => Float32x2,
                            // Size
                            2 => Float32x2,
                            // Border color
                            3 => Float32x4,
                            // Border radius
                            4 => Float32x4,
                            // Border width
                            5 => Float32,
                            // Shadow color
                            6 => Float32x4,
                            // Shadow offset
                            7 => Float32x2,
                            // Shadow blur radius
                            8 => Float32,
                            // Snap
                            9 => Uint32,
                        ),
                    }],
                    compilation_options:
                        wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("solid_fs_main"),
                    targets: &quad::color_target_state(format),
                    compilation_options:
                        wgpu::PipelineCompilationOptions::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    front_face: wgpu::FrontFace::Cw,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState {
                    count: 1,
                    mask: !0,
                    alpha_to_coverage_enabled: false,
                },
                multiview: None,
                cache: None,
            });

        Self { pipeline }
    }

    pub fn render<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        constants: &'a wgpu::BindGroup,
        layer: &'a Layer,
        range: Range<usize>,
    ) {
        render_pass.set_pipeline(&self.pipeline);
        render_pass.set_bind_group(0, constants, &[]);
        render_pass.set_vertex_buffer(0, layer.instances.slice(..));

        render_pass.draw(0..6, range.start as u32..range.end as u32);
    }
}

#[cfg(test)]
#[test]
#[ignore = "requires a graphics adapter"]
fn repeated_quads_render_after_changes_and_eviction() {
    use crate::core::renderer::{Headless, Renderer as _};
    use crate::core::{Color, Font, Pixels, Point, Rectangle, Size};
    use crate::graphics::{Viewport, futures::futures::executor::block_on};

    crate::set_enabled(true);
    let mut renderer = block_on(<crate::Renderer as Headless>::new(
        Font::DEFAULT,
        Pixels(16.0),
        None,
    ))
    .expect("graphics adapter");
    let viewport = Viewport::with_physical_size(Size::new(16, 16), 1.0);
    let bounds = Rectangle::new(Point::ORIGIN, Size::new(16.0, 16.0));
    for (count, red) in
        [(32, true), (32, true), (32, false), (1, true), (32, false)]
    {
        renderer.reset(bounds);
        for _ in 0..count {
            renderer.fill_quad(
                crate::core::renderer::Quad {
                    bounds,
                    ..Default::default()
                },
                if red {
                    Color::from_rgb(1.0, 0.0, 0.0)
                } else {
                    Color::WHITE
                },
            );
        }
        let pixels = renderer.screenshot(&viewport, Color::BLACK);
        assert_eq!(pixels[1], if red { 0 } else { 255 });
    }
}
