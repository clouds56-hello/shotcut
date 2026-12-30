//! Resolve explicit host folder arguments only. Media members never enter
//! this parser. Windows owns authentication for ordinary SMB paths.
use anyhow::Result;
use std::{borrow::Cow, io, path::Path};

pub(crate) fn folder(path: &Path) -> Result<Cow<'_, Path>> {
  #[cfg(windows)]
  {
    use anyhow::ensure;
    use std::path::{Component, Prefix};
    if let Some(text) = path.to_str()
      && text
        .get(..4)
        .is_some_and(|s| s.eq_ignore_ascii_case("smb:"))
    {
      return Ok(Cow::Owned(share(&text[4..])?));
    }
    if let Some(Component::Prefix(prefix)) = path.components().next() {
      match prefix.kind() {
        Prefix::UNC(host, share) | Prefix::VerbatimUNC(host, share) => {
          ensure!(
            host.to_str().is_some_and(valid_host) && share.to_str().is_some_and(valid_part),
            "Invalid network folder"
          );
        }
        Prefix::Disk(_) | Prefix::VerbatimDisk(_) => (),
        _ => anyhow::bail!("Choose a local or network folder"),
      }
    }
  }
  Ok(Cow::Borrowed(path))
}

/// Classify the saved location without contacting a disconnected server.
fn share_name(path: &Path) -> Option<&std::ffi::OsStr> {
  #[cfg(windows)]
  {
    use std::path::{Component, Prefix};
    if let Some(Component::Prefix(prefix)) = path.components().next()
      && let Prefix::UNC(_, share) | Prefix::VerbatimUNC(_, share) = prefix.kind()
    {
      return Some(share);
    }
  }
  #[cfg(not(windows))]
  let _ = path;
  None
}

pub fn is_network_folder(path: &Path) -> bool {
  share_name(path).is_some() || matches!(review_storage::Address::from_host(path), Ok(Some(_)))
}

/// A share is a named directory. Never infer a host name as its parent
/// label, even when two servers have a share with the same name.
pub fn folder_name(path: &Path) -> Option<&std::ffi::OsStr> {
  match review_storage::Address::from_host(path) {
    Ok(Some(address)) => Some(std::ffi::OsStr::new(address.service().name())),
    Ok(None) => path.file_name().or_else(|| share_name(path)),
    Err(_) => None,
  }
}

pub fn allowed_source_folder(path: &Path) -> bool {
  match review_storage::Address::from_host(path) {
    Ok(Some(address)) => return path.to_str() == Some(address.as_str()),
    Err(_) => return false,
    Ok(None) => (),
  }
  if !path.is_absolute() {
    return false;
  }
  if path.parent().is_some() {
    return true;
  }
  let Some(share) = share_name(path).and_then(|s| s.to_str()) else {
    return false;
  };
  !share.is_empty()
    && !share.eq_ignore_ascii_case("IPC$")
    && !share.eq_ignore_ascii_case("ADMIN$")
    && !(share.len() == 2 && share.as_bytes()[0].is_ascii_alphabetic() && share.ends_with('$'))
}

pub(crate) fn missing(error: &io::Error) -> bool {
  #[cfg(windows)]
  {
    use windows_sys::Win32::Foundation::*;
    if matches!(
      error.raw_os_error().map(|n| n as u32),
      Some(
        ERROR_BAD_NETPATH
          | ERROR_BAD_NET_NAME
          | ERROR_CONNECTION_UNAVAIL
          | ERROR_NETWORK_UNREACHABLE
          | ERROR_HOST_UNREACHABLE
          | ERROR_NO_NETWORK
          | ERROR_NETNAME_DELETED
          | ERROR_DEV_NOT_EXIST
          | ERROR_NOT_CONNECTED
      )
    ) {
      return true;
    }
  }
  matches!(
    error.kind(),
    io::ErrorKind::NotFound | io::ErrorKind::NotConnected | io::ErrorKind::TimedOut
  )
}

/// Only an explicit host action can choose a provider and authority.
#[cfg(windows)]
pub fn network_folder(input: &str) -> Result<std::path::PathBuf> {
  if let Some(address) = review_storage::Address::from_host(Path::new(input))? {
    return Ok(address.as_str().into());
  }
  if input.starts_with(r"\\")
    || input
      .get(..4)
      .is_some_and(|s| s.eq_ignore_ascii_case("smb:"))
  {
    return smb_folder(input);
  }
  anyhow::bail!("Use smb, smb-rs, webdavs, s3, s3+https or sftp without a username or password")
}

/// Parse locally entered share addresses without any filesystem access.
/// A typed address is narrower than a path returned by the system picker.
#[cfg(windows)]
pub fn smb_folder(input: &str) -> Result<std::path::PathBuf> {
  use anyhow::{Context, ensure};
  const FORMAT: &str = r"Enter smb://server/share or \\server\share without credentials";
  let path = if let Some(address) = input.strip_prefix(r"\\") {
    let address = address.strip_suffix('\\').unwrap_or(address);
    let (host, rest) = address.split_once('\\').context(FORMAT)?;
    ensure!(
      valid_host(host) && rest.split('\\').all(valid_part),
      "{FORMAT}"
    );
    Path::new(input).to_owned()
  } else {
    ensure!(
      input
        .get(..4)
        .is_some_and(|s| s.eq_ignore_ascii_case("smb:")),
      "{FORMAT}"
    );
    share(&input[4..])?
  };
  ensure!(
    is_network_folder(&path) && allowed_source_folder(&path),
    "Choose a named share or a folder inside the share"
  );
  Ok(path)
}

#[cfg(windows)]
fn valid_host(host: &str) -> bool {
  !host.is_empty()
    && !host.starts_with('.')
    && !host.ends_with('.')
    && host
      .chars()
      .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

#[cfg(windows)]
fn valid_part(part: &str) -> bool {
  !part.is_empty()
    && !part.ends_with(['.', ' '])
    && !part.chars().any(char::is_control)
    && !part.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
}

#[cfg(windows)]
fn share(location: &str) -> Result<std::path::PathBuf> {
  use anyhow::{Context, ensure};
  const FORMAT: &str = "Use smb://host/share/folder without credentials, port, query or fragment";
  let address = location.strip_prefix("//").context(FORMAT)?;
  ensure!(!address.contains(['?', '#']), "{FORMAT}");
  let (host, path) = address.split_once('/').context(FORMAT)?;
  ensure!(valid_host(host), "{FORMAT}");
  let mut unc = format!(r"\\{host}");
  for part in path.strip_suffix('/').unwrap_or(path).split('/') {
    let bytes = part.as_bytes();
    for (i, b) in bytes.iter().enumerate() {
      if *b == b'%' {
        ensure!(
          bytes
            .get(i + 1..i + 3)
            .is_some_and(|s| s.iter().all(u8::is_ascii_hexdigit)),
          "Invalid percent escape in network folder"
        );
      }
    }
    let name = percent_encoding::percent_decode_str(part)
      .decode_utf8()
      .context(FORMAT)?;
    ensure!(valid_part(&name), "Invalid network folder name");
    unc.push('\\');
    unc.push_str(&name);
  }
  Ok(unc.into())
}

#[cfg(all(test, windows))]
mod tests {
  use super::*;

  #[test]
  fn network_entry_accepts_service_addresses_and_suggests_supported_schemes() {
    assert_eq!(
      network_folder("SFTP://MEDIA/reels/雪 A").unwrap(),
      Path::new("sftp://media/reels/%E9%9B%AA%20A")
    );
    assert_eq!(
      network_folder(r"\\studio\scans").unwrap(),
      Path::new(r"\\studio\scans")
    );
    let error = network_folder("https://private.example/folder")
      .unwrap_err()
      .to_string();
    assert!(error.contains("webdavs") && !error.contains("private.example"));
  }

  #[test]
  fn typed_share_addresses_have_no_local_fallback_or_parent_navigation() {
    for input in [r"\\studio\scans\雪 A", "SMB://studio/scans/%E9%9B%AA%20A/"] {
      assert_eq!(
        smb_folder(input).unwrap(),
        Path::new(r"\\studio\scans\雪 A")
      );
    }
    assert!(smb_folder(r"\\studio\scans\").is_ok());
    for invalid in [
      r"\\studio",
      r"\\studio\scans\..\elsewhere",
      r"\\studio\scans\\files",
      r"\\studio\scans\part:stream",
      r"\\?\UNC\studio\scans",
      r"\\user@host\share",
      r"\\studio\C$\",
      "smb://studio/ADMIN$",
      "smb://studio/IPC$",
      r"C:\scans",
      r"\\.\pipe\name",
      "file://server/share",
      "smb://user@host/share",
    ] {
      assert!(smb_folder(invalid).is_err(), "{invalid}");
    }
  }

  #[test]
  fn named_share_roots_do_not_grant_a_drive_or_disclose_a_host() {
    for path in [
      r"\\studio\rushes",
      r"\\?\UNC\studio\rushes\",
      r"\\studio\Jobs$",
    ] {
      assert!(allowed_source_folder(Path::new(path)));
    }
    assert_eq!(
      folder_name(Path::new(r"\\studio\rushes")).unwrap(),
      "rushes"
    );
    for path in [
      r"C:\",
      r"\\?\C:\",
      r"\\studio\C$",
      r"\\studio\admin$",
      r"\\studio\IPC$",
      "video",
    ] {
      assert!(!allowed_source_folder(Path::new(path)), "{path}");
    }
    assert!(allowed_source_folder(Path::new(r"\\studio\D$\project")));
  }

  #[test]
  fn trusted_folder_addresses_only() {
    for input in [
      "SMB://studio/rushes/%E9%9B%AA%20A/",
      r"\\studio\rushes\雪 A",
    ] {
      let path = folder(Path::new(input)).unwrap();
      assert_eq!(path.as_ref(), Path::new(r"\\studio\rushes\雪 A"));
      assert!(is_network_folder(&path));
    }
    assert!(is_network_folder(Path::new(r"\\?\UNC\studio\rushes\set")));
    assert!(!is_network_folder(Path::new(r"\\?\D:\rushes\set")));
    for bad in [
      "smb:foo",
      "smb://",
      "smb://studio/",
      "smb://user:key@studio/share",
      "smb://studio:445/share",
      "smb://studio/share?x",
      "smb://studio/share#x",
      "smb://studio/share//x",
      "smb://studio/share/%2e%2e",
      "smb://studio/share/.. ",
      "smb://studio/share/abc%2fx",
      "smb://studio/share/abc%5cx",
      "smb://studio/%FF",
      "smb://studio/share/%00",
      "smb://studio/share/%x",
      "smb://studio/share/x%3ay",
      r"\\.\pipe\review",
      r"\\?\GLOBALROOT\Device",
      r"\\name@host\share\dir",
    ] {
      assert!(folder(Path::new(bad)).is_err(), "accepted {bad}");
    }
  }
}
