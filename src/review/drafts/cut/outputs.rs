//! Render rows identify an immutable input revision. A local file can
//! disappear or be replaced without invalidating that input.
mod comparison;
mod panel;
use super::{history::Action, *};
use crate::{
  render::{
    self, View,
    output::{self, Local, Poster, local_path},
  },
  review::studio,
};
pub(in crate::review) use comparison::OutputComparison;
use gpui::Context;
pub(super) use panel::Panel;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
  Frame,
  Range,
  Export,
  Video,
}

#[derive(Deserialize)]
struct Stored {
  frame: bool,
  timeline_id: Option<String>,
  kind: Option<Kind>,
  audio: Option<render::AudioMode>,
  output: String,
  #[serde(flatten)]
  clock: render::clock::Output,
  width: u32,
  view: View,
  quick_v1: Option<String>,
}

#[derive(Serialize)]
struct Entry {
  output_id: u64,
  revision: u64,
  created_ms: u64,
  actor: String,
  output: String,
  kind: Kind,
  audio: Option<render::AudioMode>,
  #[serde(flatten)]
  clock: render::clock::Output,
  frame_count: u64,
  width: u32,
  height: u32,
  view: View,
  timeline_matches: Option<bool>,
  file_status: Local,
  #[serde(skip)]
  poster: Option<Poster>,
}

#[derive(Serialize)]
struct Page {
  outputs: Vec<Entry>,
  invalid: usize,
  next_before_id: Option<u64>,
}

fn local_status(root: &Path, s: &Stored, verify: bool) -> Local {
  let path = match local_path(root, &s.output, s.frame) {
    Ok(p) => p,
    Err(status) => return status,
  };
  let Some(expected) = s.quick_v1.as_ref().filter(|_| verify) else {
    return Local::Available;
  };
  match resources::quick(&path) {
    Ok(actual) if actual == *expected => Local::QuickMatch,
    Ok(_) => Local::Changed,
    Err(_) => Local::Unreadable,
  }
}

fn decode(
  row: &rusqlite::Row<'_>,
  root: &Path,
  verify: bool,
  db: &Connection,
  timelines: &mut HashMap<u64, String>,
) -> Result<Entry> {
  let s: Stored = serde_json::from_str(&row.get::<_, String>(4)?)?;
  output::check_output_name(&s.output, if s.frame { "png" } else { "mp4" })
    .map_err(anyhow::Error::msg)?;
  let revision = row.get::<_, u64>(1)?;
  let actual = if let Some(t) = timelines.get(&revision) {
    t
  } else {
    let hash = resources::stored(db, revision)?.stored_timeline_id();
    timelines.entry(revision).or_insert(hash)
  };
  let timeline_matches = s.timeline_id.as_ref().map(|id| id == actual);
  let kind = s
    .kind
    .unwrap_or(if s.frame { Kind::Frame } else { Kind::Video });
  let clock = s.clock;
  ensure!(
    (kind == Kind::Frame) == s.frame
      && clock.start < clock.end
      && (!s.frame || clock.end - clock.start == 1),
    "Invalid output range"
  );
  let (width, height) = render::dimensions(s.width).map_err(anyhow::Error::msg)?;
  ensure!(clock.valid_grid(), "Invalid output frame grid");
  let poster = verify
    .then(|| Poster::load(root, &s.output, s.frame))
    .flatten();
  let file_status = local_status(root, &s, verify);
  Ok(Entry {
    poster: poster.filter(|_| matches!(file_status, Local::Available | Local::QuickMatch)),
    output_id: row.get(0)?,
    revision,
    timeline_matches,
    created_ms: row.get(2)?,
    actor: row.get(3)?,
    output: s.output,
    kind,
    audio: s.audio,
    clock,
    frame_count: clock.frame_count(),
    width,
    height,
    view: s.view,
    file_status,
  })
}

fn single(file: &Path, root: &Path, id: u64, verify: bool) -> Result<Entry> {
  let db = open(file, false)?;
  let mut stmt = db.prepare("SELECT id,revision,created_ms,actor,body FROM renders WHERE id=?")?;
  let mut rows = stmt.query([id])?;
  decode(
    rows.next()?.context("Unknown output ID")?,
    root,
    verify,
    &db,
    &mut HashMap::new(),
  )
  .map_err(|_| anyhow::anyhow!("Invalid output record"))
}

// Page on the database row ID. A concurrent export can only prepend a row,
// so repeated filenames and newly completed jobs never shift older pages.
fn page(file: &Path, root: &Path, before: Option<u64>, limit: usize, verify: bool) -> Result<Page> {
  let db = open(file, false)?;
  let mut query = db.prepare(
    "SELECT id,revision,created_ms,actor,body FROM renders
    WHERE id < ? ORDER BY id DESC LIMIT ?",
  )?;
  let mut rows = query.query(params![before.unwrap_or(i64::MAX as u64), limit + 1])?;
  let mut out = Page {
    outputs: vec![],
    invalid: 0,
    next_before_id: None,
  };
  let mut last = None;
  let mut timelines = HashMap::new();
  while let Some(row) = rows.next()? {
    if out.outputs.len() + out.invalid == limit {
      out.next_before_id = last;
      break;
    }
    last = Some(row.get::<_, u64>(0)?);
    match decode(row, root, verify, &db, &mut timelines) {
      Ok(entry) => out.outputs.push(entry),
      Err(_) => out.invalid += 1,
    }
  }
  Ok(out)
}

impl History {
  pub(super) fn output_page(
    &self,
    root: &Path,
    id: &str,
    before: Option<u64>,
    limit: Option<usize>,
    only: Option<u64>,
  ) -> Result<Value> {
    let rows = if let Some(key) = only {
      ensure!(
        before.is_none() && limit.is_none(),
        "Choose one output or request a page"
      );
      Page {
        outputs: vec![single(&self.path, root, key, true)?],
        invalid: 0,
        next_before_id: None,
      }
    } else {
      let size = limit.unwrap_or(25);
      ensure!(
        (1..=100).contains(&size) && before != Some(0),
        "Use a limit from 1 to 100 and a positive cursor"
      );
      page(&self.path, root, before, size, false)?
    };
    let mut data = serde_json::to_value(rows)?;
    data["sequence_id"] = json!(id);
    data["head"] = json!(self.active().head);
    Ok(data)
  }
}

impl Review {
  pub(super) fn preview_output(
    &mut self,
    id: &str,
    key: u64,
    compare: bool,
    cx: &mut Context<Self>,
  ) -> Result<Value> {
    let h = self
      .drafts
      .book
      .files
      .get(id)
      .context("Unknown sequence or legacy project")?;
    let saved = single(&h.path, &self.clips_dir, key, compare)?;
    ensure!(
      saved.timeline_matches != Some(false),
      "This render's timeline differs from its recorded revision. Inspect the revision through History."
    );
    // Check the file before parking any viewer state. A revision-only
    // preview must still work when the local export is gone.
    let reference = compare.then(|| OutputComparison::new(&saved)).transpose()?;
    let revision = saved.revision;
    let parked = self.tape.sequence_id.as_deref() != Some(id);
    // A full export should open on the detail the reviewer is inspecting.
    // Keep the normal input-only preview anchored to the render's start.
    let (position, viewport) = if parked {
      (self.tabs.get(id).map(|tab| tab.bookmark.position), None)
    } else {
      (Some(self.tape_position()), Some(self.projected_viewport()))
    };
    let at = position
      .filter(|at| compare && saved.clock.contains(*at))
      .unwrap_or(saved.clock.start);
    let mut data = self
      .preview_checked(id, revision, cx, |tape| {
        (saved.clock.end <= tape.duration())
          .then_some(())
          .ok_or_else(|| "Output lies outside its revision".into())
      })
      .map_err(anyhow::Error::msg)?;
    let tape = self.edit_tape_mut(parked.then_some(id)).1;
    tape.output_comparison = reference.map(Box::new);
    if saved.kind != Kind::Frame {
      tape.mark_output(saved.clock.start..saved.clock.end);
    }
    if parked {
      let tab = self.tabs.get_mut(id).expect("preview tab");
      tab.bookmark.position = at;
      tab.bookmark.monitor = saved.view;
    } else {
      self.prepare_monitor_view(saved.view);
      self.select_timeline(cx);
      self.seek_tape(at, 0., cx);
      if let Some(window) = viewport.filter(|w| compare && w.contains(at)) {
        self.set_tape_window(window.resized(self.tape.duration()), cx);
      }
    }
    if let Some(panel) = self
      .drafts
      .book
      .files
      .get_mut(id)
      .and_then(|h| h.outputs.as_mut())
    {
      panel.selected = Some((key, revision));
    }
    data["output_id"] = json!(key);
    if compare {
      data["compare_output"] = json!(true);
      data["tape_ms"] = json!(at);
      data["file_status"] = json!(saved.file_status);
    }
    data["start_ms"] = json!(saved.clock.start);
    data["end_ms"] = json!(saved.clock.end);
    data["frame_count"] = json!(saved.frame_count);
    data["frame_grid"] = json!(saved.clock.sampling);
    data["view"] = json!(saved.view);
    data["audio"] = json!(saved.audio);
    cx.notify();
    Ok(data)
  }
}
