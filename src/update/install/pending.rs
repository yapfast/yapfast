//! Publish a complete update with one rename. At startup trust neither the
//! cached metadata nor the file: authenticate again and hash the exact copy
//! that goes to the platform installer.
use std::{fs, io::Read};
use yapfast_iced::{UpdateChannel, UpdateChoices};

use super::*;
use crate::update::Version;

/// An installer can exit without changing the program. Detect the old
/// version coming back instead of scheduling another idle restart.
pub fn previous_install(root: &Path, version: &str) -> Result<(), UpdateError> {
    let marker = root.join("update.attempt");
    if !marker.is_file() {
        return Ok(());
    }
    let previous = read(&marker, 128);
    fs::remove_file(marker)?;
    if previous? == version {
        return Err(tr("The update stopped partway.").into());
    }
    Ok(())
}

#[test]
fn a_failed_installer_is_reported_once() {
    let root = tempfile::tempdir().unwrap();
    let marker = root.path().join("update.attempt");
    fs::write(&marker, "1.0").unwrap();
    assert!(previous_install(root.path(), "1.0").is_err());
    assert!(previous_install(root.path(), "1.0").is_ok());
    fs::write(&marker, "1.0").unwrap();
    assert!(previous_install(root.path(), "1.1").is_ok());
}

pub fn folder(root: &Path) -> PathBuf {
    root.join("update.pending")
}

/// Only remove files written by the updater, never an unrelated directory
/// or the contents of a directory link.
pub fn discard(path: &Path) -> std::io::Result<()> {
    if !fs::symlink_metadata(path)?.is_dir() {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    for name in [
        "tag",
        "name",
        "signature",
        "sums",
        "payload",
        "commit",
        "digest",
        "program",
    ] {
        match fs::remove_file(path.join(name)) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }
    fs::remove_dir(path)
}

pub fn cleanup(root: &Path) {
    remove_stale_staging(root, ".tmp");
    if let Ok(exe) = crate::update::rebuild::program()
        && let Some(dir) = exe.parent()
    {
        remove_stale_staging(dir, ".tmp");
    }
    remove_stale_staging(&std::env::temp_dir().join("yapfast-update"), ".exe");
    if let Some(app) = std::env::var_os("APPIMAGE").map(PathBuf::from)
        && let Some(dir) = app.parent()
    {
        remove_stale_staging(dir, ".part");
    }
}

pub async fn stage(
    root: &Path,
    client: &reqwest::Client,
    release: &Release,
    target: &Target,
    progress: &Progress,
) -> Result<(), UpdateError> {
    let verified = verified(client, release, target, progress).await?;
    let temp = tempfile::Builder::new()
        .prefix(STAGING_PREFIX)
        .suffix(".tmp")
        .tempdir_in(root)?;
    fs::write(temp.path().join("tag"), &release.tag)?;
    fs::write(temp.path().join("name"), &target.asset().name)?;
    fs::write(temp.path().join("sums"), verified.sums)?;
    fs::write(temp.path().join("signature"), verified.signed)?;
    let file = temp.path().join("payload");
    if retry_locked(|| fs::rename(&verified.part, &file)).is_err() {
        fs::copy(&verified.part, &file)?;
    }
    retry_locked(|| fs::rename(temp.path(), folder(root)))?;
    progress.stage(Stage::Staged)?;
    Ok(())
}

pub(crate) fn read(path: &Path, limit: u64) -> Result<String, UpdateError> {
    let mut text = String::new();
    fs::File::open(path)?
        .take(limit + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > limit {
        return Err(UpdateError::Invalid);
    }
    Ok(text)
}

pub(crate) fn copy_checked(from: &Path, to: &Path, expected: &str) -> Result<(), UpdateError> {
    let mut output = fs::File::create(to)?;
    if hash_copy(from, &mut output)? != expected {
        return Err(UpdateError::Invalid);
    }
    output.sync_all()?;
    Ok(())
}

pub(crate) fn hash_copy(from: &Path, mut output: impl Write) -> Result<String, UpdateError> {
    let mut input = retry_locked(|| fs::File::open(from))?;
    let mut hash = Sha256::new();
    let mut buffer = [0; BLOCK];
    loop {
        let n = input.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
        output.write_all(&buffer[..n])?;
    }
    Ok(hex(&hash.finalize()))
}

pub(super) fn manifest(dir: &Path) -> Result<(Release, String), UpdateError> {
    let tag = read(&dir.join("tag"), 128)?;
    let name = read(&dir.join("name"), 256)?;
    let sums = read(&dir.join("sums"), 1 << 20)?;
    let signed = read(&dir.join("signature"), signature::LIMIT)?;
    let release = Release {
        version: Version::parse(&tag).ok_or(UpdateError::Invalid)?,
        tag,
        assets: [name.as_str(), "SHA256SUMS.txt", signature::FILE]
            .map(|file| Asset {
                name: file.to_owned(),
                url: String::new(),
                size: 0,
            })
            .into(),
        notes: String::new(),
        page: String::new(),
    };
    signature::verify(&signature::KEYS, sums.as_bytes(), &signed, &release)?;
    let expected = parse_sums(&sums)
        .remove(&name)
        .ok_or(UpdateError::Invalid)?;
    Ok((release, expected))
}

pub async fn resume(
    root: &Path,
    runtime: &BackgroundRuntime,
    choices: &UpdateChoices,
) -> Result<Option<Prepared>, UpdateError> {
    let dir = folder(root);
    let (release, expected) = manifest(&dir)?;
    let build = crate::build_info::current();
    let current = Version::parse(build.version()).ok_or(UpdateError::Invalid)?;
    if !choices.automatic
        || choices.channel == UpdateChannel::Source
        || !matches!(
            crate::update::decide(
                std::slice::from_ref(&release),
                &current,
                build.channel(),
                choices.channel == UpdateChannel::Nightly,
                choices.skipped.as_deref()
            ),
            crate::update::Outcome::Available(_)
        )
    {
        return Ok(None);
    }
    let target = target(&release)?;
    let part = target.staging()?;
    let progress = Progress::default();
    progress.stage(Stage::Testing)?;
    copy_checked(&dir.join("payload"), &part, &expected)?;
    progress
        .done
        .store(fs::metadata(&part)?.len(), Ordering::Relaxed);
    let prepared = apply(runtime, &target, part, &progress).await?;
    if matches!(prepared, Prepared::Installer { .. }) {
        fs::File::create_new(root.join("update.attempt"))?.write_all(build.version().as_bytes())?;
    }
    Ok(Some(prepared))
}
