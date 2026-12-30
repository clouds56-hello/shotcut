//! The account is keyed by service and authority (including the share or
//! bucket). Keep credentials out of paths, display strings and serializable
//! editor state. Only the local host supplies this configuration.
use crate::{Address, denied, invalid};
use std::io;

#[derive(serde::Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(crate) struct Login {
  #[serde(default)]
  pub username: String,
  #[serde(default)]
  pub password: String,
  pub region: Option<String>,
  pub session_token: Option<String>,
}

pub(crate) fn login(address: &Address) -> io::Result<Login> {
  let key = &address.origin;
  let mut login = None;
  if let Some(raw) = std::env::var_os("CLIP_REVIEW_STORAGE_AUTH") {
    let malformed = || invalid("Check the host storage credentials configuration");
    let mut accounts: std::collections::BTreeMap<String, Login> =
      serde_json::from_str(raw.to_str().ok_or_else(malformed)?).map_err(|_| malformed())?;
    login = accounts.remove(key);
  }
  #[cfg(windows)]
  if login.is_none() {
    login = stored(key)?;
  }
  let login = login.unwrap_or_default();
  if login.username.is_empty() != login.password.is_empty()
    || (login.username.is_empty()
      && matches!(address.service, crate::Service::Smb | crate::Service::Sftp))
  {
    return Err(denied(
      "Set the account for this remote folder on this computer",
    ));
  }
  if !login.username.is_empty() && address.server.starts_with("http://") && !address.is_loopback() {
    return Err(denied("Use webdavs for authenticated remote folders"));
  }
  Ok(login)
}

#[cfg(windows)]
fn stored(origin: &str) -> io::Result<Option<Login>> {
  use windows_sys::Win32::Security::Credentials::*;
  let target: Vec<_> = format!("Clip Review V2/{origin}")
    .encode_utf16()
    .chain([0])
    .collect();
  let mut record = std::ptr::null_mut();
  // SAFETY: target has a trailing zero and record is a writable result slot.
  if unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut record) } == 0 {
    let error = io::Error::last_os_error();
    if error.raw_os_error() == Some(1168) {
      return Ok(None);
    }
    return Err(denied("Cannot read the Windows credential for this folder"));
  }
  struct Record(*mut CREDENTIALW);
  impl Drop for Record {
    fn drop(&mut self) {
      // SAFETY: This is the sole owner of a successful CredReadW allocation.
      unsafe { CredFree(self.0.cast()) }
    }
  }
  let owner = Record(record);
  let bad = || denied("Check the Windows generic credential for this folder");
  // SAFETY: All three fields are owned by the live CredReadW buffer.
  // UserName is NUL terminated. The generic secret has an explicit byte length.
  let (user, data) = unsafe {
    let r = &*owner.0;
    if r.UserName.is_null() || r.CredentialBlob.is_null() || r.CredentialBlobSize % 2 != 0 {
      return Err(bad());
    }
    let mut len = 0;
    while *r.UserName.add(len) != 0 {
      len += 1;
    }
    (
      std::slice::from_raw_parts(r.UserName, len),
      std::slice::from_raw_parts(r.CredentialBlob, r.CredentialBlobSize as usize),
    )
  };
  let password: Vec<u16> = data
    .chunks_exact(2)
    .map(|b| u16::from_le_bytes([b[0], b[1]]))
    .collect();
  Ok(Some(Login {
    username: String::from_utf16(user).map_err(|_| bad())?,
    password: String::from_utf16(&password).map_err(|_| bad())?,
    ..Default::default()
  }))
}
