//! Fixtures for integration tests that run the real plugin helper.
//!
//! Build the helper in the test profile or set `YAPFAST_PLUGINS` to its path.
//! To run one suite on Linux, substitute its name for `plugins_runtime`.
//!
//! ```sh
//! nix develop path:./nix --command cargo build --locked --profile fast -p yapfast-plugin-host
//! nix develop path:./nix --command cargo test --locked --profile fast -p yapfast-core \
//!   --features plugins --test plugins_runtime
//! ```

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

pub fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../testing/plugins")
        .join(name)
}

/// Cargo runs tests under either `deps` or `build/<crate>/<hash>/out`.
/// Look for the helper in the same profile, respecting an explicit override.
pub fn locate() -> PathBuf {
    if let Some(path) = std::env::var_os("YAPFAST_PLUGINS") {
        let path = PathBuf::from(path);
        assert!(
            path.is_file(),
            "YAPFAST_PLUGINS names {}, which isn't a file",
            path.display()
        );
        return path;
    }
    let exe = std::env::current_exe().expect("a path to the test binary");
    let name = format!("yapfast-plugins{}", std::env::consts::EXE_SUFFIX);
    exe.ancestors()
        .skip(1)
        .map(|dir| dir.join(&name))
        .find(|path| path.is_file())
        .expect("build with `cargo build -p yapfast-plugin-host` or set YAPFAST_PLUGINS")
}

/// Serialize tests sharing the process-wide helper and safe-mode flags.
pub fn helper() -> MutexGuard<'static, ()> {
    static ENVIRONMENT: Mutex<()> = Mutex::new(());
    let guard = ENVIRONMENT.lock().unwrap_or_else(PoisonError::into_inner);
    let path = locate();
    if std::env::var_os("YAPFAST_PLUGINS").is_none() {
        // SAFETY: tests using the helper take this guard before spawning any
        // workers and keep it through shutdown. Only the first sets the path.
        unsafe { std::env::set_var("YAPFAST_PLUGINS", path) };
    }
    guard
}
