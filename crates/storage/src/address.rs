//! Addresses come from a host grant. Portable member names never enter
//! this parser. Check the raw components before URL normalization.
use crate::{denied, invalid};
use percent_encoding::{AsciiSet, CONTROLS, percent_decode_str, utf8_percent_encode};
use std::{io, path::Path};
use url::Url;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Service {
  WebDav,
  S3,
  Sftp,
  Smb,
}

impl Service {
  pub fn name(self) -> &'static str {
    match self {
      Self::WebDav => "WebDAV",
      Self::S3 => "S3",
      Self::Sftp => "SFTP",
      Self::Smb => "SMB (direct)",
    }
  }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Address {
  pub(crate) service: Service,
  pub(crate) server: String,
  pub(crate) container: String,
  pub(crate) prefix: String,
  pub(crate) origin: String,
  canonical: String,
  loopback: bool,
}

const PART: &AsciiSet = &CONTROLS
  .add(b' ')
  .add(b'#')
  .add(b'%')
  .add(b'?')
  .add(b'<')
  .add(b'>')
  .add(b'"')
  .add(b'`')
  .add(b'{')
  .add(b'}');

pub fn member_name(path: &str) -> io::Result<()> {
  if path.len() > 32 * 1024
    || path.chars().any(char::is_control)
    || path.contains([':', '\\'])
    || path.split('/').any(|s| matches!(s, "" | "." | ".."))
  {
    return Err(invalid("expected a relative media path"));
  }
  Ok(())
}

pub(crate) fn remote_part(s: &str) -> io::Result<()> {
  member_name(s)?;
  if s.contains(['/', '*', '?', '"', '<', '>', '|']) || s.ends_with(['.', ' ']) {
    return Err(invalid("Invalid remote folder member"));
  }
  Ok(())
}

fn decode(part: &str) -> io::Result<String> {
  let bytes = part.as_bytes();
  if bytes.iter().enumerate().any(|(i, b)| {
    *b == b'%'
      && !bytes
        .get(i + 1..i + 3)
        .is_some_and(|x| x.iter().all(u8::is_ascii_hexdigit))
  }) {
    return Err(invalid("Invalid percent escape"));
  }
  let name = percent_decode_str(part)
    .decode_utf8()
    .map_err(|_| invalid("Expected a UTF-8 name"))?;
  remote_part(&name)?;
  Ok(name.into_owned())
}

impl Address {
  pub fn from_host(path: &Path) -> io::Result<Option<Self>> {
    let Some(s) = path.to_str() else {
      return Ok(None);
    };
    let Some((scheme, _)) = s.split_once(':') else {
      return Ok(None);
    };
    match scheme.to_ascii_lowercase().as_str() {
      "smb-rs" | "webdav" | "webdavs" | "s3" | "s3+http" | "s3+https" | "sftp" => {
        Self::parse(s).map(Some)
      }
      _ => Ok(None),
    }
  }

  pub fn parse(value: &str) -> io::Result<Self> {
    let bad = || invalid("Enter a remote folder without credentials, query or fragment");
    if value.len() > 4096 || value.chars().any(char::is_control) || value.contains(['\\', '?', '#'])
    {
      return Err(bad());
    }
    let (scheme, rest) = value.split_once("://").ok_or_else(bad)?;
    let scheme = scheme.to_ascii_lowercase();
    let (service, transport, container) = match scheme.as_str() {
      "webdavs" => (Service::WebDav, "https", false),
      "webdav" => (Service::WebDav, "http", false),
      "s3" => (Service::S3, "", false),
      "s3+https" => (Service::S3, "https", true),
      "s3+http" => (Service::S3, "http", true),
      "sftp" => (Service::Sftp, "", false),
      "smb-rs" => (Service::Smb, "", true),
      _ => return Err(invalid("Use smb-rs, webdavs, webdav, sftp, s3 or s3+https")),
    };
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    if host.is_empty() || host.contains(['@', '%', ' ']) || host.ends_with([':', '.']) {
      return Err(bad());
    }
    let url = Url::parse(&format!("https://{host}")).map_err(|_| bad())?;
    let hostname = url.host_str().ok_or_else(bad)?;
    if hostname.starts_with('.') || hostname.contains("..") {
      return Err(bad());
    }
    let loopback = matches!(hostname, "localhost" | "127.0.0.1" | "[::1]");
    let port = if host.starts_with('[') {
      host.split_once("]:").map(|(_, p)| p)
    } else {
      host.rsplit_once(':').map(|(_, p)| p)
    };
    let server = if let Some(p) = port {
      let port: u16 = p.parse().map_err(|_| bad())?;
      if port == 0 || scheme == "s3" {
        return Err(bad());
      }
      format!("{hostname}:{port}")
    } else {
      hostname.to_owned()
    };
    if scheme == "s3+http" && !loopback {
      return Err(denied("Use s3+https for remote object storage"));
    }
    if path.starts_with('/') {
      return Err(bad());
    }
    let path = path.strip_suffix('/').unwrap_or(path);
    let mut parts = if path.is_empty() {
      Vec::new()
    } else {
      path
        .split('/')
        .map(decode)
        .collect::<io::Result<Vec<_>>>()?
    };
    let mut origin = format!("{scheme}://{server}");
    let mut bucket = String::new();
    if container {
      if parts.is_empty() {
        return Err(invalid("Specify a share or bucket"));
      }
      bucket = parts.remove(0);
      if service == Service::Smb {
        let name = bucket.to_ascii_uppercase();
        if matches!(name.as_str(), "IPC$" | "ADMIN$")
          || (name.len() == 2 && name.ends_with('$') && parts.is_empty())
        {
          return Err(denied("Choose a named share or a subfolder"));
        }
      }
      origin.push('/');
      origin.push_str(&utf8_percent_encode(&bucket, PART).to_string());
    } else if service == Service::S3 {
      bucket = server.clone();
    }
    if service == Service::S3
      && !bucket
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
      return Err(bad());
    }
    let mut canonical = origin.clone();
    for part in &parts {
      canonical.push('/');
      canonical.push_str(&utf8_percent_encode(part, PART).to_string());
    }
    let server = if transport.is_empty() {
      server
    } else {
      format!("{transport}://{server}")
    };
    Ok(Self {
      service,
      server,
      container: bucket,
      prefix: parts.join("/"),
      origin,
      canonical,
      loopback,
    })
  }

  pub fn service(&self) -> Service {
    self.service
  }
  pub fn as_str(&self) -> &str {
    &self.canonical
  }
  /// Show the account scope only while reviewing a local connection.
  pub fn credential_target(&self) -> String {
    format!("Clip Review V2/{}", self.origin)
  }
  pub fn is_loopback(&self) -> bool {
    self.loopback
  }
  pub fn label(&self) -> &str {
    self.label_suffix(1)
  }

  /// Use only directories inside the service. A short path must never
  /// reveal the server or credential scope to disambiguate its name.
  pub fn label_suffix(&self, count: usize) -> &str {
    if !self.prefix.is_empty() {
      let start = self
        .prefix
        .rmatch_indices('/')
        .nth(count.saturating_sub(1))
        .map_or(0, |(index, _)| index + 1);
      &self.prefix[start..]
    } else if self.container.is_empty() {
      self.service.name()
    } else {
      &self.container
    }
  }

  pub(crate) fn key(&self, member: &str) -> io::Result<String> {
    if !member.is_empty() {
      member_name(member)?;
      for part in member.split('/') {
        remote_part(part)?;
      }
    }
    Ok(match (self.prefix.is_empty(), member.is_empty()) {
      (true, _) => member.to_owned(),
      (_, true) => self.prefix.clone(),
      _ => format!("{}/{member}", self.prefix),
    })
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn parse_before_normalizing_and_confine_members() {
    for bad in [
      "smb-rs://host",
      "smb-rs://host/IPC$/a",
      "smb-rs://host/D$",
      "smb-rs://person@host/share",
      "webdavs://user:secret@host/",
      "sftp://s/../foo",
      "sftp://s/%2e%2E/foo",
      "s3://s/f//x",
      "webdavs://s//",
      "s3+https://host/b/%2f",
      "webdav://s/a%5cb",
      "smb-rs://s/share/a%3Ab",
      "webdav://s/a?secret",
      "s3://s/#x",
      "s3://s/a%00b",
      "sftp://s/%FF",
      "webdav://s/%",
      "s3+http://store/bucket",
      "smb-rs://s:0/share",
    ] {
      assert!(Address::parse(bad).is_err(), "{bad}");
    }
    let share = Address::parse("SMB-RS://Example:1445/reels/%E9%9B%AA%20A/").unwrap();
    assert_eq!(share.as_str(), "smb-rs://example:1445/reels/%E9%9B%AA%20A");
    assert_eq!(share.label(), "雪 A");
    assert_eq!(share.key("part/1.mp4").unwrap(), "雪 A/part/1.mp4");
    assert!(share.key("part/../2.mp4").is_err());
    assert!(share.key("part:stream").is_err());
    assert!(
      Address::from_host(Path::new("smb://studio/recordings"))
        .unwrap()
        .is_none()
    );
  }
}
