//! Independent, signed SMB sessions. The operating system continues to own
//! ordinary UNC paths. Open only existing files with read access.
use crate::{Address, Entry, Stamp, credentials::Login, denied, invalid, missing};
use futures_util::TryStreamExt;
use smb::{
  Client, ClientConfig, Credentials, DirectoryOpenOptions, FileOpenOptions, Share, SharePath,
  ShareTarget,
};
use std::{io, sync::Arc};

pub(super) struct Connection {
  client: Client,
  share: Share,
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
    Ok(Self { client, share })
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
  async fn validate(&self, key: &str) -> io::Result<()> {
    let mut parent = String::new();
    for name in key.split('/').filter(|s| !s.is_empty()) {
      let dir = self.directory(&parent).await?;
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
      // A validated component is no longer needed. The directory's
      // reserved cleanup slot sends CLOSE while we check the next one.
      drop(dir);
      if found.ok_or_else(missing)?.is_reparse_point() {
        return Err(denied("SMB member is linked or has changed"));
      }
      if !parent.is_empty() {
        parent.push('/');
      }
      parent.push_str(name);
    }
    Ok(())
  }

  pub async fn list(&self, key: &str, probe: bool) -> io::Result<Vec<Entry>> {
    self.validate(key).await?;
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

  pub async fn open(self: &Arc<Self>, key: &str) -> io::Result<(File, Stamp)> {
    self.validate(key).await?;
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
