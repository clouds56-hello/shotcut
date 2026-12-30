use std::{
  fs::File,
  io,
  path::{Path, PathBuf},
};
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Stamp {
  pub len: u64,
  revision: Revision,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Revision {
  Disk {
    device: u64,
    inode: u64,
    modified: (i64, i64),
    changed: (i64, i64),
  },
  Remote([u8; 32]),
}

impl Stamp {
  /// Check the object reached by the member name on every frame. For a
  /// network recording avoid opening it separately to resolve the name,
  /// identify a regular file and check whether the reader is still valid.
  pub fn resolve(path: &Path) -> io::Result<(PathBuf, Self)> {
    #[cfg(unix)]
    {
      let file = path.canonicalize()?;
      let m = file.metadata()?;
      if !m.is_file() {
        return Err(io::Error::other("expected a regular media file"));
      }
      Ok((file, Self::metadata(m)))
    }
    #[cfg(windows)]
    {
      let file = Self::open_attributes(path)?;
      Ok((Self::final_path(&file)?, Self::file(&file)?))
    }
  }

  #[cfg(windows)]
  pub(crate) fn final_path(file: &impl std::os::windows::io::AsRawHandle) -> io::Result<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Storage::FileSystem::*;
    let raw = file.as_raw_handle();
    // SAFETY: The handle remains open through the type and name queries.
    if unsafe { GetFileType(raw) } != FILE_TYPE_DISK {
      return Err(io::Error::other("expected a disk file"));
    }
    let mut buffer = [0u16; 512];
    let name = |out: &mut [u16]| {
      // SAFETY: The capacity is in UTF-16 units. A larger result is
      // the required length including the terminator, never a prefix.
      let n = unsafe {
        GetFinalPathNameByHandleW(raw, out.as_mut_ptr(), out.len() as u32, VOLUME_NAME_DOS)
      };
      if n == 0 {
        return Err(io::Error::last_os_error());
      }
      Ok(n as usize)
    };
    let mut len = name(&mut buffer)?;
    let mut long;
    let path = if len >= buffer.len() {
      long = vec![0; len];
      len = name(&mut long)?;
      if len >= long.len() {
        return Err(io::Error::other("media path changed during lookup"));
      }
      &long[..len]
    } else {
      &buffer[..len]
    };
    let path = std::ffi::OsString::from_wide(path);
    Ok(path.into())
  }

  #[cfg(windows)]
  fn open_attributes(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_READ_ATTRIBUTES;
    File::options().access_mode(FILE_READ_ATTRIBUTES).open(path)
  }

  #[cfg(unix)]
  fn metadata(m: std::fs::Metadata) -> Self {
    use std::os::unix::fs::MetadataExt;
    Self {
      len: m.len(),
      revision: Revision::Disk {
        device: m.dev(),
        inode: m.ino(),
        modified: (m.mtime(), m.mtime_nsec()),
        changed: (m.ctime(), m.ctime_nsec()),
      },
    }
  }

  pub fn path(path: &Path) -> io::Result<Self> {
    #[cfg(unix)]
    return Ok(Self::metadata(path.metadata()?));
    #[cfg(windows)]
    return Self::file(&Self::open_attributes(path)?);
  }

  pub fn file(file: &File) -> io::Result<Self> {
    #[cfg(unix)]
    return Ok(Self::metadata(file.metadata()?));
    #[cfg(windows)]
    return Self::handle(file);
  }

  #[cfg(windows)]
  pub(crate) fn handle(file: &impl std::os::windows::io::AsRawHandle) -> io::Result<Self> {
    {
      use windows_sys::Win32::Storage::FileSystem::*;
      let mut info = BY_HANDLE_FILE_INFORMATION::default();
      // SAFETY: The file stays open through this synchronous query. A
      // copied replacement can have identical times and byte length.
      if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
      }
      if info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
        return Err(io::Error::other("expected a regular media file"));
      }
      let pair = |hi: u32, lo: u32| (u64::from(hi) << 32) | u64::from(lo);
      let time = |t: windows_sys::Win32::Foundation::FILETIME| {
        (pair(t.dwHighDateTime, t.dwLowDateTime) as i64, 0)
      };
      Ok(Self {
        len: pair(info.nFileSizeHigh, info.nFileSizeLow),
        revision: Revision::Disk {
          device: info.dwVolumeSerialNumber.into(),
          inode: pair(info.nFileIndexHigh, info.nFileIndexLow),

          modified: time(info.ftLastWriteTime),
          changed: time(info.ftCreationTime),
        },
      })
    }
  }
}

impl Stamp {
  pub(crate) fn remote(len: u64, parts: impl std::fmt::Debug) -> Self {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(format!("{parts:?}").as_bytes());
    Self {
      len,
      revision: Revision::Remote(digest.into()),
    }
  }
}
