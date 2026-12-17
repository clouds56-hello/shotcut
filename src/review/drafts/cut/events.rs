use super::*;
use std::io::Write;

pub(in crate::review) fn record_render(
  path: &Path,
  rev: u64,
  actor: &str,
  mut render: Value,
  output: &Path,
) -> Result<u64> {
  // The render worker just published the file. Use the same bounded
  // sampling as media verification, including for large movie exports.
  if output.symlink_metadata().is_ok_and(|m| m.is_file())
    && let Ok(key) = resources::quick(output)
  {
    render["quick_v1"] = Value::String(key);
  }
  let db = open(path, true)?;
  db.execute(
    "INSERT INTO renders(revision,created_ms,actor,body) VALUES(?,?,?,?)",
    (rev, now(), actor, render.to_string()),
  )?;
  Ok(db.last_insert_rowid().try_into()?)
}

pub(in crate::review) fn save_note<T: Serialize>(
  path: &Path,
  rev: u64,
  actor: &str,
  id: &str,
  before: Option<&T>,
  note: &T,
  point: Option<&impl Serialize>,
) -> Result<()> {
  let mut db = open(path, true)?;
  let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
  let previous: Option<String> = tx
    .query_row(
      "SELECT body FROM annotations WHERE id=? ORDER BY event DESC LIMIT 1",
      [id],
      |r| r.get(0),
    )
    .optional()?;
  let expected = before.map(serde_json::to_value).transpose()?;
  let current = previous
    .as_deref()
    .map(serde_json::from_str::<Value>)
    .transpose()?;
  ensure!(
    expected == current,
    "The note changed. Refresh before editing"
  );
  tx.execute(
    "INSERT INTO annotations(id,revision,actor,body) VALUES(?,?,?,?)",
    (id, rev, actor, serde_json::to_string(note)?),
  )?;
  if before.is_none()
    && let Some(point) = point
  {
    // Older readers still see the ordinary frame note. Its spatial
    // attachment is immutable and shares the creation event's transaction.
    let event = tx.last_insert_rowid();
    tx.execute_batch(
      "CREATE TABLE IF NOT EXISTS annotation_points (
      event INTEGER PRIMARY KEY REFERENCES annotations(event), body TEXT NOT NULL
    ) STRICT",
    )?;
    tx.execute(
      "INSERT INTO annotation_points VALUES (?,?)",
      (event, serde_json::to_string(point)?),
    )?;
  }
  tx.commit()?;
  Ok(())
}

pub(in crate::review) struct Annotation {
  pub sequence_id: String,
  pub revision: Option<u64>,
  pub actor: String,
  pub body: String,
  pub point: Option<String>,
}

impl Book {
  pub(in crate::review) fn notes(&self) -> Result<BTreeMap<String, Annotation>> {
    let mut notes = BTreeMap::new();
    for (owner, history) in &self.files {
      let db = open(&history.path, false)?;
      let has_points: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='annotation_points')",
        [], |row| row.get(0)
      )?;
      let mut points = HashMap::new();
      if has_points {
        let mut query = db.prepare("SELECT event,body FROM annotation_points")?;
        let mut rows = query.query([])?;
        while let Some(row) = rows.next()? {
          points.insert(row.get::<_, i64>(0)?, row.get::<_, String>(1)?);
        }
      }
      // Later events change text or resolution. Only the creation event
      // identifies the picture the author actually saw.
      let mut query = db.prepare(
        "WITH ends AS (
           SELECT id, MIN(event) AS start, MAX(event) AS finish FROM annotations GROUP BY id
         )
         SELECT ends.id, first.revision, first.actor, last.body, ends.start
         FROM ends JOIN annotations AS first ON first.event = ends.start
                   JOIN annotations AS last ON last.event = ends.finish",
      )?;
      let mut rows = query.query([])?;
      while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let item = Annotation {
          sequence_id: owner.clone(),
          revision: row
            .get::<_, Option<u64>>(1)?
            .filter(|&r| history.info(r).is_ok()),
          actor: row.get(2)?,
          body: row.get(3)?,
          point: points.remove(&row.get::<_, i64>(4)?),
        };
        ensure!(
          notes.insert(id, item).is_none(),
          "Conflicting annotation ID"
        );
      }
    }
    Ok(notes)
  }
}

impl Review {
  pub(in crate::review) fn pin_snapshot(
    &mut self,
    name: &str,
    cx: &mut gpui::Context<Self>,
  ) -> Result<(), String> {
    self.flush_history(cx);
    let mut work = || -> Result<()> {
      let music_loading = self.any_music_loading();
      let p = self.project.as_mut().context("No open project")?;
      ensure!(
        p.portable() && p.path.extension().is_some_and(|s| s == "cutproj"),
        "A snapshot needs a .cutproj workspace"
      );
      ensure!(
        name.trim() == name
          && !name.is_empty()
          && name.len() <= 100
          && !name.chars().any(char::is_control),
        "Use a short snapshot name"
      );
      ensure!(
        !self.drafts.busy()
          && self.drafts.book.pending.is_empty()
          && self.drafts.error.is_none()
          && !music_loading,
        "Wait for all drafts to finish saving"
      );
      let mut manifest: Project = serde_json::from_slice(&fs::read(&p.path)?)?;
      ensure!(
        manifest.snapshots == p.snapshots
          && manifest
            .sequences
            .iter()
            .map(|s| &s.sequence_id)
            .eq(p.sequences.iter().map(|s| &s.sequence_id)),
        "Project changed on disk. Reload first"
      );
      let entries = self
        .drafts
        .book
        .files
        .iter()
        .map(|(id, h)| (id.clone(), h.active().head))
        .collect::<BTreeMap<_, _>>();
      ensure!(
        manifest.snapshots.insert(name.into(), entries).is_none(),
        "This snapshot already exists"
      );
      let mut tmp = tempfile::NamedTempFile::new_in(p.path.parent().unwrap())?;
      tmp.write_all(&serde_json::to_vec_pretty(&manifest)?)?;
      tmp.as_file().sync_all()?;
      tmp.persist(&p.path)?;
      p.snapshots = manifest.snapshots;
      cx.notify();
      Ok(())
    };
    work().map_err(|e| e.to_string())
  }
}
