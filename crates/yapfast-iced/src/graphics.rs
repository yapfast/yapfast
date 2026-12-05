//! Which renderer draws, chosen once as Yapfast starts: the GPU setting,
//! unless `--renderer` says otherwise for this start. A GPU that fails to
//! start ends the window (`Exit::UseSoftware`); `main` starts Yapfast again
//! on the CPU with the reason, and that start says so and turns the setting
//! off. The window system allows one renderer per process, so a changed
//! setting applies from the next start (Settings' Restart Yapfast).

use std::path::Path;

use crate::layout::Layout;

/// The renderer for this start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    pub gpu: bool,
    /// This start replaced one whose GPU failed: it tells of it.
    pub failed: bool,
}

/// What a start after a failed GPU says. The technical reason stays in the
/// log.
pub const NOTICE: &str =
    "The GPU renderer failed to start. Yapfast turned off Hardware Acceleration.";

/// The renderer `requested` (`--renderer`) or kept in `layout.json`; after
/// a GPU failure (`failure`), the CPU, with the setting turned off.
pub fn plan(root: &Path, requested: Option<bool>, failure: Option<String>) -> Plan {
    let saved = Layout::read(root).hardware_acceleration();
    let plan = choose(requested, saved, failure.is_some());
    if let Some(reason) = failure {
        tracing::warn!(%reason, "started on the CPU after the GPU failed");
        if saved {
            crate::layout::store(root, "hardware_acceleration", false);
            crate::layout::flush(root);
        }
    }
    plan
}

fn choose(requested: Option<bool>, saved: bool, failed: bool) -> Plan {
    let gpu = requested.unwrap_or(saved) && !failed;
    Plan {
        gpu,
        failed: failed && !gpu,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_setting_chooses_unless_the_flag_does() {
        assert!(!choose(None, false, false).gpu);
        assert!(choose(None, true, false).gpu);
        assert!(!choose(Some(false), true, false).gpu);
        assert!(choose(Some(true), false, false).gpu);
    }

    #[test]
    fn a_start_after_a_gpu_failure_draws_on_the_cpu_and_says_so() {
        let plan = choose(Some(false), true, true);
        assert_eq!(
            plan,
            Plan {
                gpu: false,
                failed: true
            }
        );
        assert!(!choose(None, false, false).failed);
    }

    #[test]
    fn new_and_legacy_layouts_enable_acceleration_by_default() {
        let folder = tempfile::tempdir().expect("a folder");
        assert!(plan(folder.path(), None, None).gpu);
        crate::layout::store(folder.path(), "gpu_rendering", false);
        crate::layout::store(folder.path(), "gpu_encoding", false);
        crate::layout::flush(folder.path());
        assert!(plan(folder.path(), None, None).gpu);
        crate::layout::store(folder.path(), "hardware_acceleration", false);
        crate::layout::flush(folder.path());
        assert!(!plan(folder.path(), None, None).gpu);
    }

    #[test]
    fn the_failure_turns_the_setting_off() {
        let folder = tempfile::tempdir().expect("a folder");
        crate::layout::store(folder.path(), "hardware_acceleration", true);
        crate::layout::flush(folder.path());
        assert!(plan(folder.path(), None, None).gpu);
        let after = plan(folder.path(), Some(false), Some("no adapter".into()));
        assert!(after.failed && !after.gpu);
        assert!(!Layout::read(folder.path()).hardware_acceleration());
    }
}
