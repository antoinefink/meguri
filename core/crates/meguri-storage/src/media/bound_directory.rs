//! Descriptor-relative media recovery. A renamed directory remains pinned;
//! pathname substitution can only refuse recovery, never redirect its writes.
use super::{MediaError, Result, case_fold::safe_component};
use std::{ffi::{CStr, CString}, fs::{self, File}, os::{fd::{AsRawFd, FromRawFd}, unix::{fs::{MetadataExt, OpenOptionsExt}}}, path::{Path, PathBuf}};

pub(super) struct BoundDirectory {
    pub file: File,
    path: PathBuf,
}
impl BoundDirectory {
    pub fn open(path: &Path) -> Result<Self> {
        let file = fs::OpenOptions::new().read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC).open(path)?;
        let directory = Self { file, path: path.into() };
        directory.validate()?;
        Ok(directory)
    }
    pub fn validate(&self) -> Result<()> {
        let held = self.file.metadata()?;
        let named = fs::symlink_metadata(&self.path)?;
        if !named.is_dir() || held.dev() != named.dev() || held.ino() != named.ino() {
            return Err(MediaError::NameTaken);
        }
        Ok(())
    }
    fn name(name: &str) -> Result<CString> {
        if !safe_component(name) { return Err(MediaError::InvalidName); }
        CString::new(name).map_err(|_| MediaError::InvalidName)
    }
    pub fn open_file(&self, name: &str) -> Result<Option<File>> {
        let name = Self::name(name)?;
        // SAFETY: live descriptor and terminated single-component name.
        let fd = unsafe { libc::openat(self.file.as_raw_fd(), name.as_ptr(), libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC) };
        if fd < 0 {
            let error = std::io::Error::last_os_error();
            if error.kind() == std::io::ErrorKind::NotFound || error.raw_os_error() == Some(libc::ELOOP) { return Ok(None); }
            return Err(error.into());
        }
        // SAFETY: openat returned a new owned descriptor.
        let file = unsafe { File::from_raw_fd(fd) };
        if !file.metadata()?.is_file() { return Ok(None); }
        Ok(Some(file))
    }
    pub fn unlink(&self, name: &str) -> Result<()> {
        let name = Self::name(name)?;
        // SAFETY: live descriptor and terminated single-component name.
        if unsafe { libc::unlinkat(self.file.as_raw_fd(), name.as_ptr(), 0) } != 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        self.file.sync_all()?;
        Ok(())
    }
    pub fn names(&self) -> Result<Vec<String>> {
        // openat creates an independent directory offset, unlike dup.
        // SAFETY: live descriptor and a static terminated path.
        let fd = unsafe { libc::openat(self.file.as_raw_fd(), c".".as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC) };
        if fd < 0 { return Err(std::io::Error::last_os_error().into()); }
        // SAFETY: fdopendir takes ownership on success.
        let stream = unsafe { libc::fdopendir(fd) };
        if stream.is_null() {
            let error = std::io::Error::last_os_error();
            // SAFETY: fdopendir failed without consuming this descriptor.
            unsafe { libc::close(fd) };
            return Err(error.into());
        }
        let mut names = Vec::new();
        let result = loop {
            // SAFETY: errno is thread-local; stream remains live until closed.
            #[cfg(target_os = "linux")]
            unsafe { *libc::__errno_location() = 0; }
            #[cfg(target_vendor = "apple")]
            unsafe { *libc::__error() = 0; }
            // SAFETY: this stream is live and exclusively owned.
            let entry = unsafe { libc::readdir(stream) };
            if entry.is_null() {
                let error = std::io::Error::last_os_error();
                break if error.raw_os_error() == Some(0) { Ok(()) } else { Err(error) };
            }
            // SAFETY: readdir's name is terminated and valid until its next call.
            let name = unsafe { CStr::from_ptr((*entry).d_name.as_ptr()) };
            if let Ok(name) = name.to_str() && safe_component(name) { names.push(name.into()); }
        };
        // SAFETY: stream is owned here, and closes fd too.
        unsafe { libc::closedir(stream) };
        result?;
        names.sort();
        Ok(names)
    }
    /// Copy independent bytes, then publish using the existing no-replace move.
    /// The trash source remains owned until binding and registration succeed.
    pub fn copy_new(&self, source: &mut File, name: &str, random: &dyn meguri_model::rng::RandomSource) -> Result<()> {
        let (temporary, mut output) = loop {
            let temporary = format!(".meguri-tmp-media-{:016x}", random.next_u64());
            let c_name = Self::name(&temporary)?;
            // SAFETY: live descriptor; O_EXCL creates only our temporary inode.
            let fd = unsafe { libc::openat(self.file.as_raw_fd(), c_name.as_ptr(), libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC, 0o600) };
            if fd >= 0 {
                // SAFETY: openat returned a new descriptor owned only here.
                break (temporary, unsafe { File::from_raw_fd(fd) });
            }
            let error = std::io::Error::last_os_error();
            if error.kind() != std::io::ErrorKind::AlreadyExists { return Err(error.into()); }
        };
        let result = (|| {
            std::io::copy(source, &mut output)?;
            crate::atomic_file::full_sync(&output)?;
            self.validate()?;
            meguri_model::faultpoint!("media.restore.before_publish")?;
            self.validate()?;
            meguri_model::faultpoint!("media.restore.after_binding_check")?;
            crate::atomic_file::move_new_in(&self.file, temporary.as_ref(), name.as_ref())?;
            self.validate()
        })();
        // A post-rename sync/binding error retains the original trash payload.
        if result.is_err() { let _ = self.unlink(&temporary); }
        result
    }
}
