//! Compile the gettext sources into a shared sorted index and one text
//! buffer per language. The window borrows directly from these buffers.

use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::PathBuf,
};

#[path = "po.rs"]
mod po;

pub fn compile() {
    let root = "../../assets/translations";
    println!("cargo:rerun-if-changed={root}");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let mut catalogs = BTreeMap::new();
    for dir in fs::read_dir(root).unwrap() {
        let dir = dir.unwrap().path();
        if dir.is_dir() {
            let code = dir.file_name().unwrap().to_str().unwrap().to_owned();
            let source = fs::read_to_string(dir.join("LC_MESSAGES/yapfast-ui.po")).unwrap();
            catalogs.insert(code, po::parse(&source));
        }
    }

    // One slot per (context, English text). Equal adjacent offsets mark
    // missing translations. Plural forms share a slot, separated by NUL.
    let keys: BTreeSet<_> = catalogs
        .values()
        .flat_map(|entries| entries.keys())
        .collect();
    let index: Vec<_> = keys.into_iter().collect();
    fs::write(out.join("keys.rs"), format!("&{index:?}")).unwrap();
    for (code, entries) in &catalogs {
        let mut offsets = vec![0_u32];
        let mut text = String::new();
        for &key in &index {
            if let Some(forms) = entries.get(key) {
                text.push_str(&forms.join("\0"));
            }
            offsets.push(u32::try_from(text.len()).expect("catalog larger than 4 GiB"));
        }
        let table = format!("Catalog {{ offsets: &{offsets:?}, text: {text:?} }}");
        fs::write(out.join(format!("{code}.rs")), table).unwrap();
    }
}
