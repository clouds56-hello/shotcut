//! OpenDAL is kept private so no writer escapes through an Operator.
use crate::{
  Address, Entry, Service, Stamp, changed, credentials::Login, denied, invalid, missing,
};
use futures_util::TryStreamExt;
use opendal::{ErrorKind, HttpTransporter, Metadata, Operator, services};
use opendal_http_transport_reqwest::ReqwestTransport;
use std::{io, time::Duration};

#[derive(Clone)]
pub(super) struct Connection {
  operator: Operator,
  service: Service,
}

fn error(err: opendal::Error) -> io::Error {
  match err.kind() {
    ErrorKind::NotFound => missing(),
    ErrorKind::IsADirectory | ErrorKind::NotADirectory => invalid("Unexpected remote file type"),
    // Translate only the provider's local classification. OpenDAL context
    // can contain a private host name or path and must stay off the socket.
    ErrorKind::PermissionDenied if err.message().starts_with("host key verification failed") => {
      denied(
        "Cannot verify the SSH host key. No password was sent. Confirm the key with the server owner and check OpenSSH known_hosts.",
      )
    }
    ErrorKind::PermissionDenied => {
      denied("Access denied. Check the account and folder permissions")
    }
    ErrorKind::ConditionNotMatch | ErrorKind::RangeNotSatisfied => changed(),
    ErrorKind::ConfigInvalid => invalid("Check the storage service configuration"),
    ErrorKind::Unsupported => invalid("This server does not support the requested read"),
    _ if err.is_temporary() => io::Error::new(
      io::ErrorKind::NotConnected,
      "Remote folder unavailable. Check the server and connection",
    ),
    _ => io::Error::other("Cannot read the remote folder. Check the server and connection"),
  }
}

fn directory(key: &str) -> String {
  if key.is_empty() {
    "/".to_owned()
  } else {
    format!("{key}/")
  }
}

fn stamp(meta: &Metadata) -> io::Result<Stamp> {
  if !meta.mode().is_file() {
    return Err(invalid("Expected an ordinary remote file"));
  }
  if meta.etag().is_none() && meta.version().is_none() && meta.last_modified().is_none() {
    return Err(invalid(
      "The server did not report a file revision or modification time",
    ));
  }
  Ok(Stamp::remote(
    meta.content_length(),
    (meta.etag(), meta.version(), meta.last_modified()),
  ))
}

impl Connection {
  pub fn new(address: &Address, login: Login) -> io::Result<Self> {
    opendal::install_default();
    let service = address.service;
    let operator = match service {
      Service::WebDav => {
        let mut dav = services::Webdav::default()
          .endpoint(&address.server)
          .disable_create_dir(true)
          .disable_depth_infinity(true);
        if !login.username.is_empty() {
          dav = dav.username(&login.username).password(&login.password);
        }
        Operator::new(dav)
      }
      Service::S3 => {
        // Never send ambient AWS credentials to a user-selected endpoint.
        let mut s3 = services::S3::default()
          .bucket(&address.container)
          .region(login.region.as_deref().unwrap_or("us-east-1"))
          .disable_config_load()
          .disable_ec2_metadata();
        if address.server.contains("://") {
          s3 = s3.endpoint(&address.server);
        }
        if login.username.is_empty() {
          s3 = s3.skip_signature();
        } else {
          s3 = s3
            .access_key_id(&login.username)
            .secret_access_key(&login.password);
          if let Some(ref token) = login.session_token {
            s3 = s3.session_token(token);
          }
        }
        Operator::new(s3)
      }
      Service::Sftp => {
        // An OpenDAL SFTP root other than / may be created at connect time.
        // Resolve the granted prefix as ordinary, existing members instead.
        Operator::new(
          services::Sftp::default()
            .endpoint(&address.server)
            .root("/")
            .known_hosts_strategy("strict")
            .user(&login.username)
            .password(&login.password),
        )
      }
      Service::Smb => unreachable!(),
    }
    .map_err(error)?;
    let operator = if service == Service::Sftp {
      // CompleteLayer turns unknown READDIR modes into STAT requests.
      // That silently follows links before a grant can reject them.
      Operator::from_parts(operator.context().clone(), operator.base_service().clone())
    } else {
      let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(6))
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|_| io::Error::other("Cannot start remote transport"))?;
      let ctx =
        operator
          .context()
          .with_http_transport(HttpTransporter::new(crate::http::ReadOnly(
            ReqwestTransport::new(client),
          )));
      operator.with_context(ctx)
    };
    Ok(Self { operator, service })
  }

  // SFTP STAT follows symbolic links. Use attributes from READDIR to
  // reject links and other special entries before touching their targets.
  async fn validate(&self, key: &str) -> io::Result<Option<Metadata>> {
    if self.service != Service::Sftp {
      return Ok(None);
    }
    let mut parent = String::new();
    for component in key.split('/').filter(|s| !s.is_empty()) {
      let mut list = self
        .operator
        .lister(&directory(&parent))
        .await
        .map_err(error)?;
      if !parent.is_empty() {
        parent.push('/');
      }
      parent.push_str(component);
      let mut found = false;
      while let Some(entry) = list.try_next().await.map_err(error)? {
        if entry.path().trim_end_matches('/') == parent {
          let kind = entry.metadata().mode();
          if !kind.is_dir() && (!kind.is_file() || parent != key) {
            return Err(denied("Linked SFTP member"));
          }
          if parent == key {
            return Ok(Some(entry.metadata().clone()));
          }
          found = true;
          break;
        }
      }
      if !found {
        return Err(missing());
      }
    }
    Ok(None)
  }

  async fn file_metadata(&self, key: &str) -> io::Result<Metadata> {
    if let Some(meta) = self.validate(key).await?
      && meta.last_modified().is_some()
    {
      return Ok(meta);
    }
    self.operator.stat(key).await.map_err(error)
  }

  pub async fn list(&self, key: &str, probe: bool) -> io::Result<Vec<Entry>> {
    let validated = self.validate(key).await?;
    let folder = directory(key);
    if !key.is_empty() && self.service != Service::S3 {
      let dir = match validated {
        Some(meta) => meta,
        None => self.operator.stat(&folder).await.map_err(error)?,
      };
      if !dir.mode().is_dir() {
        return Err(invalid("Expected a folder"));
      }
    }
    let mut list = self.operator.lister(&folder).await.map_err(error)?;
    let mut output = vec![];
    let prefix = if key.is_empty() { "" } else { &folder };
    while let Some(child) = list.try_next().await.map_err(error)? {
      if child.path() == folder || child.path() == key {
        continue;
      }
      let name = child
        .path()
        .strip_prefix(prefix)
        .ok_or_else(|| denied("Unexpected folder entry"))?;
      let kind = child.metadata().mode();
      if !kind.is_dir() && !kind.is_file() {
        continue;
      }
      let name = if kind.is_dir() {
        name.strip_suffix('/').unwrap_or(name)
      } else {
        name
      };
      if name.starts_with('.') && name != ".." && !name.contains('/') {
        continue;
      }
      // A zero length can also mean the server omitted the listing
      // property. Fall back to a file lookup in that case.
      let len = child.metadata().content_length();
      Entry::push(&mut output, name, kind.is_dir(), (len > 0).then_some(len))?;
      if probe {
        break;
      }
    }
    if self.service == Service::S3 && !key.is_empty() && output.is_empty() {
      self.operator.stat(&folder).await.map_err(error)?;
    }
    Ok(output)
  }

  pub async fn open(&self, key: &str) -> io::Result<(File, Stamp)> {
    let meta = self.file_metadata(key).await?;
    let revision = stamp(&meta)?;
    let tag = meta
      .etag()
      .filter(|t| !t.is_empty() && !t.starts_with("W/"))
      .map(str::to_owned);
    Ok((
      File {
        connection: self.clone(),
        key: key.to_owned(),
        tag,
        revision,
      },
      revision,
    ))
  }
}

pub(super) struct File {
  connection: Connection,
  key: String,
  tag: Option<String>,
  revision: Stamp,
}

impl File {
  pub async fn stat(&self) -> io::Result<Stamp> {
    stamp(&self.connection.file_metadata(&self.key).await?)
  }

  pub async fn read(&self, offset: u64, len: usize) -> io::Result<bytes::Bytes> {
    // An SFTP range opens the path again. Check the directory entry on
    // both sides of that read, even if size and modification time match.
    if self.connection.service == Service::Sftp && self.stat().await? != self.revision {
      return Err(changed());
    }
    let mut req = self
      .connection
      .operator
      .read_with(&self.key)
      .range(offset..offset + len as u64);
    if let Some(ref tag) = self.tag {
      req = req.if_match(tag);
    }
    let data = req.await.map_err(error)?;
    if data.len() != len {
      return Err(io::Error::new(
        io::ErrorKind::UnexpectedEof,
        "Incomplete range from storage",
      ));
    }
    if self.tag.is_none() && self.stat().await? != self.revision {
      return Err(changed());
    }
    Ok(data.to_bytes())
  }
}
