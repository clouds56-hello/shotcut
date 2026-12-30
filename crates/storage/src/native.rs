use crate::{Entry, Stamp, denied, invalid};
use std::{
  fs::File,
  io,
  path::{Path, PathBuf},
};

pub(super) fn resolve(root: &Path, path: &str) -> io::Result<(PathBuf, Stamp)> {
  let (file, stamp) = Stamp::resolve(&root.join(path))?;
  if !file.starts_with(root) {
    return Err(denied("expected a file inside the media root"));
  }
  Ok((file, stamp))
}

pub(super) fn list(root: &Path, path: &str, current: impl Fn() -> bool) -> io::Result<Vec<Entry>> {
  crate::runtime::still_current(&current)?;
  let dir = if path.is_empty() {
    root.to_owned()
  } else {
    root.join(path)
  };
  if dir.canonicalize()? != dir {
    return Err(denied("Folder location changed. Reconnect it first"));
  }
  let mut names = Vec::new();
  for entry in std::fs::read_dir(&dir)? {
    crate::runtime::still_current(&current)?;
    let entry = entry?;
    let Ok(name) = entry.file_name().into_string() else {
      continue;
    };
    if name.starts_with('.') {
      continue;
    }
    let kind = entry.file_type()?;
    if !kind.is_file() && !kind.is_dir() {
      continue;
    }
    #[cfg(windows)]
    {
      use std::os::windows::fs::MetadataExt;
      use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
      if entry.metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        continue;
      }
    }
    if crate::member_name(&name).is_err() {
      continue;
    }
    if names.len() >= crate::ENTRY_LIMIT {
      return Err(invalid("Select a smaller media root"));
    }
    names.push(Entry {
      name,
      directory: kind.is_dir(),
      bytes: None,
    });
  }
  Ok(names)
}

pub(super) fn open(path: &Path, expected: Stamp) -> io::Result<File> {
  let mut options = File::options();
  options.read(true);
  let file = options.open(path)?;
  #[cfg(windows)]
  if Stamp::final_path(&file)? != path {
    return Err(denied("Source path changed before opening"));
  }
  if Stamp::file(&file)? != expected {
    return Err(crate::changed());
  }
  Ok(file)
}
