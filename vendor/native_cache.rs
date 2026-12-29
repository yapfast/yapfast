//! Optional local cache of MSVC archives. Keep generated headers and Cargo
//! metadata in each build's OUT_DIR, even on a hit.
use sha2::{Digest, Sha256};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::Command,
};

pub fn compile(name: &str, build: &cc::Build, inputs: &[&Path], compile: impl FnOnce()) {
    println!("cargo:rerun-if-env-changed=YAPFAST_NATIVE_CACHE");
    println!("cargo:rerun-if-changed=../native_cache.rs");
    let Some(root) = env::var_os("YAPFAST_NATIVE_CACHE").map(PathBuf::from) else {
        return compile();
    };
    if !root.is_absolute()
        || env::var("TARGET").unwrap() != "x86_64-pc-windows-msvc"
        || env::var("DEBUG").unwrap() != "false"
    {
        return compile();
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let archive = out.join(format!("{name}.lib"));
    let entry = key(build, inputs, &out).and_then(|key| {
        let dir = root.join(name).join(key);
        fs::create_dir_all(&dir)?;
        let lock = fs::File::create(dir.join("lock"))?;
        lock.lock()?;
        Ok((dir, lock))
    });
    let (dir, _lock) = match entry {
        Ok(entry) => entry,
        Err(e) => {
            println!("cargo:warning={name} cache unavailable: {e}");
            return compile();
        }
    };
    let cached = dir.join("archive.lib");
    let checksum = dir.join("archive.sha256");
    if fs::read(&checksum)
        .is_ok_and(|expected| digest(&cached).is_ok_and(|actual| actual == expected))
        && fs::copy(&cached, &archive).is_ok()
    {
        println!("Native cache hit: {name}");
        println!("cargo:rustc-link-search=native={}", out.display());
        println!("cargo:rustc-link-lib=static={name}");
        return;
    }
    compile();
    let temp = dir.join("building.lib");
    if let Err(e) = fs::copy(&archive, &temp)
        .and_then(|_| fs::write(checksum, digest(&temp)?))
        .and_then(|_| fs::rename(temp, cached))
    {
        println!("cargo:warning=could not cache {name}: {e}");
    }
}

fn digest(file: &Path) -> io::Result<Vec<u8>> {
    let mut hash = Sha256::new();
    hash_file(&mut hash, file)?;
    Ok(hash.finalize().to_vec())
}

fn key(build: &cc::Build, inputs: &[&Path], out: &Path) -> io::Result<String> {
    let mut hash = Sha256::new();
    let compiler = build.get_compiler();
    // Ignore only the generated include directory's profile-specific prefix.
    let args = compiler
        .args()
        .iter()
        .map(|arg| {
            arg.to_string_lossy()
                .replace(out.to_string_lossy().as_ref(), "$OUT")
        })
        .collect::<Vec<_>>();
    hash.update(format!(
        "{:?} {args:?} {:?}",
        compiler.path(),
        compiler
            .get_envs()
            .filter(|(key, _)| !key.eq_ignore_ascii_case("PATH"))
            .collect::<Vec<_>>()
    ));
    hash.update(env::current_dir()?.as_os_str().as_encoded_bytes());
    for name in [
        "NASM",
        "INCLUDE",
        "LIB",
        "CL",
        "_CL_",
        "WindowsSDKVersion",
        "VCToolsVersion",
        "ARFLAGS",
    ] {
        println!("cargo:rerun-if-env-changed={name}");
        hash.update(format!("{name}={:?}", env::var_os(name)));
    }
    for name in [
        "TARGET",
        "CARGO_CFG_TARGET_FEATURE",
        "CARGO_ENCODED_RUSTFLAGS",
    ] {
        hash.update(format!("{name}={:?}", env::var_os(name)));
    }
    let version = Command::new(compiler.path())
        .arg(if compiler.is_like_clang() {
            "--version"
        } else {
            "/?"
        })
        .output()?;
    hash.update(version.stdout);
    hash.update(version.stderr);
    if !compiler.is_like_msvc() {
        return Err(io::Error::other("unsupported compiler"));
    }
    if env::var("CARGO_PKG_NAME").unwrap() != "webrtc-sys" {
        let nasm = Command::new(env::var_os("NASM").unwrap_or_else(|| "nasm".into()))
            .arg("-v")
            .output()?;
        hash.update(nasm.stdout);
    }
    for path in [
        Path::new("build.rs"),
        Path::new("../native_cache.rs"),
        Path::new("../../Cargo.lock"),
    ]
    .into_iter()
    .chain(inputs.iter().copied())
    {
        hash_tree(&mut hash, path)?;
    }
    use std::fmt::Write;
    let mut key = String::with_capacity(64);
    for byte in hash.finalize() {
        write!(key, "{byte:02x}").unwrap();
    }
    Ok(key)
}

fn hash_tree(hash: &mut Sha256, path: &Path) -> io::Result<()> {
    hash.update(format!("{path:?}"));
    if path.is_dir() {
        let mut entries = fs::read_dir(path)?
            .map(|entry| entry.map(|e| e.path()))
            .collect::<io::Result<Vec<_>>>()?;
        entries.sort_unstable();
        for entry in entries {
            hash_tree(hash, &entry)?;
        }
    } else {
        hash_file(hash, path)?;
    }
    Ok(())
}

fn hash_file(hash: &mut Sha256, path: &Path) -> io::Result<()> {
    let file = fs::File::open(path)?;
    hash.update(file.metadata()?.len().to_le_bytes());
    let mut reader = io::BufReader::new(file);
    loop {
        use io::BufRead;
        let bytes = reader.fill_buf()?;
        if bytes.is_empty() {
            break;
        }
        hash.update(bytes);
        let len = bytes.len();
        reader.consume(len);
    }
    Ok(())
}
