//! Check embedded resources in small batches. Only read existing copies on
//! workers. Restore missing files and publish verification results in order.
use super::*;
use crate::library::storage::{check_files, file_stamp};
use std::borrow::Cow;
use std::io::{ErrorKind, Write};

const MAX_BYTES: usize = 24 << 20;
const MAX_FILES: usize = 96;

struct Resource<'a> {
  digest: String,
  path: PathBuf,
  scene: bool,
  data: Cow<'a, [u8]>,
}

impl Resource<'_> {
  fn verify(&self) -> Result<Option<String>> {
    ensure!(
      hex(Sha256::new().chain_update(&self.data)) == self.digest,
      "Corrupt embedded resource"
    );
    match self.path.symlink_metadata() {
      Ok(meta) => check_copy(&self.path, &meta, &self.data).map(Some),
      Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
      Err(e) => Err(e.into()),
    }
  }

  fn restore(&self, stamp: Option<String>) -> Result<()> {
    if let Some(stamp) = stamp {
      if self.scene {
        crate::scene::assets::remember_verified(&self.digest, stamp);
      }
    } else {
      let mut tmp = tempfile::NamedTempFile::new_in(self.path.parent().unwrap())?;
      tmp.write_all(&self.data)?;
      tmp.persist_noclobber(&self.path)?;
    }
    Ok(())
  }
}

fn flush(batch: &mut Vec<Resource<'_>>) -> Result<()> {
  let stamps = check_files(batch, Resource::verify)?;
  for (resource, stamp) in batch.drain(..).zip(stamps) {
    resource.restore(stamp)?;
  }
  Ok(())
}

pub(in crate::review::drafts::cut) fn extract(db: &Connection, root: &Path) -> Result<()> {
  let mut statement = db.prepare("SELECT key,kind,data FROM assets")?;
  let mut rows = statement.query([])?;
  let mut batch = Vec::new();
  let mut bytes = 0;
  while let Some(row) = rows.next()? {
    let key: String = row.get(0)?;
    let kind: String = row.get(1)?;
    let path = asset_path(root, &key, &kind)?;
    let (digest, _) = split_key(&key)?;
    let data = row.get_ref(2)?.as_blob()?;
    if bytes + data.len() > MAX_BYTES || batch.len() >= MAX_FILES {
      flush(&mut batch)?;
      bytes = 0;
    }
    let resource = Resource {
      digest: digest.to_owned(),
      path,
      scene: kind == "scene",
      data: Cow::Borrowed(data),
    };
    // A single soundtrack or large image can exceed the batch budget.
    // Check it in place without copying the SQLite blob.
    if data.len() > MAX_BYTES {
      resource.restore(resource.verify()?)?;
    } else {
      bytes += data.len();
      batch.push(Resource {
        data: Cow::Owned(data.to_vec()),
        ..resource
      });
    }
  }
  flush(&mut batch)
}

// Compare with the already checked payload. Only a regular file that stays
// unchanged through the last byte can seed the scene verification cache.
fn check_copy(path: &Path, meta: &fs::Metadata, data: &[u8]) -> Result<String> {
  use rustix::fs::{Mode, OFlags, open};
  const CONFLICT: &str = "Conflicting local resource. Check the media or LUT cache";
  ensure!(meta.is_file() && meta.len() == data.len() as u64, CONFLICT);
  let before = file_stamp(meta)?;
  let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK;
  let mut file = fs::File::from(open(path, flags, Mode::empty())?);
  ensure!(file_stamp(&file.metadata()?)? == before, CONFLICT);
  let mut buffer = vec![0; data.len().min(BLOCK as usize)];
  for block in data.chunks(BLOCK as usize) {
    let local = &mut buffer[..block.len()];
    file.read_exact(local)?;
    ensure!(local == block, CONFLICT);
  }
  ensure!(file_stamp(&path.symlink_metadata()?)? == before, CONFLICT);
  Ok(before)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn extraction_crosses_batches_and_checks_a_large_track_in_place() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let db = Connection::open_in_memory()?;
    db.execute_batch(include_str!("../schema.sql"))?;
    let mut expected = Vec::new();
    for i in 0..=MAX_FILES + 2 {
      let bytes = if i == MAX_FILES + 1 { MAX_BYTES + 1 } else { i };
      let hash = hex(Sha256::new().chain_update(vec![0u8; bytes]));
      let key = format!("{hash}/music.wav");
      db.execute(
        "INSERT INTO assets VALUES(?, 'music', zeroblob(?))",
        (&key, bytes),
      )?;
      expected.push((asset_path(root, &key, "music")?, bytes as u64));
    }
    extract(&db, root)?;
    extract(&db, root)?;
    for (path, bytes) in &expected {
      assert_eq!(path.metadata()?.len(), *bytes);
    }
    for i in [MAX_FILES / 2, MAX_FILES + 1] {
      let path = &expected[i].0;
      let mut output = fs::OpenOptions::new().write(true).open(path)?;
      output.seek(SeekFrom::End(-1))?;
      output.write_all(&[1])?;
      assert!(
        extract(&db, root)
          .unwrap_err()
          .to_string()
          .contains("Conflicting local resource")
      );
      output.seek(SeekFrom::End(-1))?;
      output.write_all(&[0])?;
    }
    Ok(())
  }

  #[test]
  fn extraction_checks_both_copies_and_never_overwrites_a_conflict() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let db = Connection::open_in_memory()?;
    db.execute_batch(include_str!("../schema.sql"))?;
    let data = vec![17u8; 2 * BLOCK as usize + 1];
    let hash = hex(Sha256::new().chain_update(&data));
    let key = format!("{hash}/{hash}.png");
    let path = asset_path(root, &key, "scene")?;
    db.execute("INSERT INTO assets VALUES(?, 'scene', ?)", (&key, &data))?;
    extract(&db, root)?;
    assert_eq!(fs::read(&path)?, data);
    let first = stamp(&path)?;
    extract(&db, root)?;
    assert_eq!(stamp(&path)?, first);

    let conflict = || {
      let error = extract(&db, root).unwrap_err();
      assert!(error.to_string().contains("Conflicting local resource"));
    };
    for i in [0, BLOCK as usize, data.len() - 1] {
      let mut changed = data.clone();
      changed[i] ^= 1;
      fs::write(&path, &changed)?;
      conflict();
      assert_eq!(fs::read(&path)?, changed);
    }
    for len in [data.len() - 1, data.len() + 1] {
      fs::write(&path, vec![17u8; len])?;
      conflict();
      assert_eq!(path.metadata()?.len(), len as u64);
    }
    fs::remove_file(&path)?;
    let target = root.join("elsewhere");
    std::os::unix::fs::symlink(&target, &path)?;
    conflict();
    fs::write(&target, &data)?;
    conflict();
    assert!(path.is_symlink());

    fs::remove_file(&path)?;
    extract(&db, root)?;
    let mut damaged = data.clone();
    damaged[0] ^= 1;
    db.execute("UPDATE assets SET data=?", [&damaged])?;
    let error = extract(&db, root).unwrap_err();
    assert!(error.to_string().contains("Corrupt embedded resource"));
    assert_eq!(fs::read(&path)?, data);
    Ok(())
  }
}
