//! Builds the Go Live codec shims, the GIF thumbnail encoder, the video file
//! reader and the cameras against the libvpx, FFmpeg, dav1d, libyuv and
//! WebRTC headers in the same libwebrtc archive webrtc-sys links, so they
//! match its code, and the H264 encoder against x264 (vendor/x264-src).

use std::fmt::Write as _;
use std::{env, path::PathBuf, process::Command};

#[path = "build/translations.rs"]
mod translations;

fn main() {
    translations::compile();
    theme_template();
    for file in [
        "vp8.c",
        "h264.c",
        "clip.c",
        "decode.c",
        "av1.c",
        "video.c",
        "picture.c",
        "camera.cc",
        "hwenc.c",
        "desktop_windows.cc",
        "hwdec.c",
        "nvdec.c",
        "hevc.c",
        "video_hevc.c",
        "video_hevc.h",
    ] {
        println!("cargo:rerun-if-changed=native/{file}");
    }
    for name in [
        "YAPFAST_NATIVE_CACHE",
        "LK_CUSTOM_WEBRTC",
        "LK_DEBUG_WEBRTC",
    ] {
        println!("cargo:rerun-if-env-changed={name}");
    }
    let webrtc = webrtc_sys_build::webrtc_dir();
    // The core's shims can start before the bridge finishes downloading
    // the headers. Both use the same download lock.
    if !webrtc.exists() && webrtc_sys_build::custom_dir().is_none() {
        webrtc_sys_build::download_webrtc().expect("WebRTC headers");
    }
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "macos" {
        // As in the app's build.rs: libwebrtc's Objective-C categories need
        // -ObjC, or this crate's tests that list devices throw "unrecognized
        // selector".
        println!("cargo:rustc-link-arg=-ObjC");
        // The packager reads this from the build-script output reported by Cargo.
        std::fs::write(
            PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("webrtc-dir"),
            webrtc.as_os_str().as_encoded_bytes(),
        )
        .expect("record the WebRTC archive location for packaging");
    }
    let include = webrtc.join("include");
    let third_party = include.join("third_party");
    let mut picture = cc::Build::new();
    picture
        .file("native/picture.c")
        .include(third_party.join("libyuv/include"))
        .warnings(true);
    use_clang_cl(&mut picture);
    picture.compile("yapfast_picture");
    if target_os == "macos" {
        println!("cargo:rerun-if-changed=native/camera-macos.mm");
        println!("cargo:rerun-if-changed=native/audio-macos.c");
        cc::Build::new()
            .cpp(true)
            .file("native/camera-macos.mm")
            .include(third_party.join("libyuv/include"))
            .flag("-fobjc-arc")
            .std("c++20")
            .compile("yapfast_camera");
        cc::Build::new()
            .file("native/audio-macos.c")
            .compile("yapfast_audio");
        println!("cargo:rustc-link-lib=framework=CoreFoundation");
    }
    // Linux captures through V4L2, and Windows through DirectShow, both in
    // the same module of the libwebrtc archive.
    if matches!(target_os.as_str(), "linux" | "windows") {
        let mut camera = cc::Build::new();
        camera
            .cpp(true)
            .file("native/camera.cc")
            .include(&include)
            .include(third_party.join("abseil-cpp"))
            .include(third_party.join("libyuv/include"))
            .std("c++20")
            .flag("-Wno-deprecated-declarations")
            // libwebrtc's headers mark some pointers and not others.
            .flag("-Wno-nullability-completeness")
            .warnings(true);
        use_clang_cl(&mut camera);
        // The toolchain sets its own hardening mode.
        for (key, value) in webrtc_sys_build::webrtc_defines() {
            if key != "_LIBCPP_HARDENING_MODE" {
                camera.define(&key, value.as_deref());
            }
        }
        camera.compile("yapfast_camera");
        // DirectShow's device list reads each camera's name and path as a
        // VARIANT; webrtc-sys links the rest.
        if target_os == "windows" {
            println!("cargo:rustc-link-lib=dylib=oleaut32");
        }
    }
    println!("cargo::rustc-check-cfg=cfg(hwenc)");
    println!("cargo::rustc-check-cfg=cfg(hwenc_desktop)");
    println!("cargo::rustc-check-cfg=cfg(hwdec)");
    println!("cargo::rustc-check-cfg=cfg(hevcdec)");
    if std::env::var_os("CARGO_FEATURE_DISCORD").is_none() {
        return;
    }
    if target_os == "macos" {
        println!("cargo:rerun-if-changed=native/hwenc-macos.c");
        println!("cargo:rerun-if-changed=native/stream-audio-macos.m");
        cc::Build::new()
            .file("native/stream-audio-macos.m")
            .flag("-fobjc-arc")
            .compile("yapfast_stream_audio");
        println!("cargo:rerun-if-changed=native/decode-macos.c");
        cc::Build::new()
            .file("native/hwenc-macos.c")
            .file("native/decode-macos.c")
            .include(third_party.join("libyuv/include"))
            .compile("yapfast_hwenc");
        println!("cargo:rustc-cfg=hwenc");
    }
    // FFmpeg's hardware encoders, VA-API decoders and HEVC decoder, where
    // ffmpeg-src builds them: hwenc.c, hwdec.c, hevc.c and video_hevc.c see
    // only their headers, with FFmpeg's names prefixed as in the library.
    if std::env::var("DEP_FFMPEG_ENCODERS").as_deref() == Ok("1") {
        let mut ffmpeg = cc::Build::new();
        use_clang_cl(&mut ffmpeg);
        ffmpeg
            .include(third_party.join("libyuv/include"))
            .file("native/hwenc.c")
            .file("native/hevc.c")
            .file("native/video_hevc.c")
            .warnings(true);
        if target_os == "linux" {
            ffmpeg.file("native/hwdec.c");
        }
        let folders = std::env::var_os("DEP_FFMPEG_INCLUDE").expect("ffmpeg-src's headers");
        ffmpeg.includes(std::env::split_paths(&folders));
        let rename = std::env::var("DEP_FFMPEG_RENAME").expect("ffmpeg-src's renames");
        // clang-cl, for Windows, spells the flags as MSVC does.
        if ffmpeg.get_compiler().is_like_msvc() {
            ffmpeg.flag("/std:c17").flag(format!("/FI{rename}"));
        } else {
            ffmpeg.flag("-std=c17").flag("-include").flag(&rename);
        }
        ffmpeg.compile("yapfast_hwenc");
        if target_os == "windows" {
            let mut desktop = cc::Build::new();
            use_clang_cl(&mut desktop);
            desktop
                .cpp(true)
                .std("c++20")
                .file("native/desktop_windows.cc")
                .compile("yapfast_desktop");
            for lib in ["d3d11", "dxgi", "runtimeobject", "windowsapp"] {
                println!("cargo:rustc-link-lib=dylib={lib}");
            }
        }
        println!("cargo:rustc-cfg=hwenc");
        // hwenc.c alone takes the screen's own pixels; hwenc-macos.c doesn't.
        println!("cargo:rustc-cfg=hwenc_desktop");
        if target_os == "linux" {
            // It uses nv-codec-headers beside FFmpeg's, and nothing of FFmpeg.
            cc::Build::new()
                .file("native/nvdec.c")
                .includes(std::env::split_paths(&folders))
                .std("c17")
                .warnings(true)
                .compile("yapfast_nvdec");
            println!("cargo:rustc-cfg=hwdec");
        }
        println!("cargo:rustc-cfg=hevcdec");
    }
    let os = match target_os.as_str() {
        "windows" => "win",
        "macos" => "mac",
        _ => "linux",
    };
    let arch = match std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        _ => "x64",
    };
    let mut codecs = cc::Build::new();
    if std::env::var("DEP_FFMPEG_ENCODERS").as_deref() == Ok("1") {
        codecs.define("YAPFAST_FILE_HEVC", None);
    }
    codecs
        .file("native/vp8.c")
        .file("native/h264.c")
        .file("native/clip.c")
        .file("native/decode.c")
        .file("native/av1.c")
        .file("native/video.c")
        .include(third_party.join("libvpx/source/libvpx"))
        // x264-src's build script hands over its headers' folder.
        .include(std::env::var_os("DEP_X264_INCLUDE").expect("x264-src's headers"))
        .include(third_party.join("ffmpeg"))
        .include(third_party.join("dav1d/libdav1d/include"))
        .include(third_party.join("libyuv/include"))
        // FFmpeg's configuration for the Chrome build libwebrtc uses.
        .include(third_party.join(format!("ffmpeg/chromium/config/Chrome/{os}/{arch}")))
        .warnings(true);
    if target_os == "macos" {
        println!("cargo:rerun-if-changed=native/video-macos.c");
        println!("cargo:rerun-if-changed=native/av1-encode-macos.c");
        println!("cargo:rerun-if-changed=native/file-audio-macos.c");
        println!("cargo:rerun-if-changed=native/file-audio-macos.h");
        codecs
            .file("native/video-macos.c")
            .file("native/av1-encode-macos.c")
            .file("native/file-audio-macos.c")
            .include(third_party.join("libaom/source/libaom"))
            .include(third_party.join("opus/src/include"))
            .define("YAPFAST_MACOS_CODECS", None)
            .define("YAPFAST_FILE_HEVC", None);
        println!("cargo:rustc-cfg=hevcdec");
    }
    use_clang_cl(&mut codecs);
    codecs.compile("yapfast_codecs");
}

// camera.cc uses Clang-only warning flags, which cl.exe rejects. Switch only
// cc's own MSVC default to clang-cl; a person's compiler choice wins.
fn use_clang_cl(build: &mut cc::Build) {
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") || has_explicit_compiler() {
        return;
    }
    if build.get_compiler().is_like_clang() {
        return;
    }
    let clang_cl = find_clang_cl().unwrap_or_else(|| {
        panic!(
            "this MSVC build needs clang-cl; install LLVM for Windows and add its bin directory to PATH, or install Visual Studio's C++ Clang tools for Windows component"
        )
    });
    build.compiler(clang_cl);
}

fn has_explicit_compiler() -> bool {
    if env::var_os("CC").is_some() || env::var_os("CXX").is_some() {
        return true;
    }
    let Ok(target) = env::var("TARGET") else {
        return false;
    };
    let underscored_target = target.replace('-', "_");
    ["CC", "CXX"].iter().any(|variable| {
        env::var_os(format!("{variable}_{target}")).is_some()
            || env::var_os(format!("{variable}_{underscored_target}")).is_some()
    })
}

fn find_clang_cl() -> Option<PathBuf> {
    env::var_os("PATH")
        .and_then(|path| {
            env::split_paths(&path)
                .map(|folder| folder.join("clang-cl.exe"))
                .find(|path| path.is_file())
        })
        .or_else(|| {
            env::var_os("VCINSTALLDIR")
                .map(|vc| PathBuf::from(vc).join("Tools/Llvm/x64/bin/clang-cl.exe"))
                .filter(|path| path.is_file())
        })
        .or_else(|| {
            let vswhere = PathBuf::from(env::var_os("ProgramFiles(x86)")?)
                .join("Microsoft Visual Studio/Installer/vswhere.exe");
            let output = Command::new(vswhere)
                .args([
                    "-latest",
                    "-products",
                    "*",
                    "-find",
                    r"**\Llvm\**\clang-cl.exe",
                ])
                .output()
                .ok()?;
            if !output.status.success() {
                return None;
            }
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .map(|line| PathBuf::from(line.trim()))
                .find(|path| path.is_file())
        })
        .or_else(|| {
            env::var_os("ProgramFiles")
                .map(|folder| PathBuf::from(folder).join("LLVM/bin/clang-cl.exe"))
                .filter(|path| path.is_file())
        })
}

/// Lists `assets/themes/template/` for `yapfast theme new`, which writes a new
/// theme's folder from it: `OUT_DIR/theme_template.rs` holds each file's
/// path in the folder and its bytes.
fn theme_template() {
    let root =
        PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../assets/themes/template");
    println!("cargo:rerun-if-changed={}", root.display());
    let mut files = Vec::new();
    let mut folders = vec![root.clone()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).expect("assets/themes/template is there") {
            let path = entry.expect("assets/themes/template reads").path();
            if path
                .file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with('.'))
            {
                continue;
            }
            if path.is_dir() {
                folders.push(path);
            } else {
                let relative = path
                    .strip_prefix(&root)
                    .unwrap()
                    .components()
                    .map(|part| part.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/");
                files.push((relative, path.canonicalize().unwrap()));
            }
        }
    }
    files.sort();
    let mut out = String::from(
        "/// `assets/themes/template/`'s files: each path in the folder and its bytes.\n",
    );
    out.push_str("pub(crate) const TEMPLATE: &[(&str, &[u8])] = &[\n");
    for (relative, path) in &files {
        let _ = writeln!(
            out,
            "    ({relative:?}, include_bytes!({:?})),",
            path.display().to_string()
        );
    }
    out.push_str("];\n");
    let target = PathBuf::from(env::var("OUT_DIR").unwrap()).join("theme_template.rs");
    std::fs::write(target, out).expect("OUT_DIR is writable");
}
