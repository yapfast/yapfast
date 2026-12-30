//! Exercise the same offline manifest check that the authoring CLI uses.

use std::process::Command;

#[test]
fn validate_a_local_manifest_without_opening_its_script() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("yapfast-plugin.json");
    let check = |text: &str| {
        std::fs::write(&path, text).unwrap();
        Command::new(env!("CARGO_BIN_EXE_yapfast-plugins"))
            .arg("check-manifest")
            .arg(&path)
            .output()
            .unwrap()
    };
    let valid = r#"{"api":2,"id":"com.example.hello","name":"Hello","version":"1.0.0","script":"plugin.js"}"#;
    let result = check(valid);
    assert!(result.status.success(), "{:?}", result.stderr);
    let invalid = valid.replace("plugin.js", "../outside.js");
    assert!(!check(&invalid).status.success());
}
