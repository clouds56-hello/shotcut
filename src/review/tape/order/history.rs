mod scene;
use crate::fades::FadeCurve;
pub(in crate::review) use scene::keys::KeyChange;

// Retain identity separately from the display text. A shot and a placement
// may share a name, and names can contain spaces or punctuation.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(in crate::review) enum Subject {
  Shot { id: String },
  Track { id: String },
  Placement { id: String },
  Transition { from: String, to: String },
  Camera,
  Primary,
  Look,
  Mixer,
  Music,
  Sequence,
}

#[derive(Default)]
pub(in crate::review) struct Descriptions {
  entries: Vec<(Subject, Option<KeyChange>, Vec<String>)>,
  index: std::collections::HashMap<Subject, usize>,
}

impl Descriptions {
  pub(in crate::review) fn group(&mut self, subject: Subject) -> &mut Vec<String> {
    let i = self.index.entry(subject.clone()).or_insert_with(|| {
      self.entries.push((subject, None, vec![]));
      self.entries.len() - 1
    });
    &mut self.entries[*i].2
  }

  fn key(&mut self, subject: Subject, key: KeyChange, lines: Vec<String>) {
    self.entries.push((subject, Some(key), lines));
  }

  pub(in crate::review) fn groups(
    self,
  ) -> impl Iterator<Item = (Subject, Option<KeyChange>, Vec<String>)> {
    self
      .entries
      .into_iter()
      .filter(|(_, _, lines)| !lines.is_empty())
  }

  fn lines(self) -> Vec<String> {
    self.groups().flat_map(|(_, _, lines)| lines).collect()
  }
}

pub(super) fn scene_changes(
  before: &crate::effects::Recipe,
  after: &crate::effects::Recipe,
) -> Vec<String> {
  let mut groups = Descriptions::default();
  scene::describe(before.scene.as_deref(), after.scene.as_deref(), &mut groups);
  groups.lines()
}

use crate::review::music::{MusicSettings, offset_label};
use std::{collections::HashSet, ops::Range};

pub(super) type Shot = (usize, Range<u64>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Focus {
  Row(usize),
  Playhead,
  // A source change keeps the output time, even within a speed hold,
  // but also invalidates the library's record of which clips are used.
  Inputs,
}

pub(super) struct Replacement {
  pub row: usize,
  pub before: Shot,
  pub after: Shot,
  pub description: String,
}

struct Trim {
  row: usize,
  before: Range<u64>,
  after: Range<u64>,
}

fn describe_fade_curves(
  lines: &mut Vec<String>,
  label: &str,
  before: [FadeCurve; 2],
  after: [FadeCurve; 2],
) {
  for (i, edge) in ["in", "out"].into_iter().enumerate() {
    if before[i] != after[i] {
      lines.push(format!(
        "{label} fade {edge} midpoint   {}% → {}%",
        before[i].percent(),
        after[i].percent()
      ));
    }
  }
}

enum Edit {
  Effects(Vec<String>),
  Music,
  Move { from: usize, to: usize },
  Insert { shot: Shot, row: usize },
  Remove { shot: Shot, row: usize },
  Trim(Vec<Trim>),
  Inputs(Vec<Replacement>),
}

struct MusicChange {
  before: Option<MusicSettings>,
  after: Option<MusicSettings>,
}

// Changing the picture timing can replace a finished mix with an independent
// score. Keep that switch on the same step as the picture change.
struct Step {
  edit: Edit,
  music: Option<Box<MusicChange>>,
}

pub(super) enum Replay {
  Picture,
  Music(Option<MusicSettings>),
  Both(Option<MusicSettings>),
}

#[derive(Default)]
pub(super) struct History {
  edits: Vec<Step>,
  // Unchanged decisions share storage across order and trim operations.
  effects: Vec<std::sync::Arc<crate::effects::Recipe>>,
  saved_effects: Option<std::sync::Arc<crate::effects::Recipe>>,
  cursor: usize,
  saved: Vec<Shot>,
  // A single expected layout guards against stale callers, including changes
  // to rows outside a trim or a missing neighbor when undoing a removal.
  current: Vec<Shot>,
  dirty: bool,
}

fn valid_intervals(order: &[Shot]) -> bool {
  let mut total = 0u64;
  for (_, range) in order {
    if range.is_empty() {
      return false;
    }
    let Some(next) = total.checked_add(range.end - range.start) else {
      return false;
    };
    total = next;
  }
  !order.is_empty()
}

fn move_shot(order: &mut [Shot], from: usize, to: usize) -> usize {
  if from < to {
    order[from..=to].rotate_left(1);
  } else {
    order[to..=from].rotate_right(1);
  }
  to
}

fn remove_shot(order: &mut Vec<Shot>, row: usize) -> usize {
  order.remove(row);
  row.min(order.len() - 1)
}

impl Edit {
  fn undo(&self, order: &mut Vec<Shot>) -> Focus {
    match self {
      Self::Effects(_) | Self::Music => Focus::Playhead,
      Self::Inputs(changes) => {
        for change in changes {
          order[change.row] = change.before.clone();
        }
        Focus::Inputs
      }
      Self::Move { from, to } => Focus::Row(move_shot(order, *to, *from)),
      Self::Insert { row, .. } => Focus::Row(remove_shot(order, *row)),
      Self::Remove { shot, row } => {
        order.insert(*row, shot.clone());
        Focus::Row(*row)
      }
      Self::Trim(changes) => {
        for change in changes {
          order[change.row].1 = change.before.clone();
        }
        Focus::Playhead
      }
    }
  }

  fn redo(&self, order: &mut Vec<Shot>) -> Focus {
    match self {
      Self::Effects(_) | Self::Music => Focus::Playhead,
      Self::Inputs(changes) => {
        for change in changes {
          order[change.row] = change.after.clone();
        }
        Focus::Inputs
      }
      Self::Move { from, to } => Focus::Row(move_shot(order, *from, *to)),
      Self::Insert { shot, row } => {
        order.insert(*row, shot.clone());
        Focus::Row(*row)
      }
      Self::Remove { row, .. } => Focus::Row(remove_shot(order, *row)),
      Self::Trim(changes) => {
        for change in changes {
          order[change.row].1 = change.after.clone();
        }
        Focus::Playhead
      }
    }
  }
}

impl History {
  pub fn initialize(&mut self, recipe: &crate::effects::Recipe) {
    if self.effects.is_empty() {
      let baseline = std::sync::Arc::new(recipe.clone());
      self.saved_effects = Some(baseline.clone());
      self.effects.push(baseline);
    }
  }
  pub fn patch(&mut self, shots: &[Shot]) -> bool {
    if !self.begin(shots) {
      return false;
    }
    self.record(Edit::Effects(Vec::new()));
    true
  }

  pub fn music(
    &mut self,
    shots: &[Shot],
    before: Option<MusicSettings>,
    after: Option<MusicSettings>,
  ) {
    if before != after && self.begin(shots) {
      self.record(Edit::Music);
      self.link_music(before, after);
    }
  }

  pub fn link_music(&mut self, before: Option<MusicSettings>, after: Option<MusicSettings>) {
    debug_assert_eq!(self.cursor, self.edits.len());
    let step = self.edits.last_mut().expect("a newly recorded edit");
    step.music = Some(Box::new(MusicChange { before, after }));
  }

  pub fn replay(&self, redo: bool) -> Option<Replay> {
    let step = if redo {
      self.cursor
    } else {
      self.cursor.checked_sub(1)?
    };
    let entry = self.edits.get(step)?;
    let Some(change) = &entry.music else {
      return Some(Replay::Picture);
    };
    let settings = if redo { &change.after } else { &change.before }.clone();
    Some(if matches!(entry.edit, Edit::Music) {
      Replay::Music(settings)
    } else {
      Replay::Both(settings)
    })
  }

  pub fn store_effects(&mut self, recipe: crate::effects::Recipe) {
    if self.cursor > 0
      && let Edit::Effects(lines) = &mut self.edits[self.cursor - 1].edit
    {
      *lines = describe_effects(&self.effects[self.cursor - 1], &recipe);
    }
    if recipe != *self.effects[self.cursor] {
      self.effects[self.cursor] = std::sync::Arc::new(recipe);
    }
  }
  pub fn effects(&self) -> &crate::effects::Recipe {
    &self.effects[self.cursor]
  }

  pub fn apply(&mut self, order: &mut [Shot], from: usize, to: usize) -> bool {
    if from == to || from >= order.len() || to >= order.len() || !self.begin(order) {
      return false;
    }
    move_shot(order, from, to);
    self.record(Edit::Move { from, to });
    true
  }

  pub fn insert(&mut self, order: &mut Vec<Shot>, row: usize, shot: Shot) -> Option<usize> {
    if row > order.len()
      || shot.1.is_empty()
      || order.iter().any(|(key, _)| *key == shot.0)
      || !self.begin(order)
    {
      return None;
    }
    self.record(Edit::Insert {
      shot: shot.clone(),
      row,
    });
    order.insert(row, shot);
    Some(row)
  }

  pub fn remove(&mut self, order: &mut Vec<Shot>, row: usize) -> Option<usize> {
    let shot = order.get(row)?;
    if order.len() == 1 || !self.begin(order) {
      return None;
    }
    self.record(Edit::Remove {
      shot: shot.clone(),
      row,
    });
    Some(remove_shot(order, row))
  }

  // Compare supplies the complete layouts on either side of a single edit.
  // Validate all rows before touching the saved baseline or the redo branch.
  pub(super) fn replace_inputs(&mut self, before: &[Shot], changes: Vec<Replacement>) -> bool {
    if changes.is_empty() || !self.begin(before) {
      return false;
    }
    self.record(Edit::Inputs(changes));
    true
  }

  pub fn trim(&mut self, before: &[Shot], after: &[Shot]) -> bool {
    if before.len() != after.len() || !valid_intervals(after) {
      return false;
    }
    let mut changes = Vec::new();
    for (row, ((index, old), (next, new))) in before.iter().zip(after).enumerate() {
      if index != next {
        return false;
      }
      if old != new {
        changes.push(Trim {
          row,
          before: old.clone(),
          after: new.clone(),
        });
      }
    }
    if changes.is_empty() || !self.begin(before) {
      return false;
    }
    self.record(Edit::Trim(changes));
    true
  }

  pub fn undo(&mut self, order: &mut Vec<Shot>) -> Option<Focus> {
    let index = self.cursor.checked_sub(1)?;
    if *order != self.current {
      return None;
    }
    let edit = &self.edits[index].edit;
    let focus = edit.undo(order);
    edit.undo(&mut self.current);
    self.cursor = index;
    self.dirty = self.current != self.saved;
    Some(focus)
  }

  pub fn redo(&mut self, order: &mut Vec<Shot>) -> Option<Focus> {
    let edit = &self.edits.get(self.cursor)?.edit;
    if *order != self.current {
      return None;
    }
    let focus = edit.redo(order);
    edit.redo(&mut self.current);
    self.cursor += 1;
    self.dirty = self.current != self.saved;
    Some(focus)
  }

  pub fn changes(&self) -> impl Iterator<Item = (bool, Vec<String>)> + '_ {
    self.edits.iter().enumerate().rev().map(|(i, step)| {
      let mut lines = match &step.edit {
        Edit::Effects(lines) => lines.clone(),
        Edit::Music => Vec::new(),
        Edit::Move { from, to } => vec![format!("Move shot   {:02} → {:02}", from + 1, to + 1)],
        Edit::Insert { row, shot } => vec![format!(
          "Inserted shot {:02}   ·   {:.2}s",
          row + 1,
          (shot.1.end - shot.1.start) as f64 / 1000.
        )],
        Edit::Remove { row, shot } => vec![format!(
          "Removed shot {:02}   ·   {:.2}s",
          row + 1,
          (shot.1.end - shot.1.start) as f64 / 1000.
        )],
        Edit::Inputs(changes) => changes.iter().map(|c| c.description.clone()).collect(),
        Edit::Trim(trims) => trims
          .iter()
          .map(|trim| {
            let interval =
              |r: &Range<u64>| format!("{:.3}–{:.3}", r.start as f64 / 1000., r.end as f64 / 1000.);
            format!(
              "Trim {:02}   {} → {}s",
              trim.row + 1,
              interval(&trim.before),
              interval(&trim.after)
            )
          })
          .collect(),
      };
      if matches!(step.edit, Edit::Trim(_) | Edit::Inputs(_))
        && let Some([before, after]) = self.effects.get(i..=i + 1)
        && before != after
      {
        lines.extend(describe_effects(before, after));
      }
      if let Some(music) = &step.music {
        lines.extend(describe_music(music.before.as_ref(), music.after.as_ref()));
      }
      (i < self.cursor, lines)
    })
  }

  pub fn can_undo(&self) -> bool {
    self.cursor > 0
  }

  pub fn can_redo(&self) -> bool {
    self.cursor < self.edits.len()
  }

  pub fn mark_saved(&mut self) {
    self.saved_effects = self.effects.get(self.cursor).cloned();
    self.saved.clone_from(&self.current);
    self.dirty = false;
  }

  pub fn dirty(&self) -> bool {
    self.dirty || self.effects.get(self.cursor) != self.saved_effects.as_ref()
  }

  fn begin(&mut self, order: &[Shot]) -> bool {
    if !self.current.is_empty() {
      return order == self.current;
    }
    let mut seen = HashSet::with_capacity(order.len());
    if !valid_intervals(order) || !order.iter().all(|(index, _)| seen.insert(*index)) {
      return false;
    }
    self.saved.extend_from_slice(order);
    self.current.extend_from_slice(order);
    true
  }

  fn record(&mut self, edit: Edit) {
    self.edits.truncate(self.cursor);
    self.effects.truncate(self.cursor + 1);
    if let Some(prev) = self.effects.last().cloned() {
      self.effects.push(prev)
    }
    edit.redo(&mut self.current);
    self.edits.push(Step { edit, music: None });
    self.cursor += 1;
    self.dirty = self.current != self.saved;
  }
}

pub(in crate::review) fn describe_music(
  before: Option<&MusicSettings>,
  after: Option<&MusicSettings>,
) -> Vec<String> {
  let (from, to) = match (before, after) {
    (_, None) => return vec!["A2   Removed music".into()],
    (None, Some(_)) => return vec!["A2   Added music".into()],
    (Some(a), Some(b)) => (a, b),
  };
  let mut lines = Vec::new();
  if from.path != to.path {
    lines.push("A2   Replaced music".into());
  }
  let start = |m: &MusicSettings| offset_label(m.start_ms.saturating_add_unsigned(m.clip.in_ms));
  if from.start_ms != to.start_ms && start(from) != start(to) {
    lines.push(format!("A2   {} → {}", start(from), start(to)));
  }
  if from.level != to.level {
    lines.push(format!("A2 level   {}% → {}%", from.level, to.level));
  }
  if from.volume_keys != to.volume_keys {
    let a = from.volume_keys.keys();
    let b = to.volume_keys.keys();
    lines.push(if a.len() != b.len() {
      format!("A2 volume keys   {} → {}", a.len(), b.len())
    } else {
      let mut changed = a.iter().zip(b).filter(|(old, new)| old != new);
      match (changed.next(), changed.next()) {
        (Some((old, new)), None) if old.source_ms == new.source_ms => {
          format!("A2 gain   {}% → {}%", old.gain_percent, new.gain_percent)
        }
        (Some((_, new)), None) => format!(
          "A2 key   {} · {}%",
          crate::library::format_time(new.source_ms),
          new.gain_percent
        ),
        _ => "A2 volume curve".to_owned(),
      }
    });
  }
  for (edge, before, after) in [
    ("In", Some(from.clip.in_ms), Some(to.clip.in_ms)),
    ("Out", from.clip.out_ms, to.clip.out_ms),
  ] {
    if before != after {
      let time = |ms: Option<u64>| ms.map_or_else(|| "end".to_owned(), crate::library::format_time);
      lines.push(format!("A2 {edge}   {} → {}", time(before), time(after)));
    }
  }
  for (name, before, after) in [
    ("Fade in", from.clip.fade_in_ms, to.clip.fade_in_ms),
    ("Fade out", from.clip.fade_out_ms, to.clip.fade_out_ms),
  ] {
    if before != after {
      lines.push(format!("A2 {name}   {before} → {after} ms"));
    }
  }
  describe_fade_curves(
    &mut lines,
    "A2",
    [
      from.clip.fade_in_midpoint_pct,
      from.clip.fade_out_midpoint_pct,
    ],
    [to.clip.fade_in_midpoint_pct, to.clip.fade_out_midpoint_pct],
  );
  if from.enabled != to.enabled {
    lines.push(
      if to.enabled {
        "A2   Enabled"
      } else {
        "A2   Muted"
      }
      .into(),
    );
  }
  if from.solo != to.solo {
    lines.push(
      if to.solo {
        "A2   Solo on"
      } else {
        "A2   Solo off"
      }
      .into(),
    );
  }
  lines
}

// Build the text once per command. Keep all fields in a multi-shot patch
// grouped under the same undo step and avoid copying camera paths on repaint.
fn describe_effects(
  before: &crate::effects::Recipe,
  after: &crate::effects::Recipe,
) -> Vec<String> {
  let mut groups = Descriptions::default();
  groups.add_effects(before, after, |_| true);
  let mut lines = groups.lines();
  if lines.is_empty() {
    lines.push("Updated shot settings".into());
  }
  lines
}

impl Descriptions {
  pub(in crate::review) fn add_effects(
    &mut self,
    before: &crate::effects::Recipe,
    after: &crate::effects::Recipe,
    keep_shot: impl Fn(&str) -> bool,
  ) {
    scene::describe(before.scene.as_deref(), after.scene.as_deref(), self);
    let empty = crate::effects::ShotEffects::default();
    for id in before
      .shots
      .keys()
      .chain(after.shots.keys())
      .collect::<std::collections::BTreeSet<_>>()
    {
      let a = before.shots.get(id).unwrap_or(&empty);
      let b = after.shots.get(id).unwrap_or(&empty);
      if a == b || !keep_shot(id) {
        continue;
      }
      let lines = self.group(Subject::Shot { id: id.clone() });
      if a.audio.gain_db != b.audio.gain_db {
        lines.push(format!(
          "{id} A1 gain   {} → {}",
          super::super::clip_gain::db(a.audio.gain_db),
          super::super::clip_gain::db(b.audio.gain_db)
        ));
      }
      if a.audio.balance != b.audio.balance {
        lines.push(format!(
          "{id} A1 balance   {:+} → {:+}",
          a.audio.balance, b.audio.balance
        ));
      }
      if a.video.opacity_pct != b.video.opacity_pct {
        lines.push(format!(
          "{id} V1 opacity   {}% → {}%",
          a.video.opacity_pct, b.video.opacity_pct
        ));
      }
      for (track, edge, from, to) in [
        ("V1", "in", a.video.fade_in_ms, b.video.fade_in_ms),
        ("V1", "out", a.video.fade_out_ms, b.video.fade_out_ms),
        ("A1", "in", a.audio.fade_in_ms, b.audio.fade_in_ms),
        ("A1", "out", a.audio.fade_out_ms, b.audio.fade_out_ms),
      ] {
        if from != to {
          lines.push(format!("{id} {track} fade {edge}   {from} ms → {to} ms"));
        }
      }
      describe_fade_curves(
        lines,
        &format!("{id} A1"),
        [a.audio.fade_in_midpoint_pct, a.audio.fade_out_midpoint_pct],
        [b.audio.fade_in_midpoint_pct, b.audio.fade_out_midpoint_pct],
      );
      if a.audio.muted != b.audio.muted {
        let change = if b.audio.muted { "Muted" } else { "Unmuted" };
        lines.push(format!("{id} A1   {change}"));
      }
      if a.camera != b.camera {
        let state = |p: &Option<crate::effects::CameraPath>| {
          p.as_ref().map_or("Full frame".into(), |p| {
            format!("{} keys", p.keyframes.len())
          })
        };
        lines.push(describe_keys(
          id,
          "Camera",
          state(&a.camera),
          state(&b.camera),
        ));
      }
      if a.speed != b.speed {
        let speed =
          |s: &crate::timing::Speed| format!("{:.2}× · {} keys", s.rate, s.keyframes.len());
        lines.push(describe_keys(id, "Speed", speed(&a.speed), speed(&b.speed)));
      }
      if a.grade_keys != b.grade_keys {
        lines.push(describe_keys(
          id,
          "Grade keys",
          a.grade_keys.len().to_string(),
          b.grade_keys.len().to_string(),
        ));
      }
      describe_fields(lines, id, &a.color, &b.color);
      describe_fields(lines, id, &a.filters, &b.filters);
      describe_fields(lines, &format!("{id} bypass"), &a.bypass, &b.bypass);
    }
    let lines = self.group(Subject::Mixer);
    for (name, a, b) in [
      ("A1 track", before.mixer.a1, after.mixer.a1),
      ("Main", before.mixer.main, after.mixer.main),
    ] {
      if a.gain_db != b.gain_db {
        lines.push(format!(
          "{name} gain   {:+.1} dB → {:+.1} dB",
          a.gain_db, b.gain_db
        ));
      }
      if a.muted != b.muted {
        let change = if b.muted { "Muted" } else { "Unmuted" };
        lines.push(format!("{name}   {change}"));
      }
    }
    if before.look != after.look {
      let lines = self.group(Subject::Look);
      describe_fields(lines, "Look", &before.look.color, &after.look.color);
      describe_fields(lines, "Look", &before.look.filters, &after.look.filters);
      if before.look.bypass != after.look.bypass {
        lines.push(format!(
          "Look bypass   {} → {}",
          before.look.bypass, after.look.bypass
        ));
      }
      if before.look.grade_keys != after.look.grade_keys {
        lines.push(describe_keys(
          "Look",
          "Grade keys",
          before.look.grade_keys.len().to_string(),
          after.look.grade_keys.len().to_string(),
        ));
      }
    }
    if before.transitions != after.transitions {
      let joins = |r: &crate::effects::Recipe| {
        r.transitions
          .iter()
          .map(|j| {
            ((j.from.clone(), j.to.clone()), {
              let mut label = format!("{:?} {}ms", j.kind, j.duration_ms);
              if !j.alignment.is_overlap() {
                label.push_str(&format!(" · {}", j.alignment.label()));
              }
              if !j.curve.is_linear() {
                label.push_str(&format!(" · {}", j.curve.description()));
              }
              label
            })
          })
          .collect::<std::collections::BTreeMap<_, _>>()
      };
      let (a, b) = (joins(before), joins(after));
      for pair in a
        .keys()
        .chain(b.keys())
        .collect::<std::collections::BTreeSet<_>>()
      {
        if a.get(pair) != b.get(pair) {
          let lines = self.group(Subject::Transition {
            from: pair.0.clone(),
            to: pair.1.clone(),
          });
          let desc = |entry: Option<&String>| entry.cloned().unwrap_or_else(|| "Cut".into());
          lines.push(format!(
            "{} / {}   {} → {}",
            pair.0,
            pair.1,
            desc(a.get(pair)),
            desc(b.get(pair))
          ));
        }
      }
    }
  }
}

fn describe_keys(id: &str, field: &str, before: String, after: String) -> String {
  if before == after {
    format!("{id}   {field}   ·   adjusted {after}")
  } else {
    format!("{id}   {field}   {before} → {after}")
  }
}

fn describe_fields<T: serde::Serialize + PartialEq>(
  lines: &mut Vec<String>,
  label: &str,
  before: &T,
  after: &T,
) {
  if before == after {
    return;
  }
  let (a, b) = (serde_json::json!(before), serde_json::json!(after));
  if let Some(fields) = b.as_object() {
    for (name, y) in fields {
      let x = &a[name];
      if x != y {
        let show = |v: &serde_json::Value| match v {
          serde_json::Value::Null => "None".into(),
          serde_json::Value::String(s) => s.clone(),
          serde_json::Value::Number(n) => format!("{:.3}", n.as_f64().unwrap_or_default()),
          _ => v.to_string(),
        };
        lines.push(format!(
          "{label}   {}   {} → {}",
          name.replace('_', " "),
          show(x),
          show(y)
        ));
      }
    }
  }
}

#[cfg(test)]
mod tests {
  use super::{Focus::*, *};

  fn shots<const N: usize>(indices: [usize; N]) -> Vec<Shot> {
    indices
      .into_iter()
      .map(|index| {
        let start = index as u64 * 100;
        (index, start..start + 90)
      })
      .collect()
  }

  #[test]
  fn history_groups_changes_and_tracks_the_redo_branch() {
    let mut history = History::default();
    let mut order = shots([0, 1]);
    let mut recipe = crate::effects::Recipe::default();
    history.initialize(&recipe);
    assert!(history.patch(&order));
    let shot = recipe.shots.entry("turn".into()).or_default();
    shot.color.exposure = 0.18;
    shot.filters.grain = 0.04;
    history.store_effects(recipe);
    let entries = history.changes().collect::<Vec<_>>();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].1.len(), 2);
    assert!(entries[0].1[0].contains("0.000 → 0.180"));
    assert!(entries[0].0);
    history.undo(&mut order).unwrap();
    assert!(!history.changes().next().unwrap().0);
    history.apply(&mut order, 0, 1);
    assert_eq!(history.changes().count(), 1);
    assert!(history.changes().next().unwrap().1[0].starts_with("Move"));
    assert!(!history.can_redo());
  }

  #[test]
  fn moves_preserve_neighbors_and_focus_the_moved_shot() {
    let mut history = History::default();
    let mut order = shots([8, 2, 13, 5]);
    assert!(!history.dirty());
    assert!(history.apply(&mut order, 0, 3));
    assert_eq!(order, shots([2, 13, 5, 8]));
    assert!(history.apply(&mut order, 2, 0));
    assert_eq!(order, shots([5, 2, 13, 8]));
    assert_eq!(history.undo(&mut order), Some(Row(2)));
    assert_eq!(history.undo(&mut order), Some(Row(0)));
    assert_eq!(order, shots([8, 2, 13, 5]));
    assert!(!history.dirty());
    assert_eq!(history.redo(&mut order), Some(Row(3)));
    assert_eq!(history.redo(&mut order), Some(Row(0)));
    assert_eq!(order, shots([5, 2, 13, 8]));
  }

  #[test]
  fn saving_keeps_undo_and_redo_and_manual_restoration_is_clean() {
    let mut history = History::default();
    let mut order = shots([4, 6, 9]);
    assert!(history.apply(&mut order, 0, 2));
    assert!(history.apply(&mut order, 0, 1));
    assert_eq!(history.undo(&mut order), Some(Row(0)));
    history.mark_saved();
    assert!(history.can_undo() && history.can_redo());
    assert!(!history.dirty());
    assert_eq!(history.redo(&mut order), Some(Row(1)));
    assert!(history.dirty());
    assert_eq!(history.undo(&mut order), Some(Row(0)));
    assert!(!history.dirty());
    assert_eq!(history.undo(&mut order), Some(Row(0)));
    assert!(history.dirty());
    assert!(history.apply(&mut order, 1, 0));
    assert!(!history.can_redo());
    assert!(history.dirty());
    assert!(history.apply(&mut order, 2, 1));
    assert_eq!(order, shots([6, 9, 4]));
    assert!(!history.dirty());
  }

  #[test]
  fn invalid_moves_leave_the_order_and_history_untouched() {
    let mut history = History::default();
    let mut order = shots([42, 17, 3]);
    assert!(!history.apply(&mut [], 0, 1));
    assert_eq!(history.undo(&mut order), None);
    assert!(history.apply(&mut order, 0, 1));
    assert_eq!(history.redo(&mut order), None);
    assert_eq!(history.undo(&mut shots([17, 42])), None);
    assert_eq!(history.undo(&mut shots([17, 3, 42])), None);
    assert_eq!(history.undo(&mut order), Some(Row(0)));
    for (from, to) in [(1, 1), (3, 0), (0, usize::MAX)] {
      assert!(!history.apply(&mut order, from, to));
    }
    assert_eq!(order, shots([42, 17, 3]));
    assert!(!history.can_undo() && history.can_redo());
    assert!(!history.dirty());
    assert_eq!(history.redo(&mut order), Some(Row(1)));
  }

  #[test]
  fn removal_focus_follows_the_neighbor_and_restores_the_original_row() {
    let mut history = History::default();
    let mut order = shots([7, 4, 12]);
    assert_eq!(history.remove(&mut order, 1), Some(1));
    assert_eq!(order, shots([7, 12]));
    assert!(history.dirty());
    assert_eq!(history.remove(&mut order, 1), Some(0));
    assert_eq!(history.remove(&mut order, 0), None);
    assert_eq!(order, shots([7]));
    assert_eq!(history.undo(&mut order), Some(Row(1)));
    assert_eq!(order, shots([7, 12]));
    assert_eq!(history.undo(&mut order), Some(Row(1)));
    assert_eq!(order, shots([7, 4, 12]));
    assert!(!history.dirty());
    assert_eq!(history.redo(&mut order), Some(Row(1)));
    assert_eq!(history.redo(&mut order), Some(Row(0)));
    assert_eq!(order, shots([7]));
  }

  #[test]
  fn moving_after_removal_branches_from_the_saved_shorter_order() {
    let mut history = History::default();
    let mut order = shots([6, 2, 9]);
    assert_eq!(history.remove(&mut order, 0), Some(0));
    history.mark_saved();
    assert_eq!(history.undo(&mut order), Some(Row(0)));
    assert!(history.dirty());
    assert_eq!(history.redo(&mut order), Some(Row(0)));
    assert!(!history.dirty());
    assert!(history.apply(&mut order, 1, 0));
    assert_eq!(history.undo(&mut order), Some(Row(1)));
    assert!(!history.dirty());
    assert_eq!(history.remove(&mut order, 0), Some(0));
    assert!(!history.can_redo());
    assert_eq!(order, shots([9]));
    assert_eq!(history.undo(&mut order), Some(Row(0)));
    assert_eq!(order, shots([2, 9]));
    assert!(!history.dirty());
  }

  #[test]
  fn stale_orders_cannot_restore_or_remove_the_wrong_shot() {
    let mut history = History::default();
    let mut order = shots([5, 3, 8]);
    assert_eq!(history.remove(&mut vec![], 0), None);
    assert_eq!(history.remove(&mut order, usize::MAX), None);
    assert_eq!(history.remove(&mut order, 1), Some(1));
    let mut stale = shots([8, 5]);
    assert_eq!(history.undo(&mut stale), None);
    assert_eq!(history.remove(&mut stale, 0), None);
    assert!(!history.apply(&mut stale, 0, 1));
    assert_eq!(stale, shots([8, 5]));
    assert_eq!(history.undo(&mut order), Some(Row(1)));
    let mut stale = shots([8, 3, 5]);
    assert_eq!(history.redo(&mut stale), None);
    assert_eq!(stale, shots([8, 3, 5]));
    assert_eq!(history.redo(&mut order), Some(Row(1)));
    assert_eq!(order, shots([5, 8]));
  }

  #[test]
  fn trimming_two_edges_is_one_step_across_moves_and_removals() {
    let mut history = History::default();
    let before = shots([4, 1, 9]);
    let after = vec![(4, 400..465), (1, 125..190), (9, 900..990)];
    assert!(history.trim(&before, &after));
    assert!(
      matches!(history.edits.as_slice(), [Step {edit: Edit::Trim(changes), ..}] if changes.len() == 2)
    );
    let mut order = after.clone();
    assert!(history.apply(&mut order, 0, 2));
    assert_eq!(history.remove(&mut order, 2), Some(1));
    assert_eq!(order, [(1, 125..190), (9, 900..990)]);
    assert_eq!(history.undo(&mut order), Some(Row(2)));
    assert_eq!(order[2], (4, 400..465));
    assert_eq!(history.undo(&mut order), Some(Row(0)));
    assert_eq!(order, after);
    assert_eq!(history.undo(&mut order), Some(Playhead));
    assert_eq!(order, before);
    assert!(!history.can_undo() && !history.dirty());
    assert_eq!(history.redo(&mut order), Some(Playhead));
    assert_eq!(order, after);
    assert_eq!(history.redo(&mut order), Some(Row(2)));
    assert_eq!(history.redo(&mut order), Some(Row(1)));
    assert_eq!(order, [(1, 125..190), (9, 900..990)]);
  }

  #[test]
  fn exact_saved_bounds_are_clean_even_after_a_different_series_of_trims() {
    let mut history = History::default();
    let before = shots([2, 1]);
    let saved = vec![(2, 200..270), (1, 120..190)];
    assert!(history.trim(&before, &saved));
    assert!(history.dirty());
    history.mark_saved();
    let mut order = saved.clone();
    assert_eq!(history.undo(&mut order), Some(Playhead));
    assert!(history.dirty());
    assert_eq!(history.redo(&mut order), Some(Playhead));
    assert!(!history.dirty());
    assert_eq!(history.undo(&mut order), Some(Playhead));
    let mut partial = saved.clone();
    partial[1].1 = 119..189;
    assert!(history.trim(&order, &partial));
    assert!(!history.can_redo());
    assert!(history.dirty());
    assert!(history.trim(&partial, &saved));
    assert!(!history.dirty());
  }

  #[test]
  fn invalid_and_unchanged_trims_preserve_the_baseline_and_redo() {
    let mut history = History::default();
    let mut order = shots([1, 2]);
    let after = vec![(1, 100..175), (2, 210..290)];
    assert!(!history.trim(&[], &[]));
    assert!(!history.trim(&[(3, 1..1)], &[(3, 0..2)]));
    assert!(!history.trim(&[(3, 0..1), (3, 2..3)], &[(3, 0..2), (3, 2..3)]));
    assert!(!history.can_undo() && !history.dirty());
    assert!(history.trim(&order, &after));
    order.clone_from(&after);
    assert_eq!(history.undo(&mut order), Some(Playhead));
    for invalid in [
      order.clone(),
      shots([1]),
      shots([2, 1]),
      shots([1, 3]),
      vec![(1, 100..175), (2, 220..220)],
      vec![
        (1, 100..175),
        (
          2,
          Range {
            start: 221,
            end: 220,
          },
        ),
      ],
      vec![(1, 100..175), (2, 0..u64::MAX)],
    ] {
      assert!(!history.trim(&order, &invalid));
    }
    assert!(!history.can_undo() && !history.dirty());
    assert_eq!(history.redo(&mut order), Some(Playhead));
    assert_eq!(order, after);
  }

  #[test]
  fn stale_bounds_in_one_row_block_the_whole_edit_even_on_an_untouched_row() {
    let mut history = History::default();
    let before = shots([4, 1, 9]);
    let mut order = vec![(4, 400..465), (1, 125..190), (9, 900..990)];
    assert!(history.trim(&before, &order));
    for row in [1, 2] {
      let mut stale = order.clone();
      stale[row].1.end -= 1;
      let unchanged = stale.clone();
      assert_eq!(history.undo(&mut stale), None);
      assert_eq!(history.remove(&mut stale, 0), None);
      assert!(!history.apply(&mut stale, 0, 1));
      assert!(!history.trim(&stale, &before));
      assert_eq!(stale, unchanged);
    }
    assert!(history.dirty());
    assert_eq!(history.undo(&mut order), Some(Playhead));
    assert_eq!(order, before);
    let mut stale = order.clone();
    stale[2].1.start += 1;
    let unchanged = stale.clone();
    assert_eq!(history.redo(&mut stale), None);
    assert_eq!(stale, unchanged);
    assert!(!history.dirty());
    assert_eq!(history.redo(&mut order), Some(Playhead));
  }
}
