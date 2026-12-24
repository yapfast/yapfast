//! Which build of Yapfast this is: its version, its channel, and the commit
//! it was built from. Settings shows it under the sections, and
//! `yapfast --version` prints it, so a report says at once whether it comes
//! from a stable release, a nightly or a build from source.
//!
//! The channel follows from how the build was made, not from a guess at its
//! version: Cargo.toml's version is a stable release's only after
//! `scripts/set-version`, so a checkout's would read as one. The release
//! packaging (`scripts/build-windows`, `nix/package.nix`'s release build and
//! the Arch PKGBUILD) sets `YAPFAST_RELEASE`, and `build.rs` passes that on;
//! every other build is a development build. A nightly's version names it.

use yapfast_core::i18n::later;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const COMMIT: Option<&str> = option_env!("YAPFAST_BUILD_COMMIT");
const DATE: Option<&str> = option_env!("YAPFAST_BUILD_DATE");
const RELEASE: bool = option_env!("YAPFAST_BUILD_RELEASE").is_some();

/// `cargo run` builds only the selected executable. Ask the same Cargo to
/// check the helper for changes before the window can start a plugin.
/// Packaged builds and launches outside this checkout need no toolchain.
#[cfg(feature = "plugins")]
pub fn build_plugin_helper_for_cargo_run() -> anyhow::Result<()> {
    use anyhow::Context;
    use std::env;
    use std::ffi::OsStr;

    if RELEASE
        || env::var_os("CARGO_MANIFEST_DIR").as_deref()
            != Some(OsStr::new(env!("CARGO_MANIFEST_DIR")))
        || env::var_os("CARGO").as_deref() != Some(OsStr::new(env!("CARGO")))
        || env::var_os("YAPFAST_PLUGINS").is_some()
    {
        return Ok(());
    }
    // Keep --target-dir and custom profiles such as fast and measure.
    let exe = env::current_exe()?;
    let dir = exe.parent().context("missing Cargo profile directory")?;
    let target = dir.parent().context("missing Cargo target directory")?;
    let profile = dir.file_name().context("missing Cargo profile")?;
    let profile = if profile == "debug" {
        OsStr::new("dev")
    } else {
        profile
    };

    // Cargo sets the app's package metadata for `run`. Passing it back to
    // Cargo invalidates build scripts that track these variables (ring).
    let mut cargo = std::process::Command::new(env!("CARGO"));
    for (key, _) in env::vars_os() {
        if key
            .to_str()
            .is_some_and(|k| k.starts_with("CARGO_PKG_") || k.starts_with("CARGO_MANIFEST_"))
        {
            cargo.env_remove(key);
        }
    }
    let status = cargo
        .env_remove("OUT_DIR")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(["build", "--locked", "--bin", "yapfast-plugins", "--profile"])
        .arg(profile)
        .arg("--target-dir")
        .arg(target)
        .status()
        .context("could not start Cargo for the plugin helper")?;
    anyhow::ensure!(
        status.success(),
        "could not build the plugin helper ({status})"
    );
    Ok(())
}

/// How many characters of a commit's hash Yapfast shows.
const SHORT_COMMIT: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    /// A release with no prerelease part in its version.
    Stable,
    /// A build of `main` that the Nightly workflow published.
    Nightly,
    /// Any other release with a prerelease part, such as `0.5.0-rc.1`.
    Prerelease,
    /// A build from a checkout, such as `cargo run`.
    Development,
}

#[cfg_attr(
    not(feature = "desktop"),
    allow(dead_code, reason = "only the window shows the parts")
)]
impl Channel {
    pub fn label(self) -> &'static str {
        match self {
            Channel::Stable => later("Stable"),
            Channel::Nightly => later("Nightly"),
            Channel::Prerelease => later("Pre-release"),
            Channel::Development => later("Development build"),
        }
    }

    /// How loud the window draws the label: 0 for a release, 1 for a
    /// prerelease, 2 for a development build.
    pub fn tone(self) -> i32 {
        match self {
            Channel::Stable => 0,
            Channel::Nightly | Channel::Prerelease => 1,
            Channel::Development => 2,
        }
    }
}

pub struct BuildInfo<'a> {
    version: &'a str,
    release: bool,
    commit: Option<&'a str>,
    date: Option<&'a str>,
}

/// This build's own.
pub fn current() -> BuildInfo<'static> {
    BuildInfo::new(VERSION, RELEASE, COMMIT, DATE)
}

#[cfg_attr(
    not(feature = "desktop"),
    allow(dead_code, reason = "only the window shows the parts")
)]
impl<'a> BuildInfo<'a> {
    pub fn new(
        version: &'a str,
        release: bool,
        commit: Option<&'a str>,
        date: Option<&'a str>,
    ) -> Self {
        Self {
            version,
            release,
            // Cut to its short form, as Git shows it, but not through a
            // character: a hash is ASCII, and anything else is left whole.
            commit: commit
                .map(str::trim)
                .filter(|commit| !commit.is_empty())
                .map(|commit| commit.get(..SHORT_COMMIT).unwrap_or(commit)),
            date: date.map(str::trim).filter(|date| !date.is_empty()),
        }
    }

    pub fn version(&self) -> &str {
        self.version
    }

    pub fn channel(&self) -> Channel {
        if self.version.contains("-nightly.") {
            Channel::Nightly
        } else if !self.release {
            Channel::Development
        } else if self.version.contains('-') {
            Channel::Prerelease
        } else {
            Channel::Stable
        }
    }

    /// The first line: a release's version, as its tag names it, or a
    /// development build's commit, which says more than the version of the
    /// release it grew from.
    pub fn headline(&self) -> String {
        match (self.channel(), self.commit) {
            (Channel::Development, Some(commit)) => format!("Yapfast {commit}"),
            (Channel::Development, None) => "Yapfast".into(),
            _ => format!("Yapfast v{}", self.version),
        }
    }

    /// What follows the channel's label on the second line: the commit, which
    /// the first line has already given for a development build, and the day
    /// it was made.
    pub fn details(&self) -> String {
        let commit = self
            .commit
            .filter(|_| self.channel() != Channel::Development);
        [commit, self.date]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ")
    }

    /// Everything on one line, for a bug report and `--version`.
    pub fn summary(&self) -> String {
        let version = format!("Yapfast v{}", self.version);
        [
            Some(version.as_str()),
            Some(self.channel().label()),
            self.commit,
            self.date,
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build<'a>(
        version: &'a str,
        release: bool,
        commit: Option<&'a str>,
        date: Option<&'a str>,
    ) -> BuildInfo<'a> {
        BuildInfo::new(version, release, commit, date)
    }

    const COMMIT_FULL: &str = "59391f96a1b2c3d4e5f60718293a4b5c6d7e8f90";

    #[test]
    fn a_release_without_a_prerelease_part_is_stable() {
        let info = build("0.4.0", true, Some(COMMIT_FULL), Some("2026-11-07"));
        assert_eq!(info.channel(), Channel::Stable);
        assert_eq!(info.headline(), "Yapfast v0.4.0");
        assert_eq!(info.channel().label(), "Stable");
        assert_eq!(info.details(), "59391f96 · 2026-11-07");
        assert_eq!(
            info.summary(),
            "Yapfast v0.4.0 · Stable · 59391f96 · 2026-11-07"
        );
    }

    #[test]
    fn a_nightly_names_itself_in_its_version() {
        let info = build(
            "0.4.0-nightly.20261107.12",
            true,
            Some(COMMIT_FULL),
            Some("2026-11-07"),
        );
        assert_eq!(info.channel(), Channel::Nightly);
        assert_eq!(info.headline(), "Yapfast v0.4.0-nightly.20261107.12");
        assert_eq!(info.details(), "59391f96 · 2026-11-07");
        assert_eq!(
            info.summary(),
            "Yapfast v0.4.0-nightly.20261107.12 · Nightly · 59391f96 · 2026-11-07"
        );
    }

    #[test]
    fn a_nightly_is_one_even_if_the_release_flag_was_lost() {
        let info = build("0.4.0-nightly.20261107.12", false, None, None);
        assert_eq!(info.channel(), Channel::Nightly);
    }

    #[test]
    fn another_prerelease_is_a_prerelease() {
        let info = build("0.5.0-rc.1", true, None, None);
        assert_eq!(info.channel(), Channel::Prerelease);
        assert_eq!(info.channel().label(), "Pre-release");
        assert_eq!(info.channel().tone(), 1);
    }

    #[test]
    fn a_build_outside_the_release_packaging_is_a_development_build() {
        // Cargo.toml's version is a stable release's, so it can't tell.
        let info = build("0.4.0", false, Some(COMMIT_FULL), Some("2026-11-09"));
        assert_eq!(info.channel(), Channel::Development);
        assert_eq!(info.channel().label(), "Development build");
        assert_eq!(info.channel().tone(), 2);
        assert_eq!(info.headline(), "Yapfast 59391f96");
        // The commit is in the headline already.
        assert_eq!(info.details(), "2026-11-09");
        assert_eq!(
            info.summary(),
            "Yapfast v0.4.0 · Development build · 59391f96 · 2026-11-09"
        );
    }

    #[test]
    fn a_build_that_knows_no_commit_leaves_it_out() {
        let development = build("0.4.0", false, None, None);
        assert_eq!(development.headline(), "Yapfast");
        assert_eq!(development.details(), "");
        assert_eq!(development.summary(), "Yapfast v0.4.0 · Development build");
        let release = build("0.4.0", true, None, Some("2026-11-07"));
        assert_eq!(release.details(), "2026-11-07");
        assert_eq!(release.summary(), "Yapfast v0.4.0 · Stable · 2026-11-07");
    }

    #[test]
    fn a_commit_is_shortened_without_breaking_a_character() {
        assert_eq!(build("1.0.0", true, Some("abc"), None).commit, Some("abc"));
        assert_eq!(build("1.0.0", true, Some("  "), None).commit, None);
        assert_eq!(
            build("1.0.0", true, Some("0123456789\n"), None).commit,
            Some("01234567")
        );
        // Not a hash, but never a panic.
        assert!(build("1.0.0", true, Some("ééééé"), None).commit.is_some());
    }

    #[test]
    fn this_build_describes_itself() {
        let info = current();
        assert!(info.summary().starts_with("Yapfast v"));
        assert!(info.summary().contains(info.channel().label()));
    }
}
