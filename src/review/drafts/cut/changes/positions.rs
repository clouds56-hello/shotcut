//! A jump is a representative point on one side of an edit. The same shot
//! can have a different output time on each side, even with identical media.
use super::*;

pub(super) struct Index<'a> {
  time: crate::timing::Timeline,
  rows: HashMap<&'a str, usize>,
  placements: HashMap<&'a str, std::ops::Range<u64>>,
  tracks: HashMap<&'a str, u64>,
  music: Option<u64>,
}

impl<'a> Index<'a> {
  pub(super) fn new(edit: &'a Edit) -> Result<Self> {
    let time = edit.timing().map_err(anyhow::Error::msg)?;
    let rows = edit
      .retained_shots()
      .enumerate()
      .map(|(i, (_, id, _))| (id, i))
      .collect();
    let mut placements = HashMap::new();
    let mut tracks = HashMap::new();
    if let Some(stage) = &edit.effects.scene {
      for track in &stage.tracks {
        for p in &track.placements {
          let end = p.end_ms.min(time.duration_ms());
          if p.start_ms < end {
            let mid = p.start_ms.midpoint(end);
            placements.insert(p.id.as_str(), p.start_ms..end);
            tracks.entry(track.id.as_str()).or_insert(mid);
          }
        }
      }
    }
    let music = edit.music.as_ref().and_then(|m| {
      let at = m.start_ms.saturating_add_unsigned(m.clip.in_ms).max(0) as u64;
      (at < time.duration_ms()).then_some(at)
    });
    Ok(Self {
      time,
      rows,
      placements,
      tracks,
      music,
    })
  }

  pub(super) fn has_shot(&self, id: &str) -> bool {
    self.rows.contains_key(id)
  }

  pub(super) fn at(&self, subject: &Subject, key: Option<&tape::KeyChange>) -> Option<u64> {
    if let Some(key) = key {
      let span = match subject {
        Subject::Camera | Subject::Primary => 0..self.time.duration_ms(),
        Subject::Placement { id } => self.placements.get(id.as_str())?.clone(),
        _ => return None,
      };
      let ms = span.start.checked_add(key.local_ms)?;
      // Only the exact endpoint controls the last visible millisecond.
      // Don't imply that a later, off-cut key has a frame on this side.
      return (!span.is_empty() && ms <= span.end).then(|| ms.min(span.end - 1));
    }
    match subject {
      Subject::Shot { id } => {
        let span = self.time.dominant_range(*self.rows.get(id.as_str())?);
        (!span.is_empty()).then(|| span.start.midpoint(span.end))
      }
      Subject::Transition { from, to } => {
        let i = *self.rows.get(from.as_str())?;
        if *self.rows.get(to.as_str())? != i + 1 {
          return None;
        }
        Some(if self.time.outgoing(i).duration_ms > 0 {
          self.time.transition_midpoint(i)
        } else {
          self.time.join_ms(i + 1)
        })
      }
      Subject::Track { id } => self.tracks.get(id.as_str()).copied(),
      Subject::Placement { id } => self
        .placements
        .get(id.as_str())
        .map(|span| span.start.midpoint(span.end)),
      Subject::Music => self.music,
      _ => None,
    }
  }
}
