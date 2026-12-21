use crate::{Error, Result};
use rusqlite::{Connection, OpenFlags, TransactionBehavior};
use std::{
  fs,
  path::{Path, PathBuf},
  time::{Duration, SystemTime, UNIX_EPOCH},
};
use tempfile::NamedTempFile;

pub const HISTORY: i32 = i32::from_be_bytes(*b"RV2P");
pub const WORKING: i32 = i32::from_be_bytes(*b"RV2W");
const VERSION: i32 = 1;

pub fn now() -> i64 {
  SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .unwrap_or_default()
    .as_millis() as i64
}

fn connect(path: &Path, write: bool) -> Result<Connection> {
  let flags = if write {
    OpenFlags::SQLITE_OPEN_READ_WRITE
  } else {
    OpenFlags::SQLITE_OPEN_READ_ONLY
  };
  let db = Connection::open_with_flags(
    path,
    flags | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_NOFOLLOW,
  )?;
  db.busy_timeout(Duration::from_secs(3))?;
  db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA foreign_keys=ON;")?;
  Ok(db)
}

pub fn create(
  path: &Path,
  kind: i32,
  init: impl FnOnce(&Connection) -> Result<()>,
) -> Result<PathBuf> {
  let absolute = std::path::absolute(path)?;
  let parent = absolute
    .parent()
    .ok_or(Error::Invalid("expected a file name"))?;
  // Resolve platform aliases in the parent before opening with NOFOLLOW.
  let temp = NamedTempFile::new_in(parent.canonicalize()?)?;
  {
    let mut db = connect(temp.path(), true)?;
    db.execute_batch("PRAGMA journal_mode=DELETE; PRAGMA synchronous=FULL;")?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.pragma_update(None, "application_id", kind)?;
    tx.pragma_update(None, "user_version", VERSION)?;
    init(&tx)?;
    tx.commit()?;
  }
  temp.as_file().sync_all()?;
  temp.persist_noclobber(&absolute).map_err(|e| e.error)?;
  Ok(fs::canonicalize(absolute)?)
}

pub fn open(path: &Path, kind: i32, write: bool) -> Result<Connection> {
  let db = connect(path, write)?;
  check(&db, "main", kind, write)?;
  Ok(db)
}

pub fn attach_history(db: &Connection, path: &Path, write: bool) -> Result<()> {
  let location = path
    .to_str()
    .ok_or(Error::Invalid("the project path must be UTF-8"))?;
  db.execute("ATTACH DATABASE ? AS history", [location])?;
  check(db, "history", HISTORY, write)
}

fn check(db: &Connection, schema: &'static str, kind: i32, write: bool) -> Result<()> {
  let number = |key: &str| {
    db.query_row(&format!("PRAGMA {schema}.{key}"), [], |r| {
      r.get::<_, i32>(0)
    })
  };
  if number("application_id")? != kind || number("user_version")? != VERSION {
    return Err(Error::Invalid("unexpected file kind or format version"));
  }
  if write {
    if db.is_readonly(schema)? {
      return Err(Error::Invalid("the document is read-only"));
    }
    // Publication spans two disk files. Both must use durable rollback journals.
    let mode: String = db.query_row(&format!("PRAGMA {schema}.journal_mode"), [], |r| r.get(0))?;
    if mode != "delete" {
      return Err(Error::Invalid("expected a DELETE rollback journal"));
    }
    db.execute_batch(&format!("PRAGMA {schema}.synchronous=FULL;"))?;
  }
  Ok(())
}
