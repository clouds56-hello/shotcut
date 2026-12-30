//! A read-only filesystem for granted originals. Only the host constructs
//! a grant. Members can never select a provider or override its authority.
#![deny(unsafe_op_in_unsafe_fn)]
mod address;
mod credentials;
mod dal;
mod file;
mod http;
mod native;
mod runtime;
mod smb;
mod stamp;
mod stream;
#[cfg(windows)]
mod windows;

pub use address::{Address, Service, member_name};
pub use file::{Cursor, MAX_READ, OpenFile};
pub use stamp::Stamp;
use std::{
  cmp::Ordering,
  io,
  path::{Path, PathBuf},
  sync::Arc,
};
pub use stream::DecoderStream;

const ENTRY_LIMIT: usize = 100_000;
fn invalid(detail: &'static str) -> io::Error {
  io::Error::new(io::ErrorKind::InvalidInput, detail)
}
fn denied(detail: &'static str) -> io::Error {
  io::Error::new(io::ErrorKind::PermissionDenied, detail)
}
fn missing() -> io::Error {
  io::Error::new(io::ErrorKind::NotFound, "Source not found")
}
fn changed() -> io::Error {
  io::Error::new(
    io::ErrorKind::InvalidData,
    "The original changed during the read",
  )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
  pub name: String,
  pub directory: bool,
  /// A listing hint for display and candidate filtering. Always open a
  /// selected file through its grant to establish the current identity.
  pub bytes: Option<u64>,
}

impl Entry {
  fn push(
    entries: &mut Vec<Self>,
    name: &str,
    directory: bool,
    bytes: Option<u64>,
  ) -> io::Result<()> {
    address::remote_part(name)?;
    if entries.len() >= ENTRY_LIMIT {
      return Err(invalid("Select a smaller media root"));
    }
    entries.push(Self {
      name: name.to_owned(),
      directory,
      bytes: bytes.filter(|_| !directory),
    });
    Ok(())
  }
}

enum Session {
  Dal(dal::Connection),
  Smb(Arc<smb::Connection>),
}

struct Remote {
  address: Address,
  session: tokio::sync::Mutex<Option<Arc<Session>>>,
}

impl Remote {
  async fn session(&self) -> io::Result<Arc<Session>> {
    let mut slot = self.session.lock().await;
    if let Some(session) = &*slot {
      return Ok(session.clone());
    }
    let address = self.address.clone();
    let login = runtime::blocking(move || credentials::login(&address)).await?;
    let session = Arc::new(if self.address.service == Service::Smb {
      Session::Smb(Arc::new(
        smb::Connection::connect(&self.address, login).await?,
      ))
    } else {
      Session::Dal(dal::Connection::new(&self.address, login)?)
    });
    *slot = Some(session.clone());
    Ok(session)
  }

  async fn run<T>(
    &self,
    browse: bool,
    op: impl AsyncFnOnce(&Session) -> io::Result<T>,
  ) -> io::Result<T> {
    let mut used = None;
    let result = runtime::network(browse, async {
      let session = self.session().await?;
      used = Some(session.clone());
      op(&session).await
    })
    .await;
    // Do not replay reads against a different handle. A later open can
    // reconnect, subject to the same source identity checks.
    if result.as_ref().is_err_and(|e| {
      matches!(
        e.kind(),
        io::ErrorKind::NotConnected | io::ErrorKind::TimedOut
      )
    }) && let Some(prev) = used
      // Never wait beyond this operation's deadline for another login.
      && let Ok(mut slot) = self.session.try_lock()
      && slot.as_ref().is_some_and(|now| Arc::ptr_eq(&prev, now))
    {
      *slot = None;
    }
    result
  }

  async fn list(&self, dir: &str, probe: bool) -> io::Result<Vec<Entry>> {
    let key = self.address.key(dir)?;
    self
      .run(true, async |session| match session {
        Session::Dal(dal) => dal.list(&key, probe).await,
        Session::Smb(smb) => smb.list(&key, probe).await,
      })
      .await
  }

  async fn current(&self, name: &str, expected: Stamp) -> io::Result<Stamp> {
    let key = self.address.key(name)?;
    self
      .run(false, async |session| match session {
        Session::Dal(dal) => dal.open(&key).await.map(|(_, stamp)| stamp),
        Session::Smb(smb) => smb.current(&key, expected).await,
      })
      .await
  }

  async fn open(&self, name: &str) -> io::Result<OpenFile> {
    let key = self.address.key(name)?;
    self
      .run(false, async |session| match session {
        Session::Dal(dal) => {
          let (reader, stamp) = dal.open(&key).await?;
          Ok(OpenFile::new(file::Reader::Dal(reader), stamp))
        }
        Session::Smb(smb) => {
          let (reader, stamp) = smb.open(&key).await?;
          Ok(OpenFile::new(file::Reader::Smb(reader), stamp))
        }
      })
      .await
  }
}

/// Native roots are canonical host mappings. Constructing an offline grant
/// never resolves a server or opens a file.
#[derive(Clone)]
pub struct FileSystem(Arc<Root>);
enum Root {
  Native(PathBuf),
  Remote(Remote),
}

impl FileSystem {
  pub fn native(canonical_root: PathBuf) -> Self {
    Self(Arc::new(Root::Native(canonical_root)))
  }

  pub fn remote(address: Address) -> Self {
    Self(Arc::new(Root::Remote(Remote {
      address,
      session: Default::default(),
    })))
  }

  pub fn is_remote(&self) -> bool {
    matches!(&*self.0, Root::Remote(_))
  }

  /// Address equality is necessary but insufficient for reusing a live
  /// grant. The host must also confirm the same account generation.
  pub fn has_address(&self, address: &Address) -> bool {
    matches!(&*self.0, Root::Remote(remote) if &remote.address == address)
  }

  /// Mapping a service again may select a different account or session
  /// even when its URI is unchanged. Never reuse such a decoder cursor.
  pub fn same_mapping(&self, other: &Self) -> bool {
    match (&*self.0, &*other.0) {
      (Root::Native(a), Root::Native(b)) => a == b,
      _ => Arc::ptr_eq(&self.0, &other.0),
    }
  }

  pub async fn check(&self) -> io::Result<()> {
    match &*self.0 {
      Root::Native(dir) => {
        let dir = dir.clone();
        runtime::blocking(move || {
          if !dir.metadata()?.is_dir() || dir.canonicalize()? != dir {
            return Err(denied("Folder changed"));
          }
          Ok(())
        })
        .await
      }
      Root::Remote(remote) => remote.list("", true).await.map(drop),
    }
  }
  pub fn check_blocking(&self) -> io::Result<()> {
    self.check_blocking_while(|| true)
  }

  pub fn check_blocking_while(&self, current: impl Fn() -> bool) -> io::Result<()> {
    runtime::wait_while(self.check(), current)
  }

  pub async fn list(&self, dir: &str) -> io::Result<Vec<Entry>> {
    if !dir.is_empty() {
      member_name(dir)?;
    }
    match &*self.0 {
      Root::Native(root) => {
        let (root, dir) = (root.clone(), dir.to_owned());
        runtime::blocking(move || native::list(&root, &dir, || true)).await
      }
      Root::Remote(remote) => remote.list(dir, false).await,
    }
  }

  pub fn list_blocking(&self, dir: &str) -> io::Result<Vec<Entry>> {
    self.list_blocking_while(dir, || true)
  }

  pub fn list_blocking_while(
    &self,
    dir: &str,
    current: impl Fn() -> bool,
  ) -> io::Result<Vec<Entry>> {
    if !dir.is_empty() {
      member_name(dir)?;
    }
    match &*self.0 {
      Root::Native(root) => native::list(root, dir, current),
      Root::Remote(_) => runtime::wait_while(self.list(dir), current),
    }
  }

  pub async fn stat(&self, path: &str) -> io::Result<(Member, Stamp)> {
    member_name(path)?;
    match &*self.0 {
      Root::Native(root) => {
        let (root, path) = (root.clone(), path.to_owned());
        let (path, stamp) = runtime::blocking(move || native::resolve(&root, &path)).await?;
        Ok((Member::native(path), stamp))
      }
      Root::Remote(remote) => {
        let member = Member(Location::Remote(self.clone(), path.to_owned()));
        Ok((member, remote.open(path).await?.stamp()))
      }
    }
  }

  /// A decoder with a previously validated cursor can overlap the
  /// current remote lookup with decoding. The sample must be discarded
  /// unless the lookup succeeds and still identifies that cursor.
  pub fn start_remote_stat(&self, path: &str, expected: Stamp) -> io::Result<Option<PendingStat>> {
    if !self.is_remote() {
      return Ok(None);
    }
    member_name(path)?;
    let member = Member(Location::Remote(self.clone(), path.to_owned()));
    let fs = self.clone();
    let name = path.to_owned();
    let job = runtime::start(async move {
      let Root::Remote(remote) = &*fs.0 else {
        unreachable!()
      };
      remote.current(&name, expected).await
    })?;
    Ok(Some(PendingStat {
      member,
      expected,
      job,
    }))
  }

  pub fn stat_blocking(&self, path: &str) -> io::Result<(Member, Stamp)> {
    member_name(path)?;
    match &*self.0 {
      Root::Native(root) => {
        let (path, stamp) = native::resolve(root, path)?;
        Ok((Member::native(path), stamp))
      }
      Root::Remote(_) => runtime::wait(self.stat(path)),
    }
  }

  pub async fn open(&self, path: &str) -> io::Result<OpenFile> {
    member_name(path)?;
    match &*self.0 {
      Root::Native(_) => {
        let (file, stamp) = self.stat(path).await?;
        file.open(stamp).await
      }
      Root::Remote(remote) => remote.open(path).await,
    }
  }
}

/// One lookup bound to a grant, member name and cursor revision.
/// Dropping the request cancels any remaining work.
pub struct PendingStat {
  member: Member,
  expected: Stamp,
  job: runtime::Job<Stamp>,
}

impl PendingStat {
  pub fn member(&self) -> &Member {
    &self.member
  }

  pub fn is_finished(&self) -> bool {
    self.job.is_finished()
  }

  /// A queued draw can adopt work still running, never a cached answer.
  pub fn is_pending_for(&self, drive: &FileSystem, path: &str, expected: Stamp) -> bool {
    self.expected == expected
      && matches!(&self.member.0, Location::Remote(owner, name) if name == path && drive.same_mapping(owner))
      && !self.is_finished()
  }

  pub fn finish(mut self) -> io::Result<(Member, Stamp)> {
    Ok((self.member, self.job.finish()?))
  }

  /// Start a separate check for a queued successor only if this one
  /// keeps blocking. A failed lookup or changed revision cancels it.
  pub fn finish_with_successor(
    mut self,
    delay: std::time::Duration,
  ) -> io::Result<(Member, Stamp, Option<Self>)> {
    let mut next = None;
    let stamp = self.job.on_stall(delay, || {
      if let Location::Remote(drive, name) = &self.member.0 {
        next = drive.start_remote_stat(name, self.expected).ok().flatten();
      }
    })?;
    Ok((self.member, stamp, next.filter(|_| stamp == self.expected)))
  }
}

/// A validated locator retained by candidates and decoder caches. It
/// contains no open handles, even for imports of long image sequences.
#[derive(Clone)]
pub struct Member(Location);
#[derive(Clone)]
enum Location {
  Native(PathBuf),
  Remote(FileSystem, String),
}

impl Member {
  fn native(path: PathBuf) -> Self {
    Self(Location::Native(path))
  }
  /// Open the local side of an explicit host operation, such as a generated
  /// preview or exported movie. Original names must go through a grant.
  pub fn resolve(path: &Path) -> io::Result<(Self, Stamp)> {
    let (path, stamp) = Stamp::resolve(path)?;
    Ok((Self::native(path), stamp))
  }
  pub fn local_path(&self) -> Option<&Path> {
    if let Location::Native(path) = &self.0 {
      Some(path)
    } else {
      None
    }
  }
  pub fn name(&self) -> &Path {
    match &self.0 {
      Location::Native(path) => path,
      Location::Remote(_, name) => Path::new(name),
    }
  }
  fn remote(&self) -> Option<&Remote> {
    if let Location::Remote(fs, _) = &self.0
      && let Root::Remote(remote) = &*fs.0
    {
      Some(remote)
    } else {
      None
    }
  }
  pub async fn stat(&self) -> io::Result<Stamp> {
    match &self.0 {
      Location::Native(path) => {
        let path = path.clone();
        runtime::blocking(move || Stamp::path(&path)).await
      }
      Location::Remote(fs, name) => fs.stat(name).await.map(|(_, stamp)| stamp),
    }
  }

  pub fn stat_blocking(&self) -> io::Result<Stamp> {
    match &self.0 {
      Location::Native(path) => Stamp::path(path),
      Location::Remote(fs, name) => fs.stat_blocking(name).map(|(_, stamp)| stamp),
    }
  }
  pub async fn open(&self, stamp: Stamp) -> io::Result<OpenFile> {
    let file = match &self.0 {
      Location::Native(path) => file::open_native(path, stamp).await?,
      Location::Remote(_, name) => self.remote().unwrap().open(name).await?,
    };
    if file.stamp() != stamp {
      return Err(changed());
    }
    Ok(file)
  }

  pub fn open_blocking(&self, stamp: Stamp) -> io::Result<OpenFile> {
    if let Some(path) = self.local_path()
      && !file::overlapped()
    {
      return file::open_standard(path, stamp);
    }
    runtime::wait(self.open(stamp))
  }
}
impl Ord for Member {
  fn cmp(&self, other: &Self) -> Ordering {
    // Remote locators own an Arc to their grant. Compare the live grant,
    // including for delayed preparation after reconnecting the same URI.
    self
      .remote()
      .map(std::ptr::from_ref)
      .cmp(&other.remote().map(std::ptr::from_ref))
      .then_with(|| self.name().cmp(other.name()))
  }
}
impl PartialOrd for Member {
  fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
    Some(self.cmp(other))
  }
}
impl PartialEq for Member {
  fn eq(&self, other: &Self) -> bool {
    self.cmp(other) == Ordering::Equal
  }
}
impl Eq for Member {}
