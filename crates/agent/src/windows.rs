//! Windows host storage and private local control. Only OS handles and
//! access checks cross this boundary. No Windows path enters the project.
use std::{
  ffi::c_void,
  fs::{self, File},
  io,
  os::windows::{
    ffi::OsStrExt,
    fs::OpenOptionsExt,
    io::{AsRawHandle, FromRawHandle, OwnedHandle},
  },
  path::Path,
  ptr::null_mut,
};
use windows_sys::Win32::{
  Foundation::{HANDLE, LocalFree},
  Security::{Authorization::*, *},
  Storage::FileSystem::*,
  System::Threading::{GetCurrentProcess, OpenProcessToken},
};

struct Local(*mut c_void);
impl Drop for Local {
  fn drop(&mut self) {
    // SAFETY: These allocations are returned by the security APIs below.
    unsafe {
      LocalFree(self.0);
    }
  }
}

fn user<T>(f: impl FnOnce(PSID) -> io::Result<T>) -> io::Result<T> {
  let mut token = null_mut();
  let mut storage = [0u64; 16];
  let mut used = 0;
  // SAFETY: The pseudo-handle denotes this process. TOKEN_USER and a
  // maximum-size SID fit in the aligned stack buffer. The SID is borrowed
  // only while that storage and the query handle are both live.
  unsafe {
    if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
      return Err(io::Error::last_os_error());
    }
    let _owned = OwnedHandle::from_raw_handle(token);
    if GetTokenInformation(
      token,
      TokenUser,
      storage.as_mut_ptr().cast(),
      size_of_val(&storage) as u32,
      &mut used,
    ) == 0
    {
      return Err(io::Error::last_os_error());
    }
    f((*storage.as_ptr().cast::<TOKEN_USER>()).User.Sid)
  }
}

pub(crate) fn security<T>(f: impl FnOnce(&SECURITY_ATTRIBUTES) -> io::Result<T>) -> io::Result<T> {
  user(|sid| {
    let mut string = null_mut();
    let mut acl = null_mut();
    // SAFETY: Converted SIDs are terminated UTF-16. Both allocations
    // outlive creation of the file, directory or named pipe.
    unsafe {
      if ConvertSidToStringSidW(sid, &mut string) == 0 {
        return Err(io::Error::last_os_error());
      }
      let _text = Local(string.cast());
      let mut n = 0;
      while *string.add(n) != 0 {
        n += 1;
      }
      let who = String::from_utf16_lossy(std::slice::from_raw_parts(string, n));
      let rule = format!("O:{who}D:P(A;OICI;GA;;;{who})\0")
        .encode_utf16()
        .collect::<Vec<_>>();
      if ConvertStringSecurityDescriptorToSecurityDescriptorW(
        rule.as_ptr(),
        SDDL_REVISION_1,
        &mut acl,
        null_mut(),
      ) == 0
      {
        return Err(io::Error::last_os_error());
      }
      let _acl = Local(acl);
      f(&SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: acl,
        bInheritHandle: 0,
      })
    }
  })
}

pub(crate) fn private(handle: HANDLE, kind: SE_OBJECT_TYPE) -> io::Result<()> {
  user(|sid| {
    let (mut owner, mut acl, mut desc) = (null_mut(), null_mut(), null_mut());
    let denied = || {
      io::Error::new(
        io::ErrorKind::PermissionDenied,
        "Expected private storage owned by this user",
      )
    };
    // SAFETY: GetSecurityInfo supplies the descriptor, its SID and ACL.
    // GetAce returns entries in that allocation. Read a SID only for an
    // ordinary access-allowed ACE and keep the descriptor alive throughout.
    unsafe {
      let code = GetSecurityInfo(
        handle,
        kind,
        OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
        &mut owner,
        null_mut(),
        &mut acl,
        null_mut(),
        &mut desc,
      );
      if code != 0 {
        return Err(io::Error::from_raw_os_error(code as i32));
      }
      let _desc = Local(desc);
      if owner.is_null() || acl.is_null() || EqualSid(owner, sid) == 0 {
        return Err(denied());
      }
      for i in 0..u32::from((*acl).AceCount) {
        let mut ace = null_mut();
        if GetAce(acl, i, &mut ace) == 0 {
          return Err(io::Error::last_os_error());
        }
        let header = &*ace.cast::<ACE_HEADER>();
        if header.AceType == 1 {
          continue;
        } // ACCESS_DENIED_ACE_TYPE
        if header.AceType != 0 {
          return Err(denied());
        }
        let trustee = std::ptr::addr_of_mut!((*ace.cast::<ACCESS_ALLOWED_ACE>()).SidStart).cast();
        if EqualSid(trustee, sid) == 0
          && IsWellKnownSid(trustee, WinLocalSystemSid) == 0
          && IsWellKnownSid(trustee, WinBuiltinAdministratorsSid) == 0
          && !(u32::from(header.AceFlags) & INHERIT_ONLY_ACE != 0
            && IsWellKnownSid(trustee, WinCreatorOwnerSid) != 0)
        {
          return Err(denied());
        }
      }
    }
    Ok(())
  })
}

pub fn create_private_dir(path: &Path) -> io::Result<()> {
  if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
    fs::create_dir_all(parent)?;
  }
  let wide = path
    .as_os_str()
    .encode_wide()
    .chain([0])
    .collect::<Vec<_>>();
  security(|attrs| {
    // SAFETY: Both the terminated path and security descriptor are valid
    // for this synchronous call. Never change an existing directory's ACL.
    if unsafe { CreateDirectoryW(wide.as_ptr(), attrs) } == 0 {
      let e = io::Error::last_os_error();
      if e.kind() != io::ErrorKind::AlreadyExists {
        return Err(e);
      }
    }
    Ok(())
  })?;
  inspect(path, true).map(|_| ())
}

/// Require a private, regular host object. Reject junctions, symbolic
/// links and additional file links before using a local update slot.
pub fn inspect(path: &Path, directory: bool) -> io::Result<(u64, u64)> {
  let file = File::options()
    .access_mode(READ_CONTROL | FILE_READ_ATTRIBUTES)
    .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
    .open(path)?;
  check(&file, directory)
}

pub(crate) fn check(file: &File, directory: bool) -> io::Result<(u64, u64)> {
  let raw = file.as_raw_handle();
  private(raw, SE_FILE_OBJECT)?;
  let mut info = BY_HANDLE_FILE_INFORMATION::default();
  // SAFETY: The borrowed handle and stack output stay live through the call.
  if unsafe { GetFileInformationByHandle(raw, &mut info) } == 0 {
    return Err(io::Error::last_os_error());
  }
  if (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0) != directory
    || info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
    || (!directory && info.nNumberOfLinks != 1)
  {
    return Err(io::Error::other(
      "Unexpected local storage link or file type",
    ));
  }
  Ok((
    u64::from(info.dwVolumeSerialNumber),
    u64::from(info.nFileIndexHigh) << 32 | u64::from(info.nFileIndexLow),
  ))
}

pub fn lock_file(path: &Path) -> io::Result<File> {
  let file = File::options()
    .read(true)
    .write(true)
    .create(true)
    .truncate(false)
    .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
    .open(path)?;
  check(&file, false)?;
  Ok(file)
}
