//! Supply three 1080p MP4s with at least 30 pictures each in
//! YAPFAST_ATTACHMENT_TEST_DIR as file-{h264,hevc,av1}.mp4.
//! Run with WGPU_BACKEND=dx12 on Windows or gl on Linux.
use super::*;
use iced::advanced::renderer::{Headless, Renderer as _};
use std::{
    io::Cursor,
    process::Command,
    time::{Duration, Instant},
};
use yapfast_core::{
    frames::Writer,
    video::{Next, Video},
};

const CHILD: &str = "YAPFAST_ATTACHMENT_SLOTS";

fn open(codec: &str) -> Video<'static> {
    let root = std::path::PathBuf::from(std::env::var_os("YAPFAST_ATTACHMENT_TEST_DIR").unwrap());
    let bytes = std::fs::read(root.join(format!("file-{codec}.mp4"))).unwrap();
    Video::open(Cursor::new(bytes), false).unwrap()
}

#[test]
#[ignore = "needs hardware decoding, GPU rendering and three MP4 files"]
fn shared_attachment_textures() {
    let codecs = ["h264", "hevc", "av1"];
    if let Some(path) = std::env::var_os(CHILD) {
        let mut writer = Writer::open(path.as_ref()).unwrap();
        open(&std::env::var("YAPFAST_TEST_CODEC").unwrap()).test_attachment(&mut writer);
        return;
    }
    crate::renderer::choose(true);
    let mut renderer = iced::futures::executor::block_on(<Renderer as Headless>::new(
        iced::Font::DEFAULT,
        iced::Pixels(16.),
        Some("wgpu"),
    ))
    .unwrap();
    for codec in codecs {
        let frames = Arc::new(Frames::create(320, 180).unwrap());
        frames.accept_yuv();
        let mut worker = Command::new(std::env::current_exe().unwrap())
            .args(["shared_attachment_textures", "--ignored", "--nocapture"])
            .env("YAPFAST_TEST_CODEC", codec)
            .env(CHILD, frames.path().unwrap())
            .spawn()
            .unwrap();
        let mut reference = open(codec);
        let mut targets = Targets::default();
        for (width, height) in [(320, 180), (160, 90)] {
            if width == 160 {
                reference.seek(0).unwrap();
            }
            let bounds =
                Rectangle::new(iced::Point::ORIGIN, Size::new(width as f32, height as f32));
            let mut count = 0;
            for _ in 0..15 {
                let Next::Picture(Some(pts)) = reference.decode().unwrap() else {
                    panic!("expected picture")
                };
                let deadline = Instant::now() + Duration::from_secs(10);
                let ((slot, empty), time) = loop {
                    if let Some(frame) = frames.take_video(|w, h, pixels, slot| {
                        assert_eq!((w, h), (width, height));
                        (slot, pixels.is_empty())
                    }) {
                        break frame;
                    }
                    assert!(
                        worker.try_wait().unwrap().is_none() && Instant::now() < deadline,
                        "worker stopped"
                    );
                    std::thread::sleep(Duration::from_millis(1));
                };
                assert_eq!(time, pts, "{codec}");
                renderer.reset(bounds);
                let Some(slot) = slot else { continue };
                assert_eq!(empty, slot.token != 0);
                let handle = Handle::from_rgba(width, height, bytes::Bytes::new());
                targets.prepare(&mut renderer, slot, &handle, (width, height));
                if !empty {
                    continue;
                }
                count += 1;
                crate::renderer::draw_video(
                    &mut renderer,
                    1,
                    raster::Image::new(handle),
                    bounds,
                    bounds,
                );
                let actual = renderer.screenshot(Size::new(width, height), 1., Color::BLACK);
                let mut expected = vec![0; actual.len()];
                reference.picture(&mut expected, width, height).unwrap();
                let error = actual
                    .iter()
                    .zip(&expected)
                    .map(|(a, b)| f64::from(a.abs_diff(*b)))
                    .sum::<f64>()
                    / actual.len() as f64;
                assert!(error < 12.0, "{codec} {pts} ms: mean error {error}");
            }
            assert!(
                count >= 5,
                "{codec} {width}x{height}: {count} shared frames"
            );
        }
        assert!(worker.wait().unwrap().success());
    }
}
