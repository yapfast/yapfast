use super::*;
use std::sync::atomic::AtomicUsize;
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[test]
fn byte_and_item_budgets_and_oversized_images() {
    let mut queue = Budget::new(2);
    assert!(queue.push(BYTE_LIMIT / 2, 1));
    assert!(queue.push(BYTE_LIMIT / 2, 2));
    assert!(!queue.push(0, 3));
    assert_eq!(queue.pop(), Some(1));
    assert!(!queue.push(BYTE_LIMIT / 2 + 1, 3));
    assert_eq!(queue.pop(), Some(2));
    assert!(queue.push(BYTE_LIMIT + 1, 4));
    assert!(!queue.push(0, 5));
    queue.retain(|_| false);
    assert_eq!(queue.bytes, 0);
    assert!(queue.push(1, 6));
}

fn job(handle: image::Handle) -> Job {
    Job {
        handle,
        ticket: Arc::new(AtomicBool::new(false)),
        kind: Kind::Load,
    }
}

#[test]
fn cancelling_a_queued_job_releases_capacity_and_preserves_new_generation() {
    let mailbox = Mailbox::default();
    let mut belt = Belt::new(1024);
    let handle = image::Handle::from_bytes(vec![1; 16]);
    let first = job(handle.clone());
    let ticket = first.ticket.clone();
    assert!(mailbox.enqueue(first));
    let next = job(handle);
    let next_ticket = next.ticket.clone();
    assert!(mailbox.enqueue(next));
    cancel(&ticket);
    mailbox.prune(&Shell::headless());
    let remaining = mailbox.next(&mut belt).unwrap();
    assert!(Arc::ptr_eq(&remaining.ticket, &next_ticket));
    assert_eq!(mailbox.state.lock().unwrap().jobs.bytes, 0);
    mailbox.publish(
        completed(next_ticket.clone()),
        BYTE_LIMIT,
        &Shell::headless(),
        false,
        &mut belt,
    );
    cancel(&next_ticket);
    mailbox.prune(&Shell::headless());
    assert!(mailbox.receive().is_none());
    assert_eq!(mailbox.state.lock().unwrap().ready.bytes, 0);
}

#[test]
fn saturated_queue_returns_without_waiting_for_consumer() {
    let mailbox = Mailbox::default();
    let mut belt = Belt::new(1024);
    let handle = image::Handle::from_bytes(vec![1]);
    for _ in 0..JOB_LIMIT {
        assert!(mailbox.enqueue(job(handle.clone())));
    }
    let start = Instant::now();
    assert!(!mailbox.enqueue(job(handle.clone())));
    let new_time = start.elapsed();
    assert!(mailbox.state.lock().unwrap().retry);

    struct Notifier(Arc<AtomicUsize>);
    impl crate::graphics::shell::Notifier for Notifier {
        fn request_redraw(&self) {}
        fn invalidate_layout(&self) {
            let _ = self.0.fetch_add(1, Ordering::Relaxed);
        }
    }
    let invalidations = Arc::new(AtomicUsize::new(0));
    let shell = Shell::new(Notifier(invalidations.clone()));
    let first = mailbox.next(&mut belt).unwrap();
    mailbox.publish(completed(first.ticket), 1, &shell, false, &mut belt);
    assert_eq!(invalidations.load(Ordering::Relaxed), 1);
    assert!(mailbox.enqueue(job(handle.clone())));

    let (old_send, old_receive) = mpsc::sync_channel(1000);
    for _ in 0..1000 {
        old_send.send(job(handle.clone())).ok().unwrap();
    }
    let (started, begin) = mpsc::channel();
    let (finished, done) = mpsc::channel();
    let producer = std::thread::spawn(move || {
        let now = Instant::now();
        started.send(()).unwrap();
        old_send.send(job(handle)).ok().unwrap();
        finished.send(now.elapsed()).unwrap();
    });
    begin.recv_timeout(Duration::from_secs(3)).unwrap();
    assert!(done.recv_timeout(Duration::from_millis(25)).is_err());
    drop(old_receive.recv().unwrap());
    let old_time = done.recv_timeout(Duration::from_secs(3)).unwrap();
    producer.join().unwrap();
    println!(
        "paused consumer, saturated old send / new admission: {old_time:?} / {new_time:?}"
    );
}

fn completed(ticket: Ticket) -> Work {
    Work {
        handle: image::Handle::from_bytes(vec![1]),
        ticket,
        result: Err(image::Error::Empty),
    }
}

#[test]
fn cancellation_and_shutdown_wake_a_worker_waiting_for_result_space() {
    for closing in [false, true] {
        let mailbox = Arc::new(Mailbox::default());
        let shell = Shell::headless();
        let ticket = Arc::new(AtomicBool::new(false));
        let mut belt = Belt::new(1024);
        mailbox.publish(
            completed(ticket.clone()),
            BYTE_LIMIT,
            &shell,
            true,
            &mut belt,
        );
        let second = Arc::new(AtomicBool::new(false));
        let (finished, done) = mpsc::channel();
        let other = mailbox.clone();
        let running = second.clone();
        let thread = std::thread::spawn(move || {
            other.publish(
                completed(running),
                1,
                &Shell::headless(),
                false,
                &mut belt,
            );
            finished.send(()).unwrap();
        });
        assert!(done.recv_timeout(Duration::from_millis(20)).is_err());
        if closing {
            mailbox.quit();
        } else {
            cancel(&second);
            mailbox.prune(&shell);
        }
        done.recv_timeout(Duration::from_secs(3)).unwrap();
        thread.join().unwrap();
        if !closing {
            assert!(mailbox.receive().is_some());
        }
        assert!(mailbox.receive().is_none());
    }
}

#[test]
#[ignore = "requires a graphics adapter"]
fn upload_buffers_are_released_while_the_worker_waits() {
    use crate::Renderer;
    use crate::core::{Font, Pixels};
    use crate::graphics::futures::futures::executor::block_on;

    crate::set_enabled(true);
    let renderer =
        block_on(<Renderer as crate::core::renderer::Headless>::new(
            Font::DEFAULT,
            Pixels(16.0),
            None,
        ))
        .expect("graphics adapter");
    let device = &renderer.engine.device;
    let size = 16 * 1024 * 1024;
    let target = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size,
        usage: wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });

    // The worker waits for a job, and for room for a result.
    for full in [false, true] {
        let mut belt = Belt::new(1024);
        let mut encoder = device.create_command_encoder(&Default::default());
        belt.write_buffer(
            &mut encoder,
            &target,
            0,
            wgpu::BufferSize::new(size).unwrap(),
            device,
        )
        .fill(1);
        belt.finish();
        let _ = renderer.engine.queue.submit([encoder.finish()]);
        belt.recall();
        assert_eq!(belt.capacity(), size);

        let ticket = || Arc::new(AtomicBool::new(false));
        let shell = Shell::headless();
        let mailbox = Arc::new(Mailbox::default());
        if full {
            let first = completed(ticket());
            mailbox.publish(first, BYTE_LIMIT, &shell, false, &mut belt);
        }
        let worker = mailbox.clone();
        let thread = std::thread::spawn(move || {
            if full {
                let second = completed(ticket());
                worker.publish(second, 1, &shell, false, &mut belt);
            } else {
                assert!(worker.next(&mut belt).is_some());
            }
            belt.capacity()
        });
        std::thread::sleep(Duration::from_millis(2300));
        assert!(!thread.is_finished());
        if full {
            assert!(mailbox.receive().is_some());
        } else {
            let handle = image::Handle::from_bytes(vec![1]);
            assert!(mailbox.enqueue(job(handle)));
        }
        assert_eq!(thread.join().unwrap(), 0);
    }
}

struct TrackedPixels {
    pixels: Vec<u8>,
    live: Arc<AtomicUsize>,
}

impl AsRef<[u8]> for TrackedPixels {
    fn as_ref(&self) -> &[u8] {
        &self.pixels
    }
}

impl Drop for TrackedPixels {
    fn drop(&mut self) {
        let _ = self.live.fetch_sub(self.pixels.len(), Ordering::Relaxed);
    }
}

fn upload(live: &Arc<AtomicUsize>) -> Job {
    const WIDTH: u32 = 4096;
    const HEIGHT: u32 = 2304;
    let pixels = vec![0x5a; (WIDTH * HEIGHT * 4) as usize];
    let _ = live.fetch_add(pixels.len(), Ordering::Relaxed);
    let rgba = Bytes::from_owner(TrackedPixels {
        pixels,
        live: live.clone(),
    });
    let handle = image::Handle::from_rgba(WIDTH, HEIGHT, rgba.clone());
    Job {
        handle,
        ticket: Arc::new(AtomicBool::new(false)),
        kind: Kind::Upload {
            width: WIDTH,
            height: HEIGHT,
            rgba,
        },
    }
}

#[test]
#[ignore = "requires a graphics adapter"]
fn worker_upload_renders_and_completes_an_explicit_allocation() {
    use crate::Renderer;
    use crate::core::image::Renderer as _;
    use crate::core::renderer::Renderer as _;
    use crate::core::{Color, Font, Image, Pixels, Point, Rectangle, Size};
    use crate::graphics::{Viewport, futures::futures::executor::block_on};

    crate::set_enabled(true);
    let mut renderer =
        block_on(<Renderer as crate::core::renderer::Headless>::new(
            Font::DEFAULT,
            Pixels(16.0),
            None,
        ))
        .expect("graphics adapter");

    let encoded =
        image::Handle::from_bytes(Bytes::from_static(include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/twemoji/72x72/1f17f.png"
        ))));
    {
        let device = &renderer.engine.device;
        let mut encoder = device.create_command_encoder(&Default::default());
        let mut belt = Belt::new(1024);
        let mut cache = renderer.image_cache.borrow_mut();
        assert!(cache.measure_image(&encoded).is_none());
        let began = Instant::now();
        // A layout-only image has no draw calls until its dimensions arrive.
        // Repeated trims must not cancel that request.
        while !cache.raster.cache.contains(&encoded) {
            cache.trim(device, &mut encoder, &mut belt);
            assert!(
                began.elapsed() < Duration::from_secs(5),
                "encoded image measurement did not finish"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(cache.measure_image(&encoded), Some(Size::new(72, 72)));
    }
    let handle = image::Handle::from_rgba(
        4096,
        2304,
        [0x5a, 0x5a, 0x5a, 255].repeat(4096 * 2304),
    );
    let bounds = Rectangle::new(Point::ORIGIN, Size::new(16.0, 16.0));
    let viewport = Viewport::with_physical_size(Size::new(16, 16), 1.0);
    let began = Instant::now();
    loop {
        renderer.reset(bounds);
        renderer.draw_image(Image::new(handle.clone()), bounds, bounds);
        let pixels = renderer.screenshot(&viewport, Color::BLACK);
        if pixels
            .chunks_exact(4)
            .all(|pixel| pixel == [0x5a, 0x5a, 0x5a, 255])
        {
            break;
        }
        assert!(
            began.elapsed() < Duration::from_secs(5),
            "async image did not render"
        );
        std::thread::sleep(Duration::from_millis(10));
    }

    let small =
        image::Handle::from_rgba(2, 2, [0x9a, 0x9a, 0x9a, 255].repeat(4));
    let (sender, receiver) = mpsc::channel();
    renderer
        .image_cache
        .borrow_mut()
        .allocate_image(&small, move |result| sender.send(result).unwrap());
    let began = Instant::now();
    let allocation = loop {
        renderer.image_cache.borrow_mut().receive();
        if let Ok(allocation) = receiver.try_recv() {
            break allocation.unwrap();
        }
        assert!(
            began.elapsed() < Duration::from_secs(5),
            "explicit allocation did not finish"
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    renderer.reset(bounds);
    renderer.draw_image(
        Image::new(allocation.handle().clone()),
        bounds,
        bounds,
    );
    let pixels = renderer.screenshot(&viewport, Color::BLACK);
    assert!(
        pixels
            .chunks_exact(4)
            .all(|pixel| pixel == [0x9a, 0x9a, 0x9a, 255])
    );

    // Pausing the consumer makes saturation deterministic at the actual
    // Cache entry points used by layout and drawing. Rejected large frames
    // must not be retained by a second, unbudgeted raster host cache.
    renderer.reset(bounds);
    let live = Arc::new(AtomicUsize::new(0));
    let device = &renderer.engine.device;
    let mut encoder = device.create_command_encoder(&Default::default());
    let mut belt = Belt::new(1024);
    let mut cache = renderer.image_cache.borrow_mut();
    cache.worker.quit();
    cache.worker = Worker {
        mailbox: Arc::new(Mailbox::default()),
        shell: Shell::headless(),
        thread: None,
    };
    for _ in 0..12 {
        let Job { handle, .. } = upload(&live);
        assert_eq!(cache.measure_image(&handle), Some(Size::new(4096, 2304)));
        assert!(
            cache
                .upload_raster(device, &mut encoder, &mut belt, &handle)
                .is_none()
        );
    }
    assert_eq!(live.load(Ordering::Relaxed), 36 * 1024 * 1024);
    cache.trim(device, &mut encoder, &mut belt);
    cache.trim(device, &mut encoder, &mut belt);
    assert_eq!(live.load(Ordering::Relaxed), 0);
    assert!(cache.raster.pending.is_empty());

    let Job { handle, .. } = upload(&live);
    let (sender, accepted) = mpsc::channel();
    cache.allocate_image(&handle, move |result| sender.send(result).unwrap());
    let Job {
        handle: rejected_handle,
        ..
    } = upload(&live);
    let (sender, rejected) = mpsc::channel();
    cache.allocate_image(&rejected_handle, move |result| {
        sender.send(result).unwrap()
    });
    assert!(matches!(
        rejected.try_recv(),
        Ok(Err(image::Error::OutOfMemory))
    ));
    cache.trim(device, &mut encoder, &mut belt);
    cache.trim(device, &mut encoder, &mut belt);
    assert!(accepted.try_recv().is_err());
    drop(cache);
    drop(renderer);
    assert!(matches!(
        accepted.recv_timeout(Duration::from_secs(1)),
        Ok(Err(image::Error::Unsupported))
    ));
}

#[test]
#[ignore = "allocates large decoded frames to measure queue retention"]
fn compare_queue_retention_and_cancellation() {
    const COUNT: usize = 12;
    let live = Arc::new(AtomicUsize::new(0));
    let (old_send, old_receive) = mpsc::sync_channel(1000);
    let now = Instant::now();
    for _ in 0..COUNT {
        old_send.send(upload(&live)).ok().unwrap();
    }
    let old_time = now.elapsed();
    let old_retained = live.load(Ordering::Relaxed);
    // The old FIFO retains every obsolete job until the worker drains it.
    let old_after_cancel = live.load(Ordering::Relaxed);
    drop(old_receive);
    assert_eq!(live.load(Ordering::Relaxed), 0);

    let mailbox = Mailbox::default();
    let mut tickets = Vec::new();
    let now = Instant::now();
    for _ in 0..COUNT {
        let job = upload(&live);
        let ticket = job.ticket.clone();
        if mailbox.enqueue(job) {
            tickets.push(ticket);
        }
    }
    let new_time = now.elapsed();
    let new_retained = live.load(Ordering::Relaxed);
    assert_eq!(tickets.len(), 1);
    assert_eq!(mailbox.state.lock().unwrap().jobs.bytes, new_retained);
    for ticket in tickets {
        cancel(&ticket);
    }
    let now = Instant::now();
    mailbox.prune(&Shell::headless());
    let cancel_time = now.elapsed();
    let new_after_cancel = live.load(Ordering::Relaxed);
    assert_eq!(old_retained, COUNT * 36 * 1024 * 1024);
    assert_eq!(new_retained, 36 * 1024 * 1024);
    assert_eq!(new_after_cancel, 0);
    println!("old/new retained decoded bytes: {old_retained} / {new_retained}");
    println!(
        "old/new retained after invalidation: {old_after_cancel} / {new_after_cancel}"
    );
    println!(
        "old/new intake including frame allocations: {old_time:?} / {new_time:?}; prune: {cancel_time:?}"
    );
}
