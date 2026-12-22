use super::*;
use crate::Renderer;
use crate::core::image::{self, Renderer as _};
use crate::core::renderer::{Headless, Quad, Renderer as _};
use crate::core::{
    Color, Font, Image, Pixels, Point, Rectangle, Size, Transformation,
};
use crate::graphics::{
    Viewport, color,
    futures::futures::executor::block_on,
    mesh::{self, Mesh, Renderer as _},
};
use std::sync::mpsc;

fn renderer() -> Renderer {
    crate::set_enabled(true);
    block_on(<Renderer as Headless>::new(
        Font::DEFAULT,
        Pixels(16.0),
        None,
    ))
    .expect("graphics adapter")
}

fn wait(device: &wgpu::Device, submission: wgpu::SubmissionIndex) {
    let _ = device
        .poll(wgpu::PollType::Wait {
            submission_index: Some(submission),
            timeout: None,
        })
        .unwrap();
}

#[test]
fn grace_requires_continuously_low_demand() {
    let mut grace = Grace::default();
    let mut next = None;
    assert!(!grace.ready(false, &mut next));
    assert!(next.is_none());
    assert!(!grace.ready(true, &mut next));
    assert!(next.is_some());
    grace.0 = Some(Instant::now());
    assert!(!grace.ready(false, &mut next));
    assert!(!grace.ready(true, &mut next));
    grace.0 = Some(Instant::now());
    assert!(grace.ready(true, &mut next));
    assert!(grace.0.is_none());
}

#[test]
fn wake_coalesces_requests_and_does_not_poll() {
    struct Notifier(mpsc::Sender<()>);
    impl crate::graphics::shell::Notifier for Notifier {
        fn request_redraw(&self) {
            self.0.send(()).unwrap();
        }
        fn invalidate_layout(&self) {}
    }
    let (sender, receiver) = mpsc::channel();
    let shell = Shell::new(Notifier(sender));
    let wake = Wake::default();
    wake.request(&shell, None);
    let deadline = Instant::now() + Duration::from_millis(30);
    wake.request(&shell, Some(deadline));
    wake.request(&shell, Some(deadline));
    receiver.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(receiver.recv_timeout(Duration::from_millis(80)).is_err());
    wake.request(&shell, Some(Instant::now() + Duration::from_millis(30)));
    drop(wake);
    assert!(receiver.recv_timeout(Duration::from_millis(80)).is_err());
}

fn staging_bytes(device: &wgpu::Device) -> Option<u64> {
    device.generate_allocator_report().map(|report| {
        report
            .allocations
            .iter()
            .filter(|allocation| {
                allocation.name.contains("StagingBelt staging buffer")
            })
            .map(|allocation| allocation.size)
            .sum()
    })
}

#[test]
#[ignore = "requires a graphics adapter"]
fn staging_releases_a_burst_and_preserves_in_flight_writes() {
    let renderer = renderer();
    let device = &renderer.engine.device;
    let queue = &renderer.engine.queue;
    let mut belt = Belt::new(64 * 1024);
    let large = 16 * 1024 * 1024;
    let target = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("staging test target"),
        size: large,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let upload = |belt: &mut Belt, bytes, value| {
        let mut encoder = device.create_command_encoder(&Default::default());
        belt.write_buffer(
            &mut encoder,
            &target,
            0,
            wgpu::BufferSize::new(bytes).unwrap(),
            device,
        )
        .fill(value);
        belt.finish();
        let submission = queue.submit([encoder.finish()]);
        belt.recall();
        submission
    };
    wait(device, upload(&mut belt, large, 7));
    wait(device, upload(&mut belt, 256, 8));
    assert_eq!(belt.capacity, large);
    let before = staging_bytes(device);
    // Rebounding before the grace ends must keep the same staging chunk.
    let chunks = belt.chunks.clone();
    wait(device, upload(&mut belt, large, 9));
    assert_eq!(belt.chunks, chunks);
    drop(chunks);
    assert!(belt.grace.0.is_none());
    wait(device, upload(&mut belt, 256, 10));
    belt.grace.0 = Some(Instant::now());
    let submission = upload(&mut belt, 256, 11);
    // This happens before the device finishes the submission.
    assert_eq!(belt.capacity, 0);
    wait(device, submission);
    wait(device, upload(&mut belt, 256, 12));
    assert_eq!(belt.capacity, 64 * 1024);
    let after = staging_bytes(device);
    println!("staging logical bytes {large} -> {}", belt.capacity);
    if let (Some(before), Some(after)) = (before, after) {
        println!("staging allocator bytes {before} -> {after}");
        assert!(before > after);
    }

    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 256,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_buffer_to_buffer(&target, 0, &readback, 0, 256);
    let submission = queue.submit([encoder.finish()]);
    let slice = readback.slice(..);
    slice.map_async(wgpu::MapMode::Read, |result| result.unwrap());
    wait(device, submission);
    assert!(slice.get_mapped_range().iter().all(|byte| *byte == 12));
    readback.unmap();
}

fn triangle(
    count: usize,
    offset: f32,
    color: Color,
    bounds: Rectangle,
) -> Mesh {
    let vertices =
        [[offset, 0.0], [offset + 15.0, 0.0], [offset, 15.0]].map(|position| {
            mesh::SolidVertex2D {
                position,
                color: color::pack(color),
            }
        });
    Mesh::Solid {
        buffers: mesh::Indexed {
            vertices: vertices.repeat(count),
            indices: (0..(count * 3) as u32).collect(),
        },
        transformation: Transformation::IDENTITY,
        clip_bounds: bounds,
    }
}

fn quad(renderer: &mut Renderer, bounds: Rectangle, color: Color) {
    renderer.fill_quad(
        Quad {
            bounds,
            ..Default::default()
        },
        color,
    );
}

fn geometry_bytes(renderer: &Renderer) -> [u64; 3] {
    [
        renderer.quad.capacity(),
        renderer.triangle.capacity(),
        renderer.image.capacity(),
    ]
}

fn allocator_geometry(device: &wgpu::Device) -> Option<u64> {
    device.generate_allocator_report().map(|report| {
        report
            .allocations
            .iter()
            .filter(|allocation| {
                allocation.name.starts_with("iced_wgpu.quad.")
                    || allocation.name.starts_with("iced_wgpu.triangle.")
                    || allocation.name == "iced_wgpu::image instance buffer"
            })
            .map(|allocation| allocation.size)
            .sum()
    })
}

#[test]
#[ignore = "requires a graphics adapter; measures both image upload belts"]
fn image_upload_belts_release_while_idle() {
    let mut renderer = renderer();
    let device = renderer.engine.device.clone();
    let queue = renderer.engine.queue.clone();
    let bounds = Rectangle::new(Point::ORIGIN, Size::new(8.0, 8.0));
    let viewport = Viewport::with_physical_size(Size::new(8, 8), 1.0);
    let worker_image = image::Handle::from_rgba(
        4096,
        2304,
        [255, 0, 0, 255].repeat(4096 * 2304),
    );
    let (sender, receiver) = mpsc::channel();
    renderer
        .image_cache
        .borrow_mut()
        .allocate_image(&worker_image, move |result| {
            sender.send(result).unwrap()
        });
    let began = Instant::now();
    let worker_allocation = loop {
        let _ = renderer
            .image_cache
            .borrow_mut()
            .measure_image(&worker_image);
        if let Ok(result) = receiver.try_recv() {
            break result.unwrap();
        }
        assert!(
            began.elapsed() < Duration::from_secs(10),
            "worker upload did not complete"
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    let worker_before = staging_bytes(&device);
    std::thread::sleep(GRACE + Duration::from_millis(150));
    let _ = device.poll(wgpu::PollType::Poll).unwrap();
    let worker_after = staging_bytes(&device);
    if let (Some(before), Some(after)) = (worker_before, worker_after) {
        println!("idle worker staging allocator bytes {before} -> {after}");
        assert!(before >= 16 * 1024 * 1024 && after < before / 2);
    }
    renderer.reset(bounds);
    renderer.draw_image(
        Image::new(worker_allocation.handle().clone()),
        bounds,
        bounds,
    );
    assert!(
        renderer
            .screenshot(&viewport, Color::BLACK)
            .chunks_exact(4)
            .all(|pixel| pixel == [255, 0, 0, 255])
    );
    drop(worker_allocation);

    let explicit_image = image::Handle::from_rgba(
        4096,
        2304,
        [0, 255, 0, 255].repeat(4096 * 2304),
    );
    let explicit = renderer
        .image_cache
        .borrow_mut()
        .load_image(&device, &queue, &explicit_image)
        .unwrap();
    let explicit_before = staging_bytes(&device);
    std::thread::sleep(GRACE + Duration::from_millis(150));
    renderer.reset(bounds);
    renderer.draw_image(Image::new(explicit.handle().clone()), bounds, bounds);
    assert!(
        renderer
            .screenshot(&viewport, Color::BLACK)
            .chunks_exact(4)
            .all(|pixel| pixel == [0, 255, 0, 255])
    );
    let explicit_after = staging_bytes(&device);
    if let (Some(before), Some(after)) = (explicit_before, explicit_after) {
        println!(
            "idle explicit upload staging allocator bytes {before} -> {after}"
        );
        assert!(before >= 8 * 1024 * 1024 && after < before / 2);
    }
}

#[test]
#[ignore = "requires a graphics adapter; measures retained GPU allocations"]
fn render_peak_then_shrink_dynamic_and_cached_geometry() {
    let mut renderer = renderer();
    let device = renderer.engine.device.clone();
    let bounds = Rectangle::new(Point::ORIGIN, Size::new(64.0, 64.0));
    let viewport = Viewport::with_physical_size(Size::new(64, 64), 1.0);
    let red = Color::from_rgb(1.0, 0.0, 0.0);
    let green = Color::from_rgb(0.0, 1.0, 0.0);
    let blue = Color::from_rgb(0.0, 0.0, 1.0);
    let small = Rectangle::new(Point::new(0.0, 32.0), Size::new(8.0, 8.0));
    let image_bounds =
        Rectangle::new(Point::new(32.0, 32.0), Size::new(8.0, 8.0));
    let image = Image::new(image::Handle::from_rgba(1, 1, vec![255; 4]));

    renderer.reset(bounds);
    for _ in 0..100_000 {
        quad(&mut renderer, small, red);
    }
    renderer.start_layer(Rectangle::new(
        Point::new(0.0, 30.0),
        Size::new(20.0, 20.0),
    ));
    for _ in 0..100_000 {
        quad(&mut renderer, small, red);
    }
    renderer.end_layer();
    renderer.draw_mesh(triangle(100_000, 0.0, green, bounds));
    let mut cached =
        mesh::Cache::new(vec![triangle(100_000, 32.0, blue, bounds)].into());
    renderer.draw_mesh_cache(cached.clone());
    for _ in 0..20_000 {
        renderer.draw_image(image.clone(), image_bounds, image_bounds);
    }
    drop(renderer.screenshot(&viewport, Color::BLACK));
    let peak = geometry_bytes(&renderer);
    let staging_peak = renderer.staging_belt.capacity;

    cached.update(vec![triangle(1, 32.0, blue, bounds)].into());
    let small_frame = |renderer: &mut Renderer| {
        renderer.reset(bounds);
        quad(renderer, small, red);
        renderer.draw_mesh(triangle(1, 0.0, green, bounds));
        renderer.draw_mesh_cache(cached.clone());
        renderer.draw_image(image.clone(), image_bounds, image_bounds);
    };
    let draw_small = |renderer: &mut Renderer| {
        small_frame(renderer);
        renderer.screenshot(&viewport, Color::BLACK)
    };
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("buffer trim benchmark target"),
        size: wgpu::Extent3d {
            width: 64,
            height: 64,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: renderer.engine.format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    let measure_small = |renderer: &mut Renderer| {
        let mut submit = Vec::new();
        let mut complete = Vec::new();
        for _ in 0..30 {
            small_frame(renderer);
            let start = Instant::now();
            let submission = renderer.present(
                Some(Color::BLACK),
                renderer.engine.format,
                &view,
                &viewport,
            );
            submit.push(start.elapsed().as_secs_f64() * 1000.0);
            wait(&device, submission);
            complete.push(start.elapsed().as_secs_f64() * 1000.0);
        }
        submit.sort_by(f64::total_cmp);
        complete.sort_by(f64::total_cmp);
        (submit[15], complete[15])
    };
    let expected = draw_small(&mut renderer);
    let pixel = |x: usize, y: usize| &expected[(y * 64 + x) * 4..][..4];
    assert_eq!(pixel(2, 34), &[255, 0, 0, 255]);
    assert_eq!(pixel(2, 2), &[0, 255, 0, 255]);
    assert_eq!(pixel(34, 2), &[0, 0, 255, 255]);
    assert_eq!(pixel(34, 34), &[255, 255, 255, 255]);
    let before = geometry_bytes(&renderer);
    let staging_before = renderer.staging_belt.capacity;
    let allocator_before = allocator_geometry(&device);
    let staging_allocator_before = staging_bytes(&device);
    let time_before = measure_small(&mut renderer);
    assert_eq!(before, peak, "do not shrink a temporary quiet frame");
    assert!(staging_before >= staging_peak);

    std::thread::sleep(GRACE + Duration::from_millis(30));
    assert_eq!(draw_small(&mut renderer), expected);
    assert_eq!(draw_small(&mut renderer), expected);
    let after = geometry_bytes(&renderer);
    let staging_after = renderer.staging_belt.capacity;
    let time_after = measure_small(&mut renderer);
    println!(
        "geometry logical bytes (quad, triangle, image) {before:?} -> {after:?}"
    );
    println!("staging logical bytes {staging_before} -> {staging_after}");
    println!(
        "small-frame submit median {:.3} -> {:.3} ms; completion median {:.3} -> {:.3} ms",
        time_before.0, time_after.0, time_before.1, time_after.1
    );
    for (before, after) in before.into_iter().zip(after) {
        assert!(after < before / 2);
    }
    assert!(staging_after < staging_before / 2);
    if let (Some(before), Some(after)) =
        (allocator_before, allocator_geometry(&device))
    {
        println!("geometry allocator bytes {before} -> {after}");
        assert!(after < before / 2);
    }
    if let (Some(before), Some(after)) =
        (staging_allocator_before, staging_bytes(&device))
    {
        println!("staging allocator bytes {before} -> {after}");
        assert!(after < before / 2);
    }
}
