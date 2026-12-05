//! The local user's Linux socket, with locked, identity-checked cleanup.

use anyhow::{Context, Result, bail, ensure};
use std::{
    fs::{File, Metadata},
    io,
    os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::net::{UnixListener, UnixStream};

pub(super) type Stream = UnixStream;

pub(super) fn runtime_directory() -> PathBuf {
    ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"]
        .into_iter()
        .filter_map(std::env::var_os)
        .find(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"))
}

/// The lock coordinates Yapfast processes; probing the socket also respects
/// Discord and other RPC servers, which do not take our lock.
pub(super) struct Socket {
    listener: UnixListener,
    pub(super) path: PathBuf,
    identity: Metadata,
    _lock: File,
}

impl Socket {
    #[expect(
        clippy::needless_pass_by_ref_mut,
        reason = "the Windows accept() replaces its pipe instance, and serve() calls both alike"
    )]
    pub(super) async fn accept(&mut self) -> Result<UnixStream> {
        let (stream, _) = self.listener.accept().await?;
        ensure!(
            stream
                .peer_cred()
                .is_ok_and(|peer| peer.uid() == self.identity.uid()),
            "RPC client belongs to another user"
        );
        Ok(stream)
    }

    pub(super) async fn bind(directory: &Path) -> Result<Self> {
        let uid = std::fs::metadata("/proc/self")
            .context("could not determine the RPC socket owner")?
            .uid();
        let mut failures = Vec::new();
        for slot in 0..10 {
            let path = directory.join(format!("discord-ipc-{slot}"));
            let lock_path = directory.join(format!("yapfast-discord-ipc-{slot}.lock"));
            let mut record = |reason: &dyn std::fmt::Display| {
                failures.push(format!("{}: {reason}", path.display()));
            };
            use std::os::unix::fs::OpenOptionsExt;
            let lock = match File::options()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&lock_path)
            {
                Ok(lock) => lock,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    // A replaced lock must neither follow a symlink nor
                    // block opening a FIFO.
                    let lock = match File::options()
                        .write(true)
                        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
                        .open(&lock_path)
                    {
                        Ok(lock) => lock,
                        Err(error) => {
                            record(&format_args!("opening {}: {error}", lock_path.display()));
                            continue;
                        }
                    };
                    let lock_context = || format!("checking {}", lock_path.display());
                    let metadata = lock.metadata().with_context(lock_context)?;
                    let link = std::fs::symlink_metadata(&lock_path).with_context(lock_context)?;
                    if !link.is_file() || metadata.uid() != uid || !same_file(&metadata, &link) {
                        record(&format_args!("unusable lock {}", lock_path.display()));
                        continue;
                    }
                    lock
                }
                Err(error) => {
                    record(&format_args!("creating {}: {error}", lock_path.display()));
                    continue;
                }
            };
            if let Err(error) = lock.try_lock() {
                record(&format_args!("locking {}: {error}", lock_path.display()));
                continue;
            }
            if let Ok(metadata) = std::fs::symlink_metadata(&path) {
                if !metadata.file_type().is_socket() || metadata.uid() != uid {
                    record(&"path is not a socket owned by this user");
                    continue;
                }
                // A live server with a full backlog must not block a Tokio
                // worker while we look for a free slot.
                match tokio::time::timeout(Duration::from_millis(100), UnixStream::connect(&path))
                    .await
                {
                    Ok(Err(error)) if error.kind() == io::ErrorKind::ConnectionRefused => {
                        if !std::fs::symlink_metadata(&path)
                            .is_ok_and(|now| same_file(&metadata, &now))
                        {
                            record(&"socket changed while checking whether it was stale");
                            continue;
                        }
                        std::fs::remove_file(&path)
                            .with_context(|| format!("removing stale socket {}", path.display()))?;
                    }
                    probe => {
                        match probe {
                            Ok(Ok(_)) => record(&"another server is listening"),
                            Ok(Err(error)) => record(&format_args!("probing socket: {error}")),
                            Err(_) => record(&"socket probe timed out"),
                        }
                        continue;
                    }
                }
            }
            let listener = match UnixListener::bind(&path) {
                Ok(listener) => listener,
                Err(error) => {
                    record(&error);
                    continue;
                }
            };
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
                .with_context(|| format!("setting socket permissions on {}", path.display()))?;
            let identity = std::fs::symlink_metadata(&path)
                .with_context(|| format!("checking socket identity at {}", path.display()))?;
            return Ok(Self {
                listener,
                path,
                identity,
                _lock: lock,
            });
        }
        bail!(
            "could not bind a Discord IPC socket: {}",
            failures.join("; ")
        )
    }
}

fn same_file(left: &Metadata, right: &Metadata) -> bool {
    left.ino() == right.ino() && left.dev() == right.dev()
}

impl Drop for Socket {
    fn drop(&mut self) {
        if std::fs::symlink_metadata(&self.path).is_ok_and(|now| same_file(&self.identity, &now)) {
            let _ = std::fs::remove_file(&self.path);
        }
        // Leave the lock inode in place: unlinking a locked file would let
        // another process create a second independent lock for the same slot.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn bind_failure_reports_socket_name_and_os_error() {
        let directory = tempfile::tempdir().unwrap();
        let missing = directory.path().join("missing");
        let error = Socket::bind(&missing)
            .await
            .err()
            .expect("the socket directory does not exist")
            .to_string();
        assert!(error.contains(&missing.join("discord-ipc-0").display().to_string()));
        assert!(error.contains(&io::Error::from_raw_os_error(libc::ENOENT).to_string()));
    }
}
