//! Runs the real worker decoder and the DX12 renderer in separate processes.
//! WGPU_BACKEND=dx12, with a device supporting all three codecs.
use super::*;
use iced::advanced::renderer::{Headless, Renderer as _};
use std::{
    process::Command,
    time::{Duration, Instant},
};
use yapfast_core::{decode::Decoder, frames::Writer, yapfast_discord::rtp::Codec};

fn units() -> [(Codec, Vec<u8>); 3] {
    use yapfast_core::decode::fixtures::{first_temporal_unit, first_unit};
    let h264 = include_bytes!("../../../../testing/fixtures/stream-h264.h264");
    let hevc = include_bytes!("../../../../testing/fixtures/stream-h265.h265");
    let av1 = include_bytes!("../../../../testing/fixtures/stream-av1.obu");
    [
        (Codec::H264, first_unit(h264, 9).to_vec()),
        (Codec::H265, first_unit(hevc, 70).to_vec()),
        (Codec::Av1, first_temporal_unit(av1)),
    ]
}

const PATH: &str = "YAPFAST_TEST_SHARED_VIDEO";
const SIZES: [(u32, u32); 2] = [(320, 180), (160, 90)];

#[test]
#[ignore = "requires D3D11VA and WGPU_BACKEND=dx12"]
fn shared_watch_textures() {
    if let Some(path) = std::env::var_os(PATH) {
        let mut writer = Writer::open(path.as_ref()).unwrap();
        for (codec, unit) in units() {
            let mut decoder = Decoder::on_gpu(codec).unwrap();
            for size in SIZES {
                for _ in 0..9 {
                    yapfast_core::stream_worker::test_watch_frame(
                        &mut decoder,
                        &mut writer,
                        &unit,
                        size,
                    );
                    let deadline = Instant::now() + Duration::from_secs(10);
                    while !writer.taken() {
                        assert!(Instant::now() < deadline, "window stopped consuming frames");
                        std::thread::sleep(Duration::from_millis(2));
                    }
                }
            }
        }
        return;
    }
    crate::renderer::choose(true);
    let mut renderer = iced::futures::executor::block_on(<Renderer as Headless>::new(
        iced::Font::DEFAULT,
        iced::Pixels(16.),
        Some("wgpu"),
    ))
    .expect("GPU renderer");
    let frames = Arc::new(Frames::create(320, 180).unwrap());
    let shared = Shared::default();
    shared.set(Sources {
        mapped: vec![("watch".to_string(), frames.clone())],
        ..Default::default()
    });
    let mut worker = Command::new(std::env::current_exe().unwrap())
        .args(["shared_watch_textures", "--ignored", "--nocapture"])
        .env(PATH, frames.path().unwrap())
        .spawn()
        .unwrap();
    for (codec, unit) in units() {
        let mut sw = Decoder::new(codec).unwrap();
        let mut expected = vec![0; 320 * 180 * 4];
        sw.decode(&unit).unwrap().unwrap().to_rgba(&mut expected);
        for (width, height) in SIZES {
            let bounds =
                Rectangle::new(iced::Point::ORIGIN, Size::new(width as f32, height as f32));
            let mut on_gpu = 0;
            for _ in 0..9 {
                let deadline = Instant::now() + Duration::from_secs(10);
                loop {
                    let fresh = shared.take();
                    if !fresh.is_empty() {
                        shared.found(fresh);
                        break;
                    }
                    assert!(Instant::now() < deadline, "worker stopped producing frames");
                    std::thread::sleep(Duration::from_millis(2));
                }
                let frame = shared.frame("watch").unwrap();
                shared.taken("watch");
                assert_eq!(frame.size, (width, height));
                renderer.reset(bounds);
                let Some(slot) = frame.slot else { continue };
                let gpu = slot.token != 0;
                frame.targets.unwrap().lock().unwrap().prepare(
                    &mut renderer,
                    slot,
                    &frame.handle,
                    frame.size,
                );
                if !gpu {
                    continue;
                }
                on_gpu += 1;
                assert!(matches!(&frame.handle, Handle::Rgba {pixels,..} if pixels.is_empty()));
                crate::renderer::draw_video(
                    &mut renderer,
                    frame.source,
                    raster::Image::new(frame.handle),
                    bounds,
                    bounds,
                );
                let pixels = renderer.screenshot(Size::new(width, height), 1., Color::BLACK);
                assert!(pixels.chunks_exact(4).all(|p| p[3] == 255));
                if width == 320 {
                    let error: f64 = pixels
                        .iter()
                        .zip(&expected)
                        .map(|(p, e)| f64::from(p.abs_diff(*e)))
                        .sum();
                    assert!(
                        error / (pixels.len() as f64) < 6.0,
                        "{codec:?} color mismatch: {}",
                        error / pixels.len() as f64
                    );
                } else {
                    assert!(pixels.chunks_exact(4).any(|p| p[0] > 128));
                }
            }
            assert!(
                on_gpu >= 4,
                "{codec:?} {width}x{height}: {on_gpu} shared frames"
            );
        }
    }
    assert!(worker.wait().unwrap().success());
}
