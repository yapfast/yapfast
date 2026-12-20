//! Local Cargo builds only. The checkout, remote and executable are never
//! taken from downloaded metadata or the user's data directory.
use super::{
    UpdateError,
    install::{Prepared, Progress, Stage, pending},
};

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn command(name: &str) -> Command {
    let mut cmd = Command::new(name);
    cmd.current_dir(root())
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .env("GIT_TERMINAL_PROMPT", "0");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

fn git(args: &[&str]) -> Result<String, UpdateError> {
    let output = command("git")
        .args(args)
        .output()
        .map_err(|_| UpdateError::Source)?;
    if !output.status.success() {
        return Err(UpdateError::Source);
    }
    Ok(String::from_utf8(output.stdout)
        .map_err(|_| UpdateError::Source)?
        .trim()
        .to_owned())
}

pub fn program() -> Result<PathBuf, UpdateError> {
    let exe = std::env::current_exe()?;
    if crate::build_info::current().channel() != crate::build_info::Channel::Development
        || !exe.starts_with(root().join("target"))
        || exe.file_stem() != Some("yapfast".as_ref())
    {
        return Err(UpdateError::Source);
    }
    Ok(exe)
}

fn checkout() -> Result<(), UpdateError> {
    program()?;
    let remote = git(&["remote", "get-url", "origin"])?;
    if !matches!(
        remote.as_str(),
        "https://github.com/yapfast/yapfast" | "https://github.com/yapfast/yapfast.git"
    ) || git(&["branch", "--show-current"])? != "main"
        || git(&["rev-parse", "--abbrev-ref", "@{u}"])? != "origin/main"
    {
        return Err(UpdateError::Source);
    }
    Ok(())
}

fn clean(status: &str) -> Result<(), UpdateError> {
    if status.is_empty() {
        Ok(())
    } else {
        Err(UpdateError::Dirty)
    }
}

fn check_tree() -> Result<(), UpdateError> {
    checkout()?;
    clean(&git(&[
        "status",
        "--porcelain",
        "--untracked-files=normal",
    ])?)
}

pub fn latest() -> Result<Option<String>, UpdateError> {
    checkout()?;
    let listing = git(&["ls-remote", "--exit-code", "origin", "refs/heads/main"])?;
    let sha = listing
        .split_whitespace()
        .next()
        .filter(|s| s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or(UpdateError::Source)?;
    let built = option_env!("YAPFAST_BUILD_COMMIT").unwrap_or_default();
    Ok((built.is_empty() || !sha.starts_with(built)).then(|| sha.to_owned()))
}

pub fn build(sha: &str, progress: &Progress) -> Result<(), UpdateError> {
    check_tree()?;
    git(&["fetch", "--no-tags", "origin", "main"])?;
    if git(&["rev-parse", "FETCH_HEAD"])? != sha {
        return Err(UpdateError::Source);
    }
    check_tree()?;
    git(&["merge-base", "--is-ancestor", "HEAD", sha])?;
    git(&["merge", "--ff-only", "--no-overwrite-ignore", sha])?;
    check_tree()?;
    let exe = program()?;
    let target = root().join("target/auto-update");
    progress.record("Building");
    let status = command("cargo")
        .args(["build", "--release", "--locked"])
        .env("CARGO_TARGET_DIR", &target)
        .stdout(Stdio::null())
        .status()
        .map_err(|_| UpdateError::Build)?;
    if !status.success() {
        return Err(UpdateError::Build);
    }
    check_tree()?;
    if git(&["rev-parse", "HEAD"])? != sha {
        return Err(UpdateError::Source);
    }
    let built = target
        .join("release")
        .join(exe.file_name().ok_or(UpdateError::Source)?);
    progress.stage(Stage::Testing)?;
    let digest = pending::hash_copy(&built, std::io::sink())?;
    let temp = tempfile::Builder::new()
        .prefix(".yapfast-download-")
        .suffix(".tmp")
        .tempdir_in(exe.parent().ok_or(UpdateError::Source)?)?;
    fs::write(temp.path().join("commit"), sha)?;
    fs::write(temp.path().join("digest"), digest)?;
    rename(&built, &temp.path().join("program"))?;
    rename(temp.path(), &exe.with_extension("update"))?;
    progress.stage(Stage::Staged)?;
    Ok(())
}

fn rename(from: &Path, to: &Path) -> std::io::Result<()> {
    super::install::retry_locked(|| fs::rename(from, to))
}

pub fn apply(exe: &Path) -> Result<Prepared, UpdateError> {
    check_tree()?;
    let dir = exe.with_extension("update");
    let commit = pending::read(&dir.join("commit"), 40)?;
    if commit != git(&["rev-parse", "HEAD"])? || commit != git(&["rev-parse", "origin/main"])? {
        return Err(UpdateError::Source);
    }
    let digest = pending::read(&dir.join("digest"), 64)?;
    let part = tempfile::Builder::new()
        .suffix(std::env::consts::EXE_SUFFIX)
        .tempfile_in(exe.parent().ok_or(UpdateError::Source)?)?
        .into_temp_path();
    pending::copy_checked(&dir.join("program"), &part, &digest)?;
    super::install::smoke_test(&part)?;
    check_tree()?;
    if git(&["rev-parse", "HEAD"])? != commit {
        return Err(UpdateError::Source);
    }
    let old = exe.with_extension("update.old");
    if old.exists() {
        return Err(UpdateError::Storage);
    }
    tracing::info!(state = "Applying", "replacing local build");
    rename(exe, &old)?;
    if let Err(error) = rename(&part, exe) {
        rename(&old, exe)?;
        return Err(error.into());
    }
    Ok(Prepared::Replaced(exe.to_owned()))
}

#[test]
fn staged_unstaged_and_untracked_edits_block_rebuilds() {
    assert!(clean("").is_ok());
    for status in ["M  src/main.rs", " M Cargo.lock", "?? notes", "UU file"] {
        assert_eq!(clean(status), Err(UpdateError::Dirty));
    }
}
