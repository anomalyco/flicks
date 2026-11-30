//! No-follow directory operations used to publish and delete media. All relative names are
//! single components. Unix resolves them against directory descriptors; Windows pins each
//! ancestor without delete sharing, including across the no-replace rename.
use same_file::Handle;
use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::path::{Component, Path};
use std::sync::Arc;

pub(crate) struct Dir {
    file: File,
    #[cfg(windows)]
    path: std::path::PathBuf,
    #[cfg(windows)]
    _parent: Option<Arc<Dir>>,
}

impl Dir {
    pub(super) fn open(path: &Path) -> io::Result<Arc<Self>> {
        let anchor = path.ancestors().last().filter(|p| p.has_root()).ok_or(io::ErrorKind::InvalidInput)?;
        let mut dir = Arc::new(Self::anchor(anchor)?);
        for part in path.strip_prefix(anchor).map_err(io::Error::other)?.components() {
            let Component::Normal(name) = part else { return Err(io::ErrorKind::InvalidInput.into()) };
            dir = Arc::new(dir.child(name, false)?);
        }
        Ok(dir)
    }

    pub(super) fn create_parents(self: &Arc<Self>, relative: &Path) -> io::Result<Arc<Self>> {
        let mut dir = self.clone();
        for part in relative.components() {
            let Component::Normal(name) = part else { return Err(io::ErrorKind::InvalidInput.into()) };
            dir = Arc::new(dir.child(name, true)?);
        }
        Ok(dir)
    }

    pub(super) fn same(&self, other: &Self) -> io::Result<bool> {
        same(&self.file, &other.file)
    }
}

pub(super) fn same(first: &File, second: &File) -> io::Result<bool> {
    Ok(Handle::from_file(first.try_clone()?)? == Handle::from_file(second.try_clone()?)?)
}

#[cfg(unix)]
mod unix {
    use super::*;
    use rustix::fs::{AtFlags, FileType, Mode, OFlags, mkdirat, openat, statat, unlinkat};
    impl Dir {
        pub(super) fn anchor(path: &Path) -> io::Result<Self> {
            Ok(Self { file: File::open(path)? })
        }
        pub(super) fn child(&self, name: &OsStr, create: bool) -> io::Result<Self> {
            if create
                && let Err(e) = mkdirat(&self.file, name, Mode::from_raw_mode(0o755))
                && e != rustix::io::Errno::EXIST
            {
                return Err(e.into());
            }
            let fd = openat(
                &self.file,
                name,
                OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::empty(),
            )?;
            Ok(Self { file: fd.into() })
        }
        pub(in crate::api) fn file(&self, name: &OsStr, create: bool) -> io::Result<File> {
            let flags =
                if create { OFlags::RDWR | OFlags::CREATE | OFlags::EXCL } else { OFlags::RDONLY | OFlags::NONBLOCK };
            Ok(openat(&self.file, name, flags | OFlags::NOFOLLOW | OFlags::CLOEXEC, Mode::from_raw_mode(0o600))?.into())
        }
        pub(in crate::api) fn remove(&self, name: &OsStr) -> io::Result<()> {
            Ok(unlinkat(&self.file, name, AtFlags::empty())?)
        }
        pub(in crate::api) fn symlink(&self, name: &OsStr) -> io::Result<bool> {
            Ok(FileType::from_raw_mode(statat(&self.file, name, AtFlags::SYMLINK_NOFOLLOW)?.st_mode)
                == FileType::Symlink)
        }
        pub(in crate::api) fn move_new(&self, name: &OsStr, to: &Dir, new: &OsStr) -> io::Result<()> {
            #[cfg(any(target_os = "linux", target_vendor = "apple"))]
            {
                Ok(rustix::fs::renameat_with(&self.file, name, &to.file, new, rustix::fs::RenameFlags::NOREPLACE)?)
            }
            #[cfg(not(any(target_os = "linux", target_vendor = "apple")))]
            {
                rustix::fs::linkat(&self.file, name, &to.file, new, AtFlags::empty())?;
                if let Err(e) = self.remove(name) {
                    to.remove(new)?;
                    return Err(e);
                }
                Ok(())
            }
        }
    }
}

#[cfg(windows)]
mod windows {
    use super::*;
    use std::fs::{self, OpenOptions};
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use std::path::PathBuf;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
        FILE_SHARE_WRITE,
    };

    impl Dir {
        fn pin(path: PathBuf, parent: Option<Arc<Dir>>) -> io::Result<Self> {
            let file = OpenOptions::new()
                .read(true)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                .open(&path)?;
            let m = file.metadata()?;
            if !m.is_dir() || m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            Ok(Self { file, path, _parent: parent })
        }
        pub(super) fn anchor(path: &Path) -> io::Result<Self> {
            Self::pin(path.to_owned(), None)
        }
        pub(super) fn child(self: &Arc<Self>, name: &OsStr, create: bool) -> io::Result<Self> {
            let path = self.path.join(name);
            if create
                && let Err(e) = fs::create_dir(&path)
                && e.kind() != io::ErrorKind::AlreadyExists
            {
                return Err(e);
            }
            Self::pin(path, Some(self.clone()))
        }
        pub(in crate::api) fn file(&self, name: &OsStr, create: bool) -> io::Result<File> {
            let file = OpenOptions::new()
                .read(true)
                .write(create)
                .create_new(create)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                .open(self.path.join(name))?;
            let m = file.metadata()?;
            if !m.is_file() || m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            Ok(file)
        }
        pub(in crate::api) fn remove(&self, name: &OsStr) -> io::Result<()> {
            fs::remove_file(self.path.join(name))
        }
        pub(in crate::api) fn symlink(&self, name: &OsStr) -> io::Result<bool> {
            Ok(fs::symlink_metadata(self.path.join(name))?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0)
        }
        pub(in crate::api) fn move_new(&self, name: &OsStr, to: &Dir, new: &OsStr) -> io::Result<()> {
            let mut temp = tempfile::TempPath::try_from_path(self.path.join(name))?;
            // On collision the upload still owns the original file; try the next basename.
            temp.disable_cleanup(true);
            temp.persist_noclobber(to.path.join(new)).map_err(|e| e.error)
        }
    }
}
