//! A match keeps the precise shot or clip that led to this recording.
//! A later selection in Files is independent, even on the same frames.
mod view;
use super::*;
use crate::review::viewport::Viewport;
use serde::Serialize;

#[derive(Serialize)]
pub(super) struct Origin {
  pub(super) source_ms: u64,
  clip_id: String,
  retained: Range<u64>,
  #[serde(flatten)]
  target: Target,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Target {
  Clip,
  Shot {
    sequence_id: String,
    shot_id: String,
    shot: usize,
  },
  Preview {
    shot_id: String,
    shot: usize,
  },
}

impl Origin {
  pub(super) fn shot(s: &shots::FileShot) -> Self {
    let p = &s.placement;
    Self {
      source_ms: p.retained.start,
      clip_id: s.clip_id.clone(),
      retained: p.retained.clone(),
      target: Target::Shot {
        sequence_id: p.sequence_id.clone(),
        shot_id: p.shot_id.clone(),
        shot: p.shot,
      },
    }
  }

  pub(super) fn identifies(&self, s: &shots::FileShot) -> bool {
    matches!(&self.target, Target::Shot { sequence_id, shot_id, .. }
      if s.matches(sequence_id, shot_id, &self.clip_id))
  }

  fn clip(clip: &Clip, source_ms: u64) -> Self {
    Self {
      clip_id: clip.segment_id.clone(),
      retained: clip.start_ms..clip.end_ms,
      source_ms,
      target: Target::Clip,
    }
  }

  fn span_in(&self, track: Range<u64>) -> Option<Range<u64>> {
    let span = self.retained.start.max(track.start)..self.retained.end.min(track.end);
    (!span.is_empty()).then_some(span)
  }

  fn sync_shot(&mut self, shots: &[shots::FileShot]) -> bool {
    let Target::Shot {
      sequence_id,
      shot_id,
      shot,
    } = &mut self.target
    else {
      return true;
    };
    let Some(current) = shots
      .iter()
      .find(|s| s.matches(sequence_id, shot_id, &self.clip_id))
    else {
      return false;
    };
    *shot = current.placement.shot;
    self.retained = current.placement.retained.clone();
    true
  }
}

impl SourceView {
  pub(super) fn check_clip(&mut self, file: &SourceFile, clips: &[Clip]) {
    // Metadata may be reloaded while Files is parked. Resolve a saved
    // range by ID in this recording, never by a previous library index.
    self.origin.take_if(|o| {
      if !matches!(o.target, Target::Clip) {
        return false;
      }
      let Some(clip) = file
        .clips
        .iter()
        .map(|&i| &clips[i])
        .find(|c| c.segment_id == o.clip_id)
      else {
        return true;
      };
      o.retained = clip.start_ms..clip.end_ms;
      false
    });
  }

  pub(super) fn sync_shot(&mut self, shots: &[shots::FileShot]) {
    self.origin.take_if(|o| !o.sync_shot(shots));
  }

  pub(super) fn prepare(&mut self, track: Range<u64>) {
    // A resumed tab already has a ruler, including an intentional full fit.
    let fresh = self.viewport.duration() == 0;
    self.viewport = self.viewport.resized(track.end - track.start);
    if fresh && let Some(range) = self.origin.as_ref().and_then(|o| o.span_in(track.clone())) {
      self
        .viewport
        .focus(range.start - track.start, range.end - track.start);
    }
  }
}

impl Review {
  pub(super) fn matched_file(&self) -> Result<(usize, Origin), String> {
    if self.files.active() {
      return Err("Match a frame from a clip or sequence.".into());
    }
    let (index, origin) = if self.preview.is_some() {
      let frame = self.shot_source_frame(None)?;
      let key = self.visible[frame.row];
      let shot = frame.row + 1;
      let shot_id = self.shot_id(key).to_owned();
      let target = match self.tape.sequence_id.as_ref() {
        Some(id)
          if !self.comparing_versions()
            && self.tape.historical.is_none()
            && self.project.is_some() =>
        {
          Target::Shot {
            sequence_id: id.clone(),
            shot_id,
            shot,
          }
        }
        _ => Target::Preview { shot_id, shot },
      };
      let origin = Origin {
        source_ms: frame.at,
        clip_id: self.library.clips[frame.clip_index].segment_id.clone(),
        retained: self
          .tape
          .shot_range(frame.row)
          .ok_or("Choose a shot first.")?,
        target,
      };
      (frame.clip_index, origin)
    } else {
      let index = self.selected.ok_or("Select a clip or shot to match.")?;
      let clip = self.current().ok_or("Select a clip or shot to match.")?;
      let at = self
        .review_position(clip)
        .clamp(clip.start_ms, clip.end_ms - 1);
      (index, Origin::clip(clip, at))
    };
    let file = self
      .files
      .sources
      .containing(index)
      .ok_or("Source file unavailable.")?;
    Ok((file, origin))
  }

  pub(in crate::review) fn match_file(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
    let (index, origin) = self.matched_file()?;
    self.open_file_match(index, origin, cx)
  }

  pub(super) fn open_file_match(
    &mut self,
    index: usize,
    origin: Origin,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.open_files_at(
      Some((index, Some(origin.source_ms))),
      SourceView {
        origin: Some(origin),
        ..Default::default()
      },
      cx,
    )
  }

  pub(super) fn matched_span(&self) -> Option<Range<u64>> {
    self.files.view.origin.as_ref()?.span_in(self.file_range())
  }

  // A shot has its own trims. A saved clip follows the Inspector's
  // selection rules, so a shorter action inside it can still be framed.
  pub(super) fn matched_shot_at_playhead(&self) -> Option<Range<u64>> {
    let origin = self.files.view.origin.as_ref()?;
    if matches!(origin.target, Target::Clip) {
      return None;
    }
    origin
      .span_in(self.file_range())
      .filter(|range| range.contains(&self.file_time()))
  }

  pub(super) fn locate_file_clip(
    &mut self,
    index: usize,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    let clip = self.linked_clip(index)?;
    self.locate_origin(Origin::clip(clip, clip.start_ms), cx)
  }

  pub(super) fn locate_origin(
    &mut self,
    mut origin: Origin,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    if !self.files.active() || !self.snapshot.ready || self.scrub.is_some() {
      return Err("Wait for a playable recording.".into());
    }
    let range = origin
      .span_in(self.file_range())
      .ok_or("This range falls outside the loaded video track.")?;
    origin.source_ms = range.start;
    self.seek_file(range.start, cx)?;
    self.files.view.origin = Some(origin);
    self.frame_source_range(range, cx);
    Ok(())
  }

  fn match_range(&self) -> Result<Range<u64>, String> {
    if !self.snapshot.ready || self.scrub.is_some() {
      return Err("Wait for a playable recording.".into());
    }
    self
      .matched_span()
      .ok_or_else(|| "Match a clip or shot in this recording first.".into())
  }

  pub(super) fn focus_match(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
    let range = self.match_range()?;
    self.frame_source_range(range, cx);
    Ok(())
  }

  fn frame_source_range(&mut self, range: Range<u64>, cx: &mut Context<Self>) {
    let start = self.snapshot.start_ms;
    let mut view = Viewport::fit(self.snapshot.end_ms - start);
    view.focus(range.start - start, range.end - start);
    self.set_file_view(view, cx);
  }

  pub(super) fn mark_match(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
    self.mark_file_range(self.match_range()?, cx)
  }

  pub(super) fn clear_match(&mut self, cx: &mut Context<Self>) {
    self.files.view.origin = None;
    cx.notify();
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn match_padding_is_relative_to_the_video_track_and_restores_a_detached_view() {
    let mut state = SourceView {
      origin: Some(Origin {
        source_ms: 21580,
        clip_id: "clip".into(),
        retained: 21400..23400,
        target: Target::Clip,
      }),
      ..Default::default()
    };
    state.prepare(10_000..45_000);
    assert_eq!(state.viewport.start(), 11_150);
    assert_eq!(state.viewport.end(), 13_650);
    state.viewport.pan(2.);
    state.detached_at = Some(21_580);
    state.prepare(10_000..45_000);
    assert_eq!(state.viewport.start(), 16_150);
    assert_eq!(state.detached_at, Some(21_580));
  }
}
