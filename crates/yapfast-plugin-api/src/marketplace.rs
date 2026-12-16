//! Registry file conventions shared by the marketplace and the helper's
//! entry verifier. Each caller decides which repositories it may read.

/// The file at the repository's root that says what it lists.
pub const INDEX: &str = "index.json";
/// The folder the per-plugin entry files sit in, one `<id>.json` each.
pub const ENTRIES: &str = "plugins";
/// The folder the icons sit in, one `<id>.webp` each.
pub const ICONS: &str = "icons";

/// An icon is 128 by 128 (`docs/plugins/marketplace.md`).
pub const ICON_SIDE: u32 = 128;
/// An icon is at most 24 KiB (`docs/plugins/marketplace.md`).
pub const ICON_BYTES: usize = 24 << 10;

/// The id an entry's file names: `plugins/com.example.word-filter.json` is
/// `com.example.word-filter`.
pub fn id_of(file: &str) -> Option<&str> {
    let name = file.rsplit('/').next()?;
    let id = name.strip_suffix(".json")?;
    (!id.is_empty()).then_some(id)
}

/// A folder inside a repository: relative, `/`-separated, never climbing out.
pub fn inside(path: &str) -> bool {
    !path.starts_with('/')
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != ".." && !part.contains('\\'))
}

pub fn is_hex(text: &str, length: usize) -> bool {
    text.len() == length && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// The licenses a listing may name: OSI-approved ids, and the `-only` and
/// `-or-later` forms SPDX writes them in. A registry's CI refuses anything
/// else, so a plugin under another license stays a URL install.
const OSI: [&str; 24] = [
    "AFL-3.0",
    "AGPL-3.0",
    "Apache-2.0",
    "Artistic-2.0",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "BSL-1.0",
    "CDDL-1.0",
    "EPL-1.0",
    "EPL-2.0",
    "EUPL-1.2",
    "GPL-2.0",
    "GPL-3.0",
    "ISC",
    "LGPL-2.1",
    "LGPL-3.0",
    "MIT",
    "MPL-2.0",
    "MS-PL",
    "NCSA",
    "OFL-1.1",
    "OSL-3.0",
    "PostgreSQL",
    "Zlib",
];

/// Whether a license expression names only OSI-approved licenses, as
/// `MIT`, `GPL-3.0-or-later` or `MIT OR Apache-2.0` do.
pub fn osi_approved(expression: &str) -> bool {
    let mut ids = 0;
    for part in expression.split([' ', '(', ')']) {
        let id = part.trim();
        if id.is_empty() || id == "OR" || id == "AND" || id == "WITH" {
            continue;
        }
        ids += 1;
        if !osi_id(id) {
            return false;
        }
    }
    ids > 0
}

fn osi_id(id: &str) -> bool {
    // SPDX writes the GNU licenses as `GPL-3.0-or-later` and the others as
    // they are, so what is left after the suffix is the id an OSI list has.
    let base = id
        .strip_suffix("-or-later")
        .or_else(|| id.strip_suffix("-only"))
        .or_else(|| id.strip_suffix('+'))
        .unwrap_or(id);
    OSI.iter().any(|known| known.eq_ignore_ascii_case(base))
}

/// The width and height a WebP's header gives, from its first chunk: `VP8X`
/// for an extended file, `VP8 ` for a lossy one, `VP8L` for a lossless one.
/// Only the header is read, so a listing's icon is measured without being
/// decoded.
pub fn webp_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 30 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
        return None;
    }
    match &bytes[12..16] {
        b"VP8X" => Some((
            u32::from_le_bytes([bytes[24], bytes[25], bytes[26], 0]) + 1,
            u32::from_le_bytes([bytes[27], bytes[28], bytes[29], 0]) + 1,
        )),
        // The lossy header starts after a three-byte frame tag, with 14 bits
        // of width and of height, each followed by two bits of scaling.
        b"VP8 " if bytes[23..26] == [0x9d, 0x01, 0x2a] => Some((
            u32::from(u16::from_le_bytes([bytes[26], bytes[27]]) & 0x3fff),
            u32::from(u16::from_le_bytes([bytes[28], bytes[29]]) & 0x3fff),
        )),
        // The lossless header packs both, one less than the size, in 14 bits.
        b"VP8L" if bytes[20] == 0x2f => {
            let bits = u32::from_le_bytes([bytes[21], bytes[22], bytes[23], bytes[24]]);
            Some(((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1))
        }
        _ => None,
    }
}
