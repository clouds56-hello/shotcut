//! Camera originals stay external. Always check embedded photos, music and
//! LUTs on extraction. Photo playback copies are disposable.
use super::*;
use crate::library::Clip;
pub(super) use crate::library::storage::{fingerprint, folder};
use crate::library::{
  inputs,
  storage::{filename, hash_file, hex, stamp, valid_digest},
};
use sha2::{Digest, Sha256};
use std::io::{Read, Seek, SeekFrom, Write};

// Include the byte length and offsets in a versioned digest. The first
// and last windows cover container headers and trailers; short inputs
// are read exactly once even if they straddle the sampling threshold.
const BLOCK: u64 = 128 * 1024;
const WINDOWS: u64 = 16;
pub(super) const BUDGET: u64 = BLOCK * WINDOWS;

fn sample(source: &mut (impl Read + Seek), bytes: u64) -> Result<String> {
  let mut hash = Sha256::new();
  hash.update(b"clip-review/source/v1");
  hash.update(bytes.to_le_bytes());
  let mut buffer = vec![0; BLOCK as usize];
  let windows = bytes.div_ceil(BLOCK).min(WINDOWS);
  for n in 0..windows {
    let offset = if bytes <= BUDGET {
      n * BLOCK
    } else {
      ((bytes - BLOCK) as u128 * n as u128 / (WINDOWS - 1) as u128) as u64
    };
    let data = &mut buffer[..(bytes - offset).min(BLOCK) as usize];
    source.seek(SeekFrom::Start(offset))?;
    source.read_exact(data)?;
    hash.update(offset.to_le_bytes());
    hash.update(data);
  }
  Ok(hex(hash))
}

pub(super) fn quick(path: &Path) -> Result<String> {
  let before = stamp(path)?;
  let mut f = fs::File::open(path)?;
  let len = f.metadata()?.len();
  let result = sample(&mut f, len)?;
  ensure!(stamp(path)? == before, "Source changed during sampling");
  Ok(result)
}

pub(super) fn embed(db: &Connection, root: &Path, path: &Path, kind: &str) -> Result<String> {
  let name = filename(path)?;
  let hash = fingerprint(root, path, false)?;
  let key = format!("{hash}/{name}");
  if !db.query_row(
    "SELECT EXISTS(SELECT 1 FROM assets WHERE key=?1 AND kind=?2)",
    (&key, kind),
    |r| r.get::<_, bool>(0),
  )? {
    if kind == "lut" {
      ensure!(
        !db.query_row(
          "SELECT EXISTS(SELECT 1 FROM assets WHERE kind='lut' AND substr(key,66)=?)",
          [name],
          |r| r.get::<_, bool>(0)
        )?,
        "A saved LUT changed. Use a new filename"
      );
    }
    let data = fs::read(path)?;
    ensure!(
      hex(Sha256::new().chain_update(&data)) == hash,
      "Resource changed during import"
    );
    db.execute("INSERT INTO assets VALUES(?,?,?)", (&key, kind, data))?;
  }
  Ok(key)
}

fn split_key(key: &str) -> Result<(&str, &str)> {
  let (digest, name) = key.split_once('/').context("Invalid embedded resource")?;
  ensure!(
    valid_digest(digest) && filename(Path::new(name))? == name,
    "Invalid embedded resource"
  );
  Ok((digest, name))
}

pub(super) fn asset_path(root: &Path, key: &str, kind: &str) -> Result<PathBuf> {
  let (digest, name) = split_key(key)?;
  let dir = match kind {
    "image" => return inputs::input_path(root, digest, name),
    "scene" => {
      let (hash, ext) = name.split_once('.').context("Invalid scene asset")?;
      ensure!(hash == digest, "Mismatched scene asset digest");
      return crate::scene::assets::path(&crate::scene::assets::directory(root)?, digest, ext);
    }
    "music" => folder(root, &[".clip-review", inputs::EMBEDDED_MUSIC, digest])?,
    "lut" => {
      crate::compositor::validate_lut_name(name).map_err(anyhow::Error::msg)?;
      folder(root, &[".clip-review", "luts"])?
    }
    _ => bail!("Unsupported resource"),
  };
  Ok(dir.join(name))
}

pub(super) fn extract(db: &Connection, root: &Path) -> Result<()> {
  let mut statement = db.prepare("SELECT key,kind,data FROM assets")?;
  let mut rows = statement.query([])?;
  while let Some(row) = rows.next()? {
    let key: String = row.get(0)?;
    let kind: String = row.get(1)?;
    let path = asset_path(root, &key, &kind)?;
    let data = row.get_ref(2)?.as_blob()?;
    let digest = hex(Sha256::new().chain_update(data));
    ensure!(key.starts_with(&digest), "Corrupt embedded resource");
    if path.symlink_metadata().is_ok() {
      ensure!(
        path.symlink_metadata()?.is_file() && hash_file(&path)? == digest,
        "Conflicting local resource. Check the media or LUT cache"
      );
    } else {
      let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
      tmp.write_all(data)?;
      tmp.persist_noclobber(path)?;
    }
  }
  Ok(())
}

// Colons and slashes cannot occur in recording basenames. Two imported
// photos with the same name can coexist in the same document.
fn source_key(clip: &Clip) -> String {
  match &clip.image_sha256 {
    Some(hash) => format!("image:{hash}/{}", clip.source_file),
    None => clip.source_file.clone(),
  }
}

pub(super) fn freeze(
  db: &Connection,
  root: &Path,
  source: &Path,
  clips: &[Clip],
  edit: &Edit,
) -> Result<String> {
  edit.resolve(clips).map_err(anyhow::Error::msg)?;
  for id in edit.inputs() {
    if db.query_row("SELECT EXISTS(SELECT 1 FROM clips WHERE id=?)", [id], |r| {
      r.get::<_, bool>(0)
    })? {
      continue;
    }
    let clip = clips
      .iter()
      .find(|c| c.segment_id == id)
      .context("Unknown clip")?;
    let name = source_key(clip);
    let path = if let Some(digest) = &clip.image_sha256 {
      let path = inputs::input_path(root, digest, &clip.source_file)?;
      let key = embed(db, root, &path, "image")?;
      ensure!(
        name == format!("image:{key}"),
        "Image changed before saving"
      );
      path
    } else {
      clip.media_path(source).map_err(anyhow::Error::msg)?
    };
    let hash = quick(&path).with_context(|| format!("Cannot sample {}", clip.source_file))?;
    db.execute(
      "INSERT OR IGNORE INTO sources VALUES(?,?,?,?)",
      (&name, path.metadata()?.len(), &hash, &clip.image_sha256),
    )?;
    let saved: String =
      db.query_row("SELECT quick_v1 FROM sources WHERE name=?", [&name], |r| {
        r.get(0)
      })?;
    ensure!(hash == saved, "Source content changed");
    let mut value = serde_json::to_value(clip)?;
    if let Some(camera) = &clip.recommended_camera_path {
      value["recommended_camera_path"] = camera.clone();
    }
    db.execute(
      "INSERT INTO clips VALUES(?,?,?)",
      (id, &name, value.to_string()),
    )?;
  }
  let mut body = edit.clone();
  if let Some(track) = &mut body.music {
    track.path = embed(db, root, &track.path, "music")?.into();
  }
  let mut looks = vec![&body.effects];
  if let Some(scene) = &body.effects.scene {
    let resources = scene.checked_resources(root)?;
    let dir = crate::scene::assets::directory(root)?;
    let mut exists =
      db.prepare_cached("SELECT EXISTS(SELECT 1 FROM assets WHERE key=?1 AND kind='scene')")?;
    for (hash, ext) in resources {
      let key = format!("{hash}/{hash}.{ext}");
      if exists.query_row([&key], |row| row.get::<_, bool>(0))? {
        continue;
      }
      let p = crate::scene::assets::path(&dir, hash, ext)?;
      ensure!(
        embed(db, root, &p, "scene")? == key,
        "Scene asset changed during save."
      );
    }
    scene.walk(&mut |s| {
      if let crate::scene::Source::Sequence { snapshot } = s {
        looks.push(&snapshot.effects)
      }
    });
  }
  for name in looks.into_iter().flat_map(crate::effects::Recipe::luts) {
    let path = crate::compositor::lut_path(&root.join(".clip-review/luts"), name)
      .map_err(anyhow::Error::msg)?;
    embed(db, root, &path, "lut")?;
  }
  Ok(serde_json::to_string(&body)?)
}

// Comparing immutable edits only needs the saved values. Keep embedded
// references as keys so that a comparison never opens media or restores it.
pub(super) fn stored(db: &Connection, rev: u64) -> Result<Edit> {
  let edit = body(db, rev)?;
  if let Some(track) = &edit.music {
    split_key(
      track
        .path
        .to_str()
        .context("Invalid soundtrack reference")?,
    )?;
    track.validate_mix().map_err(anyhow::Error::msg)?;
  }
  edit.validate_picture().map_err(anyhow::Error::msg)?;
  Ok(edit)
}

fn body(db: &Connection, rev: u64) -> Result<Edit> {
  let body: String = db.query_row("SELECT body FROM revisions WHERE id=?", [rev], |r| r.get(0))?;
  Ok(serde_json::from_str(&body)?)
}

pub(super) fn thaw(db: &Connection, root: &Path, rev: u64) -> Result<Edit> {
  let mut edit = body(db, rev)?;
  if let Some(track) = &mut edit.music {
    let key = track
      .path
      .to_str()
      .context("Invalid soundtrack reference")?
      .to_owned();
    track.path = asset_path(root, &key, "music")?;
    ensure!(
      db.query_row(
        "SELECT EXISTS(SELECT 1 FROM assets WHERE key=? AND kind='music')",
        [key],
        |r| r.get::<_, bool>(0)
      )?,
      "Missing embedded track"
    );
  }
  edit.validate().map_err(anyhow::Error::msg)?;
  if let Some(scene) = &edit.effects.scene {
    let mut exists =
      db.prepare("SELECT EXISTS(SELECT 1 FROM assets WHERE key=? AND kind='scene')")?;
    for (hash, ext) in scene.resources() {
      let key = format!("{hash}/{hash}.{ext}");
      ensure!(
        exists.query_row([key], |r| r.get::<_, bool>(0))?,
        "Missing embedded scene resource."
      );
    }
  }
  Ok(edit)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Check {
  Open,
  Quick,
  Full,
}
pub(super) type Matches = HashMap<String, (String, Option<String>, PathBuf)>;

pub(super) fn register_full(db: &Connection, root: &Path, sources: &Path) -> Result<()> {
  let mut query = db.prepare("SELECT name,quick_v1 FROM sources")?;
  let rows = query.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
  for row in rows {
    let (name, expected) = row?;
    if name.starts_with("image:") {
      continue;
    }
    let source = sources.join(&name);
    let hash = fingerprint(root, &source, false)?;
    ensure!(quick(&source)? == expected, "Source changed during import");
    db.execute("UPDATE sources SET sha256=? WHERE name=?", (hash, name))?;
  }
  Ok(())
}

pub(super) fn match_sources(
  db: &Connection,
  root: &Path,
  sources: &Path,
  mode: Check,
  matched: &mut Matches,
) -> Result<(usize, u64, usize)> {
  let mut stmt = db.prepare("SELECT name,bytes,quick_v1,sha256 FROM sources")?;
  let mut rows = stmt.query([])?;
  let mut files = 0;
  let mut bytes_read = 0;
  let mut full_available = 0;
  while let Some(row) = rows.next()? {
    let name: String = row.get(0)?;
    let bytes: u64 = row.get(1)?;
    let hash: String = row.get(2)?;
    let full: Option<String> = row.get(3)?;
    let image = name.strip_prefix("image:");
    let expected = if let Some(key) = image {
      ensure!(
        db.query_row(
          "SELECT EXISTS(SELECT 1 FROM assets WHERE key=? AND kind='image')",
          [key],
          |r| r.get::<_, bool>(0)
        )? && key.split_once('/').map(|(hash, _)| hash) == full.as_deref(),
        "Missing or inconsistent embedded picture"
      );
      asset_path(root, key, "image")?
    } else {
      ensure!(
        filename(Path::new(&name))? == name,
        "Invalid recording name"
      );
      sources.join(&name)
    };
    ensure!(
      valid_digest(&hash) && full.as_deref().is_none_or(valid_digest),
      "Invalid source fingerprint"
    );
    if full.is_some() {
      full_available += 1;
    }
    if mode == Check::Full {
      ensure!(
        full.is_some(),
        "No full hash was recorded for {name}. Use quick verification"
      );
    }
    if !matched.contains_key(&name) {
      let mut path = None;
      let mut matches = |candidate: &Path| -> Result<bool> {
        if !candidate.is_file() || candidate.metadata()?.len() != bytes {
          return Ok(false);
        }
        let original = stamp(candidate)?;
        bytes_read += bytes.min(BUDGET);
        if quick(candidate)? != hash {
          return Ok(false);
        }
        if mode == Check::Full {
          bytes_read += bytes;
          if Some(hash_file(candidate)?) != full {
            return Ok(false);
          }
        }
        ensure!(
          stamp(candidate)? == original,
          "Source changed during verification"
        );
        Ok(true)
      };
      if matches(&expected)? {
        path = Some(expected.clone());
      }
      if image.is_none() && path.is_none() && sources.is_dir() {
        for item in fs::read_dir(sources)? {
          let entry = item?;
          if entry.file_type()?.is_file() && entry.path() != expected && matches(&entry.path())? {
            path = Some(entry.path());
            break;
          }
        }
      }
      ensure!(
        path.is_some() || (image.is_none() && mode == Check::Open && !expected.exists()),
        "Media mismatch or missing source: {name}"
      );
      matched.insert(
        name.clone(),
        (hash.clone(), full.clone(), path.unwrap_or(expected)),
      );
    }
    let (known, prior, linked) = &matched[&name];
    ensure!(
      *known == hash && (prior.is_none() || full.is_none() || prior == &full),
      "Conflicting source fingerprints"
    );
    if linked.is_file() {
      files += 1
    }
  }
  Ok((files, bytes_read, full_available))
}

pub(super) fn merge(
  db: &Connection,
  root: &Path,
  library: &mut Library,
  matched: &Matches,
) -> Result<()> {
  let mut stmt = db.prepare("SELECT id,body,source FROM clips")?;
  let mut rows = stmt.query([])?;
  while let Some(row) = rows.next()? {
    let id: String = row.get(0)?;
    let mut clip: Clip = serde_json::from_str(&row.get::<_, String>(1)?)?;
    clip.validate().map_err(anyhow::Error::msg)?;
    let name: String = row.get(2)?;
    ensure!(
      id == clip.segment_id && name == source_key(&clip),
      "Invalid frozen clip identity"
    );
    let (_, _, path) = matched.get(&name).context("Missing source fingerprint")?;
    clip.linked_source = Some(if let Some(hash) = &clip.image_sha256 {
      inputs::prepare_movie(root, hash, path)?
    } else {
      path.clone()
    });
    if let Some(old) = library.clips.iter_mut().find(|c| c.segment_id == id) {
      if old.linked_source.is_some() {
        ensure!(
          source_key(old) == name
            && old.source_collection == clip.source_collection
            && old.start_ms == clip.start_ms
            && old.end_ms == clip.end_ms,
          "Conflicting clip identity"
        );
      }
      clip.metadata_path = old.metadata_path.clone();
      *old = clip;
    } else {
      library.clips.push(clip);
    }
  }
  Ok(())
}
#[cfg(test)]
mod tests {
  use super::*;
  use std::io::{Cursor, Result as IoResult};

  struct Counted {
    reader: Cursor<Vec<u8>>,
    total: u64,
  }
  impl Read for Counted {
    fn read(&mut self, buffer: &mut [u8]) -> IoResult<usize> {
      let n = self.reader.read(buffer)?;
      self.total += n as u64;
      Ok(n)
    }
  }
  impl Seek for Counted {
    fn seek(&mut self, position: SeekFrom) -> IoResult<u64> {
      self.reader.seek(position)
    }
  }

  #[test]
  fn quick_match_has_a_fixed_read_budget_and_checks_both_ends() {
    for len in [
      1,
      BLOCK - 1,
      BLOCK,
      BLOCK + 1,
      BUDGET - 1,
      BUDGET,
      BUDGET + 1,
      8 * BUDGET,
    ] {
      let mut source = Counted {
        reader: Cursor::new(vec![0; len as usize]),
        total: 0,
      };
      let original = sample(&mut source, len).unwrap();
      assert_eq!(source.total, len.min(BUDGET));
      for index in [0, len - 1] {
        source.reader.get_mut()[index as usize] = 1;
        assert_ne!(original, sample(&mut source, len).unwrap());
        source.reader.get_mut()[index as usize] = 0;
      }
      assert_eq!(original, sample(&mut source, len).unwrap());
    }
  }
  #[test]
  fn unsampled_edits_need_a_full_check_and_a_same_size_decoy_is_skipped() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("take.mp4");
    let mut data = vec![0; BUDGET as usize * 3];
    fs::write(&src, &data).unwrap();
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(include_str!("schema.sql")).unwrap();
    db.execute(
      "INSERT INTO sources VALUES('take.mp4',?,?,?)",
      (data.len(), quick(&src).unwrap(), hash_file(&src).unwrap()),
    )
    .unwrap();
    data[BLOCK as usize + 1] = 1;
    fs::write(&src, &data).unwrap();
    let check = |mode| match_sources(&db, dir.path(), dir.path(), mode, &mut Matches::new());
    assert!(check(Check::Quick).is_ok());
    assert!(check(Check::Full).is_err());
    data[0] = 1;
    fs::write(&src, &data).unwrap();
    assert!(check(Check::Quick).is_err());
    data.fill(0);
    fs::write(dir.path().join("renamed.mp4"), data).unwrap();
    assert!(check(Check::Full).is_ok());
  }
}
