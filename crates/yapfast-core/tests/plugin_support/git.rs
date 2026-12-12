use std::path::Path;
use std::process::Command;

/// Initialises a repository in `directory` with everything in it committed, and
/// returns the commit.
pub fn commit(directory: &Path) -> String {
    for arguments in [
        vec!["init", "--quiet", "--initial-branch", "main"],
        vec!["add", "-A"],
        vec![
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.org",
            "commit",
            "--no-gpg-sign",
            "--quiet",
            "-m",
            "Plugin fixture",
        ],
    ] {
        let status = Command::new("git")
            .args(&arguments)
            .current_dir(directory)
            .status()
            .expect("git is in the dev shell");
        assert!(status.success(), "git {arguments:?}");
    }
    let output = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(directory)
        .output()
        .expect("git is in the dev shell");
    assert!(output.status.success(), "git rev-parse HEAD");
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}
