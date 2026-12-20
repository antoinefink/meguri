use super::{Result, TransferError};
use crate::policy::{Artifact, FileIdentity};
use meguri_storage::{
    StorageError,
    atomic_file::{self, AtomicFile, Purpose},
};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{Read, Write},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::Path,
};

pub(super) fn identity(path: &Path) -> Result<FileIdentity> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.file_type().is_file() || meta.nlink() != 1 {
        return Err(TransferError::Artifact);
    }
    let mut file = File::open(path)?;
    let opened = file.metadata()?;
    if opened.dev() != meta.dev() || opened.ino() != meta.ino() {
        return Err(TransferError::Artifact);
    }
    let mut hash = Sha256::new();
    let mut length = 0u64;
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        length = length.checked_add(n as u64).ok_or(TransferError::Artifact)?;
        hash.update(&buffer[..n]);
    }
    let after = fs::symlink_metadata(path)?;
    if after.dev() != meta.dev()
        || after.ino() != meta.ino()
        || length != meta.len()
        || after.ctime() != meta.ctime()
        || after.ctime_nsec() != meta.ctime_nsec()
    {
        return Err(TransferError::Artifact);
    }
    Ok(FileIdentity {
        length,
        sha256: hash.finalize().into(),
    })
}
pub(super) fn artifact(path: &Path) -> Result<Artifact> {
    Ok(Artifact {
        name: path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or(TransferError::Artifact)?
            .into(),
        identity: identity(path)?,
    })
}
pub(super) fn check(path: &Path, expected: &Artifact) -> Result<()> {
    if identity(path)? != expected.identity {
        return Err(TransferError::Artifact);
    }
    Ok(())
}
/// A new independent inode, durable before its reference/intent is published.
pub(super) fn retain(source: &Path, destination: &Path) -> Result<Artifact> {
    let expected = identity(source)?;
    let mut output = AtomicFile::new(destination, Purpose::Stage)?;
    let mut input = File::open(source)?;
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let n = input.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        output.file_mut().write_all(&buffer[..n])?;
    }
    output.publish_new(|path| {
        if identity(path).map_err(|_| StorageError::Io {
            detail: "retained artifact check failed".into(),
        })? != expected
        {
            return Err(StorageError::Io {
                detail: "retained artifact changed".into(),
            });
        }
        Ok(())
    })?;
    fs::set_permissions(destination, fs::Permissions::from_mode(0o400))?;
    atomic_file::full_sync(&File::open(destination)?)?;
    atomic_file::sync_directory(destination.parent().ok_or(TransferError::Artifact)?)?;
    artifact(destination)
}
pub(super) fn directory(path: &Path) -> Result<()> {
    let mut missing = Vec::new();
    let mut ancestor = path;
    loop {
        match ancestor.symlink_metadata() {
            Ok(m) if m.file_type().is_dir() => break,
            Ok(_) => return Err(TransferError::Artifact),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                missing.push(ancestor.to_owned());
                ancestor = ancestor.parent().ok_or(TransferError::Artifact)?;
            }
            Err(e) => return Err(e.into()),
        }
    }
    fs::create_dir_all(path)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    for created in &missing {
        atomic_file::sync_directory(created)?;
    }
    atomic_file::sync_directory(ancestor)?;
    Ok(())
}
pub(super) fn valid_name(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', '\0'])
}
/// Counts compressed-source reads independently. A changed/truncated retained
/// file cannot be treated as the candidate whose identity was confirmed.
pub(super) struct FileStream {
    file: File,
    expected: FileIdentity,
    hash: Sha256,
    length: u64,
    ended: bool,
}
impl FileStream {
    pub fn new(path: &Path, expected: FileIdentity) -> Result<Self> {
        if identity(path)? != expected {
            return Err(TransferError::Artifact);
        }
        Ok(Self {
            file: File::open(path)?,
            expected,
            hash: Sha256::new(),
            length: 0,
            ended: false,
        })
    }
}
impl futures_core::Stream for FileStream {
    type Item = std::io::Result<bytes::Bytes>;
    fn poll_next(
        mut self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        use std::task::Poll;
        if self.ended {
            return Poll::Ready(None);
        }
        let mut buffer = [0u8; 64 * 1024];
        match self.file.read(&mut buffer) {
            Ok(0) => {
                self.ended = true;
                let digest: [u8; 32] = self.hash.clone().finalize().into();
                if self.length != self.expected.length || digest != self.expected.sha256 {
                    Poll::Ready(Some(Err(std::io::Error::other("upload artifact changed"))))
                } else {
                    Poll::Ready(None)
                }
            }
            Ok(n) => {
                self.length += n as u64;
                self.hash.update(&buffer[..n]);
                if self.length > self.expected.length {
                    self.ended = true;
                    return Poll::Ready(Some(Err(std::io::Error::other("upload artifact grew"))));
                }
                Poll::Ready(Some(Ok(bytes::Bytes::copy_from_slice(&buffer[..n]))))
            }
            Err(e) => {
                self.ended = true;
                Poll::Ready(Some(Err(e)))
            }
        }
    }
}

/// Copy only the recorded bytes into a caller-owned disposable inode. The
/// digest covers the bytes written, never a pathname checked before reopening.
pub(super) fn snapshot(
    source: &Path,
    destination: &Path,
    expected: &FileIdentity,
    cancel: &meguri_engine::CancelToken,
) -> Result<()> {
    cancel.check()?;
    let mut input = open_source(source, expected)?;
    snapshot_open(&mut input, destination, expected, cancel)
}

/// O_NONBLOCK prevents a replaced FIFO from blocking before fstat can refuse it.
pub(super) fn open_source(source: &Path, expected: &FileIdentity) -> Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    let input = fs::OpenOptions::new().read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(source)?;
    let meta = input.metadata()?;
    if !meta.file_type().is_file() || meta.nlink() != 1 || meta.len() != expected.length {
        return Err(TransferError::Artifact);
    }
    Ok(input)
}

/// Hash the actual bytes from the held descriptor, including after unlink.
pub(super) fn snapshot_open(
    input: &mut File,
    destination: &Path,
    expected: &FileIdentity,
    cancel: &meguri_engine::CancelToken,
) -> Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    cancel.check()?;
    let mut output = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(destination)?;
    let mut hash = Sha256::new();
    let mut length = 0u64;
    let mut buffer = [0u8; 64 * 1024];
    loop {
        cancel.check()?;
        let n = input.read(&mut buffer)?;
        if n == 0 { break; }
        length = length.checked_add(n as u64).ok_or(TransferError::Artifact)?;
        if length > expected.length { return Err(TransferError::Artifact); }
        output.write_all(&buffer[..n])?;
        hash.update(&buffer[..n]);
    }
    let digest: [u8; 32] = hash.finalize().into();
    if length != expected.length || digest != expected.sha256 {
        return Err(TransferError::Artifact);
    }
    output.set_permissions(fs::Permissions::from_mode(0o400))?;
    atomic_file::full_sync(&output)?;
    atomic_file::sync_directory(destination.parent().ok_or(TransferError::Artifact)?)?;
    cancel.check()?;
    Ok(())
}

#[cfg(test)]
mod snapshot_tests {
    use super::*;
    use meguri_engine::CancelToken;

    #[test]
    fn snapshot_hashes_the_copied_bytes_and_owns_an_independent_inode() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source.colpkg");
        let destination = root.path().join("copy.colpkg");
        fs::write(&source, b"synthetic retained package").unwrap();
        let expected = identity(&source).unwrap();
        let mut held = open_source(&source, &expected).unwrap();
        let source_inode = held.metadata().unwrap().ino();
        fs::remove_file(&source).unwrap();
        // Replacing the old pathname cannot change which bytes the worker reads.
        fs::write(&source, b"Synthetic retained package").unwrap();
        snapshot_open(&mut held, &destination, &expected, &CancelToken::default()).unwrap();
        assert_ne!(fs::metadata(&destination).unwrap().ino(), source_inode);
        assert_eq!(identity(&destination).unwrap(), expected);
        assert_eq!(fs::metadata(&destination).unwrap().permissions().mode() & 0o777, 0o400);
        // A same-length replacement cannot reuse the recorded proof.
        fs::write(&source, b"Synthetic retained package").unwrap();
        assert!(matches!(snapshot(&source, &root.path().join("refused.colpkg"), &expected,
            &CancelToken::default()), Err(TransferError::Artifact)));
    }

    #[test]
    fn open_snapshot_refuses_changed_bytes_after_unlink() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source.colpkg");
        fs::write(&source, b"synthetic retained package").unwrap();
        let expected = identity(&source).unwrap();
        let mut held = open_source(&source, &expected).unwrap();
        let mut writer = fs::OpenOptions::new().write(true).open(&source).unwrap();
        fs::remove_file(&source).unwrap();
        writer.write_all(b"Synthetic retained package").unwrap();
        assert!(matches!(snapshot_open(&mut held, &root.path().join("refused.colpkg"), &expected,
            &CancelToken::default()), Err(TransferError::Artifact)));
    }

    #[test]
    fn snapshot_refuses_links_truncation_and_cancellation() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source.colpkg");
        let alias = root.path().join("alias.colpkg");
        let destination = root.path().join("copy.colpkg");
        fs::write(&source, b"synthetic retained package").unwrap();
        let expected = identity(&source).unwrap();
        std::os::unix::fs::symlink(&source, &alias).unwrap();
        assert!(snapshot(&alias, &destination, &expected, &CancelToken::default()).is_err());
        fs::remove_file(&alias).unwrap();
        fs::hard_link(&source, &alias).unwrap();
        assert!(matches!(snapshot(&source, &destination, &expected, &CancelToken::default()),
            Err(TransferError::Artifact)));
        fs::remove_file(&alias).unwrap();
        let cancel = CancelToken::default();
        cancel.cancel();
        assert!(matches!(snapshot(&source, &destination, &expected, &cancel), Err(TransferError::Cancelled)));
        fs::write(&source, b"truncated").unwrap();
        assert!(matches!(snapshot(&source, &destination, &expected, &CancelToken::default()),
            Err(TransferError::Artifact)));
        assert!(!destination.exists());
    }
}
