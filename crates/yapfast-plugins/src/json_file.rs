//! Writing one of the plugin system's JSON files, whole.
//!
//! Each file is written beside its destination and renamed over it so a
//! crash mid-write leaves the previous file whole.

use std::{fs::File, io::Write, path::Path};

use anyhow::{Context, Result};

/// Writes `bytes` to `path` so that a crash leaves either file whole.
///
/// The temporary file is in the same directory, so the rename is one `rename`
/// within one filesystem, and a reader never sees a half-written file.
pub(crate) fn write_atomically(path: &Path, bytes: &[u8]) -> Result<()> {
    write_with(path, |file| Ok(file.write_all(bytes)?))
}

/// Stream larger files straight to the temporary file. Only a successful
/// write publishes it.
pub(crate) fn write_with(path: &Path, write: impl FnOnce(&mut File) -> Result<()>) -> Result<()> {
    let directory = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(directory)
        .with_context(|| format!("could not make {}", directory.display()))?;
    let mut file = tempfile::NamedTempFile::new_in(directory)
        .with_context(|| format!("could not write beside {}", path.display()))?;
    write(file.as_file_mut()).with_context(|| format!("could not write {}", path.display()))?;
    file.as_file()
        .sync_all()
        .with_context(|| format!("could not flush {}", path.display()))?;
    file.persist(path)
        .map(|_| ())
        .with_context(|| format!("could not replace {}", path.display()))
}
