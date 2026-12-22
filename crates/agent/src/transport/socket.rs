use rustix::{
  fs::{self, AtFlags, FileType, Mode, OFlags, Stat},
  io::Errno,
};
use std::{
  ffi::OsString,
  fs::File,
  io,
  os::{
    fd::AsRawFd,
    unix::{
      fs::MetadataExt,
      net::{UnixListener, UnixStream},
    },
  },
  path::{Path, PathBuf},
};

// Darwin's uid_t and gid_t are unsigned 32-bit integers. UnixStream's
// equivalent peer_cred API is still unstable.
unsafe extern "C" {
  safe fn geteuid() -> u32;
  fn getpeereid(socket: i32, euid: *mut u32, egid: *mut u32) -> i32;
}

pub(super) fn check_peer(stream: &UnixStream) -> io::Result<()> {
  let (mut uid, mut gid) = (0, 0);
  // SAFETY: The connected stream owns the descriptor for this call and both
  // output pointers refer to live, writable values of the required types.
  if unsafe { getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) } != 0 {
    return Err(io::Error::last_os_error());
  }
  if uid != geteuid() {
    return Err(io::Error::other("Socket peer belongs to a different user."));
  }
  Ok(())
}

struct Location {
  dir: File,
  name: OsString,
}

impl Location {
  fn check(path: &Path) -> io::Result<Self> {
    // Darwin reserves 104 bytes including the NUL terminator.
    if path.as_os_str().len() > 103 {
      return Err(io::Error::other("Socket paths must fit in 103 bytes."));
    }
    let name = path
      .file_name()
      .ok_or_else(|| io::Error::other("Missing socket name."))?;
    let parent = path
      .parent()
      .filter(|p| !p.as_os_str().is_empty())
      .unwrap_or(Path::new("."));
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW_ANY | OFlags::CLOEXEC;
    let dir =
      File::from(fs::open(parent, flags, Mode::empty()).map_err(|_| {
        io::Error::other("Use an existing socket directory without symbolic links.")
      })?);
    let metadata = dir.metadata()?;
    if metadata.uid() != geteuid() || metadata.mode() & 0o7777 != 0o700 {
      return Err(io::Error::other(
        "Use a private socket directory owned by the current user with mode 0700.",
      ));
    }
    Ok(Self {
      dir,
      name: name.to_owned(),
    })
  }

  fn socket(&self) -> io::Result<Stat> {
    let stat = fs::statat(&self.dir, &self.name, AtFlags::SYMLINK_NOFOLLOW)?;
    if FileType::from_raw_mode(stat.st_mode) != FileType::Socket || stat.st_uid != geteuid() {
      return Err(io::Error::other(
        "Expected a socket owned by the current user.",
      ));
    }
    Ok(stat)
  }
}

// Keep a handle to the original directory even if its pathname is reused.
pub(super) struct BoundSocket {
  location: Location,
  identity: Stat,
}

impl BoundSocket {
  pub(super) fn bind(path: &Path) -> io::Result<(Self, UnixListener)> {
    let location = Location::check(path)?;
    match fs::statat(&location.dir, &location.name, AtFlags::SYMLINK_NOFOLLOW) {
      Err(Errno::NOENT) => {}
      Err(error) => return Err(error.into()),
      Ok(_) => return Err(io::Error::other("Choose an unused socket path.")),
    }
    let (mut guard, listener) = Self::prepare(path, location)?;
    guard.publish(path.file_name().expect("checked socket name"))?;
    Ok((guard, listener))
  }

  // The requested path is also a readiness signal. Binding creates
  // the directory entry before chmod can make it private. Stage it in
  // the checked directory so a watcher cannot see that interval.
  fn prepare(path: &Path, mut location: Location) -> io::Result<(Self, UnixListener)> {
    let available = 103 - path.as_os_str().len() + location.name.len();
    let mut last = io::ErrorKind::AddrInUse.into();
    for _ in 0..32 {
      let nonce = uuid::Uuid::new_v4().simple().to_string();
      let name = &nonce[..available.min(nonce.len())];
      if location
        .name
        .as_encoded_bytes()
        .eq_ignore_ascii_case(name.as_bytes())
      {
        continue;
      }
      let listener = match UnixListener::bind(path.with_file_name(name)) {
        Ok(listener) => listener,
        Err(e) if e.kind() == io::ErrorKind::AddrInUse => {
          last = e;
          continue;
        }
        Err(e) => return Err(e),
      };
      location.name = OsString::from(name);
      let identity = location.socket()?;
      let guard = Self { location, identity };
      fs::chmodat(
        &guard.location.dir,
        &guard.location.name,
        Mode::RUSR | Mode::WUSR,
        AtFlags::SYMLINK_NOFOLLOW,
      )?;
      listener.set_nonblocking(true)?;
      return Ok((guard, listener));
    }
    Err(last)
  }

  fn publish(&mut self, name: &std::ffi::OsStr) -> io::Result<()> {
    let current = self.location.socket()?;
    if !same_socket(&current, &self.identity) || current.st_mode & 0o7777 != 0o600 {
      return Err(io::Error::other("Socket changed before publication."));
    }
    // Another editor may have arrived since the original path check.
    let dir = &self.location.dir;
    fs::renameat_with(
      dir,
      &self.location.name,
      dir,
      name,
      fs::RenameFlags::NOREPLACE,
    )?;
    self.location.name = name.to_owned();
    Ok(())
  }
}

/// A launch lease for the installed app's reserved endpoint. A custom
/// socket never goes through this recovery path.
pub struct InstalledEndpoint {
  path: PathBuf,
  _lease: File,
}

/// Inspect the reserved endpoint under the same lock as startup. The
/// installer can check for a live owner even before its socket answers.
/// Only claim() may remove a verified abandoned socket.
struct LaunchSlot {
  location: Location,
  abandoned: Option<Stat>,
}

impl LaunchSlot {
  fn reserve(private_dir: &Path) -> io::Result<Option<Self>> {
    let path = private_dir.join("review.sock");
    let location = Location::check(&path)?;
    match location.dir.try_lock() {
      Ok(()) => {}
      Err(std::fs::TryLockError::WouldBlock) => return Ok(None),
      Err(std::fs::TryLockError::Error(e)) => return Err(e),
    }
    let abandoned = match fs::statat(&location.dir, &location.name, AtFlags::SYMLINK_NOFOLLOW) {
      Err(Errno::NOENT) => None,
      Err(e) => return Err(e.into()),
      Ok(_) => {
        let old = location.socket()?;
        if old.st_mode & 0o7777 != 0o600 {
          return Err(io::Error::other(
            "Unexpected permissions on the existing socket.",
          ));
        }
        match UnixStream::connect(&path) {
          Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => Some(old),
          Err(e) => return Err(e),
          Ok(_) => return Err(io::Error::other("The editor is already connected.")),
        }
      }
    };
    Ok(Some(Self {
      location,
      abandoned,
    }))
  }
}

impl InstalledEndpoint {
  /// A point-in-time check for the launcher. Starting the viewer still
  /// requires an exclusive claim and a new socket identity check.
  pub fn available(private_dir: &Path) -> io::Result<bool> {
    Ok(LaunchSlot::reserve(private_dir)?.is_some())
  }

  pub fn claim(private_dir: &Path) -> io::Result<Self> {
    let Some(LaunchSlot {
      location,
      abandoned,
    }) = LaunchSlot::reserve(private_dir)?
    else {
      return Err(io::Error::other(
        "The installed editor already owns the control directory.",
      ));
    };
    if let Some(old) = abandoned {
      if !same_socket(&old, &location.socket()?) {
        return Err(io::Error::other(
          "The editor socket changed during startup.",
        ));
      }
      fs::unlinkat(&location.dir, &location.name, AtFlags::empty())?;
    }
    Ok(Self {
      path: private_dir.join(location.name),
      _lease: location.dir,
    })
  }

  pub fn path(&self) -> &Path {
    &self.path
  }
}

fn same_socket(a: &Stat, b: &Stat) -> bool {
  a.st_dev == b.st_dev
    && a.st_ino == b.st_ino
    && a.st_birthtime == b.st_birthtime
    && a.st_birthtime_nsec == b.st_birthtime_nsec
}

impl Drop for BoundSocket {
  fn drop(&mut self) {
    if let Ok(current) = self.location.socket()
      && same_socket(&current, &self.identity)
    {
      let _ = fs::unlinkat(&self.location.dir, &self.location.name, AtFlags::empty());
    }
  }
}

pub(super) fn connect(path: &Path) -> io::Result<UnixStream> {
  let location = Location::check(path)?;
  if location.socket()?.st_mode & 0o7777 != 0o600 {
    return Err(io::Error::other(
      "Expected a private socket with mode 0600.",
    ));
  }
  let stream = UnixStream::connect(path)
    .map_err(|e| io::Error::other(format!("Could not connect to the viewer. {e}")))?;
  check_peer(&stream).map_err(|e| io::Error::other(format!("Could not verify the viewer. {e}")))?;
  stream.set_nonblocking(true)?;
  Ok(stream)
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::os::unix::fs::PermissionsExt;

  #[test]
  fn the_published_name_only_appears_when_ready_and_never_replaces_another_file() -> io::Result<()>
  {
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700))?;
    let path = root.join("agent");
    let prepare = || BoundSocket::prepare(&path, Location::check(&path)?);
    let (mut first, listener) = prepare()?;
    let (mut second, _) = prepare()?;
    assert!(!path.exists());
    let name = path.file_name().unwrap();
    first.publish(name)?;
    let _client = connect(&path)?;
    let (peer, _) = listener.accept()?;
    check_peer(&peer)?;
    assert!(second.publish(name).is_err());
    drop(second);
    assert!(same_socket(
      &first.identity,
      &Location::check(&path)?.socket()?
    ));
    drop(first);
    let (mut third, _) = prepare()?;
    std::fs::write(&path, b"keep")?;
    assert!(third.publish(name).is_err());
    drop(third);
    assert_eq!(std::fs::read(&path)?, b"keep");
    assert_eq!(std::fs::read_dir(&root)?.count(), 1);
    Ok(())
  }

  #[test]
  fn a_one_byte_name_at_the_darwin_limit_is_usable() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let parent = temp.path().canonicalize()?;
    let root = parent.join("n".repeat(100 - parent.as_os_str().len()));
    std::fs::create_dir(&root)?;
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700))?;
    let path = root.join("a");
    assert_eq!(path.as_os_str().len(), 103);
    let (_guard, listener) = BoundSocket::bind(&path)?;
    let _client = connect(&path)?;
    let (peer, _) = listener.accept()?;
    check_peer(&peer)
  }
}
