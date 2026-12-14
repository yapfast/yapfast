//! The last successful registry fetch. Only its raw files are kept on disk.

use std::{
    fs::File,
    io::{BufReader, Read},
    path::Path,
    sync::Mutex,
    time::Duration,
};

use serde::{Deserialize, Serialize};

use super::{Catalog, fetch};

/// Reopening never extends the window in which installs or updates may use a copy.
pub const FRESH_FOR: Duration = Duration::from_secs(60);
const MAX_BYTES: usize = 8 * 1024 * 1024;
// A page may close and reopen before the first read is done. Let that read
// publish first, so reopening doesn't clone the same repository again.
static READ: Mutex<()> = Mutex::new(());

#[derive(Deserialize, Serialize)]
pub(super) struct Snapshot {
    pub(super) source: String,
    pub(super) rev: String,
    pub(super) index: String,
    pub(super) entries: Vec<(String, String)>,
    #[serde(with = "disk_icons")]
    pub(super) icons: Vec<(String, Vec<u8>)>,
}

impl Snapshot {
    pub(super) fn catalog(&self) -> Result<Catalog, String> {
        Catalog::read(
            &self.source,
            &self.rev,
            &self.index,
            &self.entries,
            &self.icons,
        )
        .map_err(|refusal| refusal.text())
    }

    fn fits(&self) -> bool {
        let metadata: usize = self
            .entries
            .iter()
            .map(|(path, text)| path.len() + text.len())
            .sum();
        let icons: usize = self
            .icons
            .iter()
            .map(|(path, bytes)| path.len() + bytes.len())
            .sum();
        self.source.len() + self.rev.len() + self.index.len() + metadata + icons < MAX_BYTES
    }
}

#[derive(Deserialize, Serialize)]
struct Cached {
    url: String,
    snapshot: Snapshot,
}

/// Reads a recent copy, or fetches and saves a new one. Refreshes always go
/// to Git. A cache failure never prevents opening a valid upstream catalog.
pub fn load_cached(url: &str, path: &Path, refresh: bool) -> Result<Catalog, String> {
    let _read = READ
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if !refresh && let Some(catalog) = from_disk(url, path) {
        return Ok(catalog);
    }

    let snapshot = fetch(url)?;
    let result = snapshot.catalog()?;
    if snapshot.fits() {
        let cached = Cached {
            url: url.to_owned(),
            snapshot,
        };
        if let Ok(bytes) = serde_json::to_vec(&cached)
            && bytes.len() <= MAX_BYTES
        {
            match crate::json_file::write_atomically(path, &bytes) {
                Ok(()) => return Ok(result),
                Err(error) => tracing::debug!(%error, "could not save the marketplace snapshot"),
            }
        }
    }
    // A successful refresh supersedes the old snapshot even if the new
    // catalog is too large for the cache.
    let _ = std::fs::remove_file(path);
    Ok(result)
}

fn from_disk(url: &str, path: &Path) -> Option<Catalog> {
    let file = File::open(path).ok()?;
    let metadata = file.metadata().ok()?;
    let modified = metadata.modified().ok()?;
    if metadata.len() > MAX_BYTES as u64 || modified.elapsed().ok()? >= FRESH_FOR {
        return None;
    }

    let cached: Cached =
        serde_json::from_reader(BufReader::new(file.take(MAX_BYTES as u64 + 1))).ok()?;
    if cached.url != url {
        return None;
    }
    let mut catalog = cached.snapshot.catalog().ok()?;
    let age = modified.elapsed().ok()?;
    if age >= FRESH_FOR {
        return None;
    }
    catalog.age = age;
    Some(catalog)
}

mod disk_icons {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use serde::{Deserialize, Deserializer, Serializer, de::Error, ser::SerializeSeq};

    pub fn serialize<S: Serializer>(
        icons: &[(String, Vec<u8>)],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let mut output = serializer.serialize_seq(Some(icons.len()))?;
        for (path, bytes) in icons {
            output.serialize_element(&(path, STANDARD.encode(bytes)))?;
        }
        output.end()
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<(String, Vec<u8>)>, D::Error> {
        let icons = Vec::<(String, Decoded)>::deserialize(deserializer)?;
        Ok(icons
            .into_iter()
            .map(|(path, Decoded(bytes))| (path, bytes))
            .collect())
    }

    #[derive(Deserialize)]
    struct Decoded(#[serde(deserialize_with = "decode")] Vec<u8>);

    fn decode<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
        let encoded = String::deserialize(deserializer)?;
        STANDARD.decode(encoded).map_err(D::Error::custom)
    }
}
