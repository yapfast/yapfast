//! Links the Windows executable's icon and version information with the
//! available resource compiler. Tells the program which build it is.

use std::{env, fs, io, path::PathBuf, process::Command};

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-changed=build.rs");
    build_info();
    match env::var("CARGO_CFG_TARGET_OS").as_deref() {
        Ok("windows") => {
            println!("cargo:rerun-if-changed=packaging/windows/yapfast.rc");
            println!("cargo:rerun-if-changed=packaging/windows/yapfast.manifest");
            println!("cargo:rerun-if-changed=assets/icons/app/yapfast.ico");
            windows_resources()?;
        }
        Ok("macos") => {
            if env::var_os("CARGO_FEATURE_DESKTOP").is_some() {
                println!("cargo:rerun-if-changed=src/tray/status-item-macos.m");
                println!("cargo:rerun-if-changed=src/desktop-macos.m");
                cc::Build::new()
                    .file("src/tray/status-item-macos.m")
                    .file("src/desktop-macos.m")
                    .flag("-fobjc-arc")
                    .compile("yapfast_macos_desktop");
                println!("cargo:rustc-link-lib=framework=AppKit");
                println!("cargo:rustc-link-lib=framework=CoreGraphics");
                println!("cargo:rustc-link-lib=framework=CoreFoundation");
                println!("cargo:rustc-link-lib=framework=UserNotifications");
            }
            // Pull Objective-C categories out of the static WebRTC archive
            // when linking the app, including its codec factory extensions.
            println!("cargo:rustc-link-arg-bin=yapfast=-ObjC");
            let plist = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap())
                .join("packaging/macos/Info.plist");
            println!("cargo:rerun-if-changed={}", plist.display());
            // Terminal launches need the privacy usage strings too.
            for arg in [
                "-sectcreate",
                "__TEXT",
                "__info_plist",
                plist.to_str().unwrap(),
            ] {
                println!("cargo:rustc-link-arg-bin=yapfast=-Xlinker");
                println!("cargo:rustc-link-arg-bin=yapfast={arg}");
            }
        }
        _ => {}
    }
    Ok(())
}

/// Hands src/build_info.rs the commit and its date, and whether this is a
/// release build. Nix's sandbox has no Git, so nix/package.nix gives the
/// first two in `YAPFAST_COMMIT` and `YAPFAST_COMMIT_DATE`; a build in a
/// checkout asks Git for what they leave out. Without either, the build
/// names no commit. Only a release's packaging sets `YAPFAST_RELEASE`: every
/// other build, such as `cargo run`, is a development build.
fn build_info() {
    for name in ["YAPFAST_COMMIT", "YAPFAST_COMMIT_DATE", "YAPFAST_RELEASE"] {
        println!("cargo:rerun-if-env-changed={name}");
    }
    let mut commit = env::var("YAPFAST_COMMIT")
        .ok()
        .filter(|value| !value.is_empty());
    let mut date = env::var("YAPFAST_COMMIT_DATE")
        .ok()
        .filter(|value| !value.is_empty());
    if (commit.is_none() || date.is_none())
        && let Some((git_commit, git_date)) = checkout_info()
    {
        commit.get_or_insert(git_commit);
        date.get_or_insert(git_date);
    }
    if let Some(commit) = commit {
        println!("cargo:rustc-env=YAPFAST_BUILD_COMMIT={commit}");
    }
    if let Some(date) = date {
        println!("cargo:rustc-env=YAPFAST_BUILD_DATE={date}");
    }
    if env::var_os("YAPFAST_RELEASE").is_some_and(|release| !release.is_empty()) {
        println!("cargo:rustc-env=YAPFAST_BUILD_RELEASE=1");
    }
}

/// The commit this directory's own repository is at, and its date in UTC,
/// as Nix's `lastModifiedDate` is, so a commit has one date wherever it is
/// built. Edits to files aren't watched, so a build doesn't recompile the
/// program for them: the commit named is the one the checkout is on, with or
/// without changes on top.
fn checkout_info() -> Option<(String, String)> {
    let paths = git(&[
        "rev-parse",
        "--show-prefix",
        "--git-path",
        "HEAD",
        "--git-path",
        "logs/HEAD",
    ])?;
    let mut paths = paths.lines();
    // Only this directory's own repository counts: source unpacked inside
    // another one, as a package build may do, isn't at that one's commit.
    // `--show-prefix` is empty at a repository's top, also in a worktree.
    if !paths.next()?.is_empty() {
        return None;
    }
    // A new commit or a checkout moves HEAD, and appends to its log, which
    // also changes when HEAD stays on a branch that gains a commit.
    for path in paths.map(PathBuf::from).filter(|path| path.exists()) {
        println!("cargo:rerun-if-changed={}", path.display());
    }
    let info = git(&[
        "log",
        "-1",
        "--date=format-local:%Y-%m-%d",
        "--format=%H%n%cd",
    ])?;
    let mut lines = info.lines();
    Some((lines.next()?.to_owned(), lines.next()?.to_owned()))
}

/// What `git` prints for `arguments`, when it runs here and succeeds.
fn git(arguments: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .args(arguments)
        .env("TZ", "UTC")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()
}

fn windows_resources() -> io::Result<()> {
    let out = PathBuf::from(
        env::var_os("OUT_DIR")
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Cargo did not set OUT_DIR"))?,
    );
    let resources = out.join("yapfast.res");
    let script = out.join("yapfast.rc");
    let version = concat!(
        env!("CARGO_PKG_VERSION_MAJOR"),
        ",",
        env!("CARGO_PKG_VERSION_MINOR"),
        ",",
        env!("CARGO_PKG_VERSION_PATCH"),
        ",0"
    );
    // Expand the package version here so the resource compiler needs no preprocessor.
    let source = include_str!("packaging/windows/yapfast.rc")
        .replace("@VERSION_NUMBERS@", version)
        .replace("@VERSION_STRING@", env!("CARGO_PKG_VERSION"));
    fs::write(&script, source).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("could not write {}: {error}", script.display()),
        )
    })?;
    let status = match Command::new("llvm-rc")
        .current_dir("packaging/windows")
        .args(["-no-preprocess", "-FO"])
        .arg(&resources)
        .arg(&script)
        .status()
    {
        Ok(status) => status,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let rc = find_windows_rc().ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    "could not find llvm-rc or the Windows SDK's rc.exe",
                )
            })?;
            Command::new(rc)
                .current_dir("packaging/windows")
                .args(["/fo"])
                .arg(&resources)
                .arg(&script)
                .status()
                .map_err(|error| {
                    io::Error::new(error.kind(), format!("could not run rc.exe: {error}"))
                })?
        }
        Err(error) => {
            return Err(io::Error::new(
                error.kind(),
                format!("could not run llvm-rc: {error}"),
            ));
        }
    };
    if !status.success() {
        return Err(io::Error::other(format!(
            "resource compiler could not compile yapfast.rc ({status})"
        )));
    }
    // The MSVC linker takes compiled resources as an input.
    println!("cargo:rustc-link-arg-bins={}", resources.display());
    Ok(())
}

fn find_windows_rc() -> Option<PathBuf> {
    if let Some(vswhere) = env::var_os("ProgramFiles(x86)")
        .map(|folder| PathBuf::from(folder).join("Microsoft Visual Studio/Installer/vswhere.exe"))
        && let Ok(output) = Command::new(vswhere)
            .args([
                "-latest",
                "-products",
                "*",
                "-find",
                r"**\Windows Kits\10\bin\*\x64\rc.exe",
            ])
            .output()
        && output.status.success()
        && let Some(path) = String::from_utf8_lossy(&output.stdout)
            .lines()
            .map(|line| PathBuf::from(line.trim()))
            .find(|path| path.is_file())
    {
        return Some(path);
    }
    // The SDK is not one of vswhere's products, so look where its installer
    // puts it. `WindowsSdkDir` names the SDK only inside a developer command
    // prompt, which a build run from an ordinary shell does not have.
    let mut roots = Vec::new();
    if let Some(sdk) = env::var_os("WindowsSdkDir") {
        roots.push(PathBuf::from(sdk).join("bin"));
    }
    for variable in ["ProgramFiles(x86)", "ProgramFiles"] {
        if let Some(folder) = env::var_os(variable) {
            roots.push(PathBuf::from(folder).join("Windows Kits/10/bin"));
        }
    }
    let mut versions = roots
        .iter()
        .filter_map(|root| fs::read_dir(root).ok())
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect::<Vec<_>>();
    versions.sort();
    versions.reverse();
    versions
        .into_iter()
        .map(|version| version.join("x64/rc.exe"))
        .find(|path| path.is_file())
}
