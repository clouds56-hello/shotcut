//! Independent, signed SMB sessions. The operating system continues to own
//! ordinary UNC paths. Open only existing files with read access.
use crate::{Address, Entry, Stamp, credentials::Login, denied, invalid, missing};
use futures_util::TryStreamExt;
use smb::{
  Client, ClientConfig, Credentials, DirectoryOpenOptions, FileOpenOptions, Share, SharePath,
  ShareTarget,
};
use std::{
  collections::VecDeque,
  io,
  sync::{Arc, Mutex},
};

// Retain only directory handles, never listings. Each frame starts at
// the share root and enumerates every name again. Borrow a child handle
// exclusively after its parent has confirmed the same object.
const MAX_PARENTS: usize = 8;
struct Parent {
  key: String,
  stamp: Stamp,
  dir: smb::Directory,
}

pub(super) struct Connection {
  client: Client,
  share: Share,
  parents: Mutex<VecDeque<Parent>>,
}

fn error(err: smb::Error) -> io::Error {
  use smb::Error::*;
  match err {
    NotFound(_)
    | ReceivedErrorMessage(0xc0000034 | 0xc000003a | 0xc000000f | 0xc00000cc, _)
    | UnexpectedMessageStatus(0xc0000034 | 0xc000003a | 0xc000000f | 0xc00000cc) => missing(),
    ReceivedErrorMessage(0xc0000022 | 0xc000006d, _)
    | UnexpectedMessageStatus(0xc0000022 | 0xc000006d) => {
      denied("Access denied. Check the SMB account and folder permissions")
    }
    OutcomeUnknown | ConnectionStopped | SessionInvalidated | ConnectionClosed | StaleObject
    | InvalidState(_) | OperationTimeout(..) => {
      io::Error::new(io::ErrorKind::NotConnected, "Reconnect this SMB folder")
    }
    _ if err.network_failure().is_some() => {
      io::Error::new(io::ErrorKind::NotConnected, "SMB connection lost")
    }
    _ => io::Error::other("Cannot read the SMB folder. Check the server, account and share"),
  }
}

fn path(name: &str) -> io::Result<SharePath> {
  SharePath::new(if name.is_empty() { "." } else { name })
    .map_err(|_| invalid("Invalid SMB member"))
}

impl Connection {
  pub async fn connect(address: &Address, login: Login) -> io::Result<Self> {
    let client = Client::with_config(ClientConfig {
      signing_required: true,
    });
    let target = ShareTarget::new(&address.server, &address.container).map_err(error)?;
    let share = client
      .connect_share(&target, Credentials::ntlm(login.username, login.password))
      .await
      .map_err(error)?;
    Ok(Self {
      client,
      share,
      parents: Default::default(),
    })
  }

  async fn directory(&self, key: &str) -> io::Result<smb::Directory> {
    let dir = self
      .share
      .open_directory(
        &path(key)?,
        DirectoryOpenOptions::open_existing().with_background_cleanup(),
      )
      .await
      .map_err(error)?;
    if dir.opened_metadata().is_reparse_point() {
      return Err(denied("A linked directory cannot be granted"));
    }
    Ok(dir)
  }

  // Check the directory entries too. Metadata queried after a server follows
  // a junction can describe its target rather than the reparse point.
  async fn validate(&self, key: &str, warm: bool) -> io::Result<Option<Stamp>> {
    let mut parent = String::new();
    let mut known = None;
    for name in key.split('/').filter(|s| !s.is_empty()) {
      let idle = known.and_then(|stamp| {
        let mut slots = self.parents.lock().ok()?;
        let i = slots
          .iter()
          .position(|p| p.key == parent && p.stamp == stamp)?;
        slots.remove(i).map(|p| p.dir)
      });
      let dir = match idle {
        Some(dir) => dir,
        None => self.directory(&parent).await?,
      };
      // Samba can return NO_SUCH_FILE for an empty filtered query.
      // Iterate unfiltered entries to leave the session usable after a miss.
      let mut found = None;
      {
        let mut entries = dir.entries("*");
        while let Some(entry) = entries.try_next().await.map_err(error)? {
          if entry.name() == name {
            found = Some(entry);
            break;
          }
        }
      }
      let child = found.ok_or_else(missing)?;
      if child.is_reparse_point() {
        return Err(denied("SMB member is linked or has changed"));
      }
      let opened = dir.opened_metadata();
      if let Some(stamp) = known
        && metadata(&opened)? == stamp
        && let Ok(mut slots) = self.parents.lock()
      {
        slots.retain(|slot| slot.key != parent);
        if slots.len() == MAX_PARENTS {
          slots.pop_front();
        }
        slots.push_back(Parent {
          key: parent.clone(),
          stamp,
          dir,
        });
      }
      known = if warm && child.file_id().is_some() && opened.volume_id().is_some() {
        Some(Stamp::remote(
          child.len(),
          (
            opened.volume_id(),
            child.file_id(),
            child.created(),
            child.written(),
            child.changed(),
          ),
        ))
      } else {
        None
      };
      if !parent.is_empty() {
        parent.push('/');
      }
      parent.push_str(name);
      let expect_directory = parent != key;
      if warm && child.is_directory() != expect_directory {
        return Err(invalid("SMB member type changed"));
      }
    }
    Ok(known)
  }

  pub async fn list(&self, key: &str, probe: bool) -> io::Result<Vec<Entry>> {
    self.validate(key, false).await?;
    let dir = self.directory(key).await?;
    let mut results = Vec::new();
    if !probe {
      let mut children = dir.entries("*");
      while let Some(entry) = children.try_next().await.map_err(error)? {
        if entry.is_reparse_point() || entry.name().starts_with('.') {
          continue;
        }
        Entry::push(
          &mut results,
          entry.name(),
          entry.is_directory(),
          Some(entry.len()),
        )?;
      }
    }
    dir.close().await.map_err(error)?;
    Ok(results)
  }

  pub async fn current(self: &Arc<Self>, key: &str, expected: Stamp) -> io::Result<Stamp> {
    // A complete listing can confirm an already open file. On a change,
    // or without reliable IDs, obtain a new authoritative handle.
    if self.validate(key, true).await? == Some(expected) {
      return Ok(expected);
    }
    self.open_validated(key).await.map(|(_, stamp)| stamp)
  }

  pub async fn open(self: &Arc<Self>, key: &str) -> io::Result<(File, Stamp)> {
    self.validate(key, false).await?;
    self.open_validated(key).await
  }

  async fn open_validated(self: &Arc<Self>, key: &str) -> io::Result<(File, Stamp)> {
    let file = self
      .share
      .open_file(
        &path(key)?,
        FileOpenOptions::open_existing().with_background_cleanup(),
      )
      .await
      .map_err(error)?;
    let stamp = metadata(&file.opened_metadata())?;
    Ok((
      File {
        file,
        _session: self.clone(),
      },
      stamp,
    ))
  }
}

impl Drop for Connection {
  fn drop(&mut self) {
    let client = self.client.clone();
    crate::runtime::cleanup(async move {
      let _ = client.close().await;
    });
  }
}

pub(super) struct File {
  file: smb::File,
  _session: Arc<Connection>,
}

fn metadata(meta: &smb::ResourceMetadata) -> io::Result<Stamp> {
  if meta.is_reparse_point() {
    return Err(denied("Linked SMB member"));
  }
  Ok(Stamp::remote(
    meta.len(),
    (
      meta.volume_id(),
      meta.file_id(),
      meta.created(),
      meta.written(),
      meta.changed(),
    ),
  ))
}

impl File {
  pub async fn stat(&self) -> io::Result<Stamp> {
    metadata(&self.file.metadata().await.map_err(error)?)
  }

  pub async fn read(&self, offset: u64, len: usize) -> io::Result<bytes::Bytes> {
    self.file.read_at(offset, len as u32).await.map_err(error)
  }
}
