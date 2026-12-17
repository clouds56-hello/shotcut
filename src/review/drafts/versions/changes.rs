//! Compare the pictures in the viewer. Reading the current document here
//! would silently substitute a newer head after a background edit.
mod view;
use super::*;
use crate::review::tape::Subject;
use cut::changes::{Group, describe, summary};
use serde_json::{Value, json};
use std::collections::HashMap;

#[derive(Clone, Copy, serde::Serialize)]
struct Jump {
  side: Side,
  index: usize,
  tape_ms: u64,
}

pub(super) struct Changes {
  id: String,
  summary: String,
  lines: Vec<String>,
  groups: Vec<Group>,
  by_subject: HashMap<Subject, usize>,
  by_time: HashMap<(Side, u64), Vec<usize>>,
  order: Vec<usize>,
  jumps: Vec<Jump>,
}

impl Changes {
  // Build once on the same worker that reads the pair. Placement and shot
  // names only identify occurrences within their own sequence.
  pub(super) fn between(
    edits: &[Edit; 2],
    pair: &Pair,
    edits_key: &str,
  ) -> Result<Option<Self>, String> {
    let [a, b] = edits;
    if a.sequence_id != b.sequence_id || a.sequence_id.is_none() {
      return Ok(None);
    }
    let (lines, groups) = describe(a, b).map_err(|e| e.to_string())?;
    let mut by_subject = HashMap::new();
    let mut by_time: HashMap<_, Vec<_>> = HashMap::new();
    for (i, g) in groups.iter().enumerate() {
      if g.key.is_some() {
        // Keys belong to specific instants, even if other controls on
        // the same surface changed throughout the placement.
        for side in [Side::A, Side::B] {
          if let Some(at) = position(g, side) {
            by_time.entry((side, at)).or_default().push(i)
          }
        }
      } else {
        by_subject.insert(g.subject.clone(), i);
      }
    }
    // Keep the API's group indices stable. The visual list follows B's
    // clock and uses A's clock for removals. Sequence-wide changes last.
    let mut order: Vec<_> = (0..groups.len()).collect();
    order.sort_by_key(|&i| {
      let g = &groups[i];
      let time = g.after_ms.or(g.before_ms);
      (
        time.is_none() || g.subject == Subject::Music,
        time,
        g.after_ms.is_none(),
        g.key.is_none(),
      )
    });
    let mut jumps: Vec<_> = order
      .iter()
      .filter_map(|&index| {
        let g = &groups[index];
        Some(Jump {
          side: if g.after_ms.is_some() {
            Side::B
          } else {
            Side::A
          },
          index,
          tape_ms: g.after_ms.or(g.before_ms)?,
        })
      })
      .collect();
    jumps.sort_by_key(|j| j.tape_ms);
    jumps.dedup_by_key(|j| j.tape_ms);
    Ok(Some(Self {
      id: control::fingerprint(&(pair, edits_key)),
      summary: summary(&groups, &lines),
      lines,
      groups,
      by_subject,
      by_time,
      order,
      jumps,
    }))
  }

  // A direct jump to a removal can land on a source frame that also
  // survives elsewhere in B. Keep stepping relative to that removal.
  fn neighbors(&self, session: &Session, frame: Frame) -> (Option<Jump>, Option<Jump>) {
    let anchor = if session.active == Side::A
      && self
        .jumps
        .binary_search_by_key(&frame.time, |j| j.tape_ms)
        .is_ok_and(|i| self.jumps[i].side == Side::A)
    {
      frame.time
    } else {
      session
        .picture(frame, Side::B)
        .map_or(frame.time, |b| b.time)
    };
    let previous = self.jumps.partition_point(|j| j.tape_ms < anchor);
    let next = self.jumps.partition_point(|j| j.tape_ms <= anchor);
    (
      previous.checked_sub(1).map(|i| self.jumps[i]),
      self.jumps.get(next).copied(),
    )
  }

  // Report membership at the two independent output clocks, not a claim
  // about which pixels survived masking. In particular include hidden tracks.
  fn here(
    &self,
    review: &Review,
    session: &Session,
    side: Side,
    frame: Frame,
  ) -> Option<Vec<usize>> {
    let mapped = session.picture(frame, side).ok()?;
    let tape = session.tape(&review.tape, side);
    let timing = tape.timing();
    let duration = timing.duration_ms();
    let time = mapped.time.min(duration.checked_sub(1)?);
    let sample = timing.sample(time as f64);
    let mut found = self.by_time.get(&(side, time)).cloned().unwrap_or_default();
    if self.groups.is_empty() {
      return Some(found);
    }
    let mut consider = |key: Subject| {
      if let Some(&i) = self.by_subject.get(&key) {
        found.push(i)
      }
    };
    if let Some(stage) = &tape.recipe.scene {
      for track in stage.tracks.iter().rev() {
        if let Some(p) = track.at(time) {
          consider(Subject::Placement { id: p.id.clone() });
          consider(Subject::Track {
            id: track.id.clone(),
          });
        }
      }
    }
    let name = |row| {
      tape
        .shot_name(&review.library.clips, tape.shot_key(row))
        .to_owned()
    };
    let first = name(sample.first.row);
    if let Some(second) = sample.second {
      let to = name(second.row);
      consider(Subject::Transition {
        from: first.clone(),
        to: to.clone(),
      });
      consider(Subject::Shot { id: to });
    }
    consider(Subject::Shot { id: first });
    for item in [
      Subject::Camera,
      Subject::Primary,
      Subject::Look,
      Subject::Mixer,
      Subject::Sequence,
    ] {
      consider(item);
    }
    let music = if side == session.active {
      &review.music
    } else {
      &session.other_music
    };
    if music
      .region(duration)
      .is_some_and(|r| (r.tape_in_ms..r.tape_out_ms).contains(&time))
    {
      consider(Subject::Music);
    }
    Some(found)
  }
}

fn position(group: &Group, side: Side) -> Option<u64> {
  match side {
    Side::A => group.before_ms,
    Side::B => group.after_ms,
  }
}

impl Review {
  pub(in crate::review::drafts) fn comparison_changes(&self) -> Result<Value, String> {
    let session = self
      .versions
      .as_ref()
      .ok_or("Open an A/B comparison first.")?;
    let changes = session
      .changes
      .as_ref()
      .ok_or("Choose two edits of the same named sequence.")?;
    let frame = self.version_frame();
    let (previous, next) = changes.neighbors(session, frame);
    let pane = |side| {
      json!({
        "revision":session.pair.revision(side,&self.drafts.book),
        "version":session.pair.number(side),
        "tape_ms": session.picture(frame,side).ok().map(|f|f.time),
        "at_playhead":changes.here(self,session,side,frame),
      })
    };
    Ok(json!({
      "comparison_id":changes.id,
      "sequence_id":self.tape.sequence_id,
      "summary":changes.summary,
      "previous":previous,
      "next":next,
      "changes":changes.lines,
      "groups":changes.groups,
      "a":pane(Side::A),
      "b":pane(Side::B),
    }))
  }

  // A removal has no B time. Move on the requested tape directly, even
  // when the current picture cannot map across to that side.
  pub(in crate::review::drafts) fn locate_change(
    &mut self,
    id: &str,
    index: usize,
    side: Side,
    same_time: bool,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    let session = self
      .versions
      .as_ref()
      .ok_or("Open an A/B comparison first.")?;
    let changes = session
      .changes
      .as_ref()
      .filter(|changes| changes.id == id)
      .ok_or("The comparison changed. Read the current changes again.")?;
    let group = changes
      .groups
      .get(index)
      .ok_or("Unknown change in this comparison.")?;
    let time = position(group, side).ok_or("This change has no time on the selected side.")?;
    if self.tape.dragging()
      || self.scrub.is_some()
      || self.dragging_wipe()
      || self.notes.composing()
    {
      return Err("Finish the current interaction before locating a change.".into());
    }
    if same_time {
      if time >= session.version(side.other()).timeline.duration() {
        return Err("The other cut ends before this change.".into());
      }
      let session = self.versions.as_mut().expect("validated pair");
      session.mode = Mode::Time;
      if session.layout == Layout::Single {
        session.layout = Layout::Split;
      }
    }
    self.select_timeline(cx);
    self.prepare_monitor_view(render::View::Program);
    self.show_version(side, time, 0., cx);
    cx.notify();
    Ok(())
  }
}
