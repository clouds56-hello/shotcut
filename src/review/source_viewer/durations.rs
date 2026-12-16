//! Lengths in the two viewer headers follow their playable selections,
//! including a temporary three-point preview. Only four explicit marks
//! allow one edge to move to match the other selection.
use super::*;
use marks::Mark;
mod view;

#[derive(Clone, Copy, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(in crate::review) enum DurationAction {
  State {},
  Match { viewer: Pane, edge: Mark },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
  Full,
  Partial,
  Marked,
  Preview,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Length {
  bounds: Range<u64>,
  range: Range<u64>,
  kind: Kind,
}

impl Length {
  fn new(bounds: Range<u64>, marks: marks::Marks, preview: Option<Range<u64>>) -> Self {
    let (range, kind) = if let Some(range) = preview {
      (range, Kind::Preview)
    } else if let Some(range) = marks.range(bounds.clone()) {
      let full = marks.start == Some(range.start) && marks.end == Some(range.end);
      (range, if full { Kind::Marked } else { Kind::Partial })
    } else {
      (bounds.clone(), Kind::Full)
    };
    Self {
      bounds,
      range,
      kind,
    }
  }

  fn ms(&self) -> u64 {
    self.range.end - self.range.start
  }

  // Keep the opposite edge exactly, even if it falls between frames.
  // The exclusive Out may equal the end of the media.
  fn adjusted(&self, edge: Mark, other: &Self) -> Option<Range<u64>> {
    if self.kind != Kind::Marked || other.kind != Kind::Marked || self.ms() == other.ms() {
      return None;
    }
    let range = match edge {
      Mark::In => self.range.end.checked_sub(other.ms())?..self.range.end,
      Mark::Out => self.range.start..self.range.start.checked_add(other.ms())?,
    };
    (range.start >= self.bounds.start && range.end <= self.bounds.end).then_some(range)
  }

  fn state(&self, other: Option<&Self>) -> Value {
    let aligned = |edge| self.adjusted(edge, other?);
    json!({
      "kind":self.kind,
      "start_ms":self.range.start,
      "end_ms":self.range.end,
      "duration_ms":self.ms(),
      "display":format_time(self.ms()),
      "match_in_ms":aligned(Mark::In).map(|range|range.start),
      "match_out_ms":aligned(Mark::Out).map(|range|range.end),
    })
  }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Durations {
  source: Option<Length>,
  timeline: Length,
}

impl Durations {
  fn get(&self, side: Pane) -> Option<&Length> {
    match side {
      Pane::Source => self.source.as_ref(),
      Pane::Timeline => Some(&self.timeline),
    }
  }

  fn pair(&self, side: Pane) -> Option<(&Length, &Length)> {
    let source = self.source.as_ref()?;
    if source.kind != Kind::Marked || self.timeline.kind != Kind::Marked {
      return None;
    }
    Some(match side {
      Pane::Source => (source, &self.timeline),
      Pane::Timeline => (&self.timeline, source),
    })
  }

  fn difference(&self) -> Option<i128> {
    let (source, timeline) = self.pair(Pane::Source)?;
    Some(i128::from(source.ms()) - i128::from(timeline.ms()))
  }
}

impl Review {
  fn viewer_durations(&self) -> Option<Durations> {
    if !self.source_viewer_visible() {
      return None;
    }
    let s = self.source_viewer.as_ref()?;
    let frame = &s.snapshot;
    let source = (self.source_viewer_skim().is_none() && frame.ready && frame.error.is_none())
      .then(|| {
        Length::new(
          frame.start_ms..frame.end_ms,
          s.marks,
          self.implied_range(Pane::Source, false),
        )
      });
    let (start, end) = self.tape.mark_edges();
    let timeline = Length::new(
      0..self.tape_duration(),
      marks::Marks { start, end },
      self.implied_range(Pane::Timeline, false),
    );
    Some(Durations { source, timeline })
  }

  fn require_duration_match(&self) -> Result<(), String> {
    self.require_sequence_seek()?;
    self.paused_source()?;
    if self.transport_rate() != 0.
      || self.snapshot.seeking
      || self.preview_drag.is_some()
      || self.jog.is_some()
    {
      return Err("Pause both viewers and finish dragging before matching durations.".into());
    }
    Ok(())
  }

  pub(in crate::review) fn viewer_durations_state(&self) -> Value {
    let Some(lengths) = self.viewer_durations() else {
      return Value::Null;
    };
    let difference = lengths.difference();
    json!({
      "source":lengths.source.as_ref().map(|s|s.state(Some(&lengths.timeline))),
      "timeline":lengths.timeline.state(lengths.source.as_ref()),
      "difference_ms":difference,
      "can_match":difference.is_some_and(|d|d != 0) && self.require_duration_match().is_ok(),
    })
  }

  pub(in crate::review) fn apply_duration_action(
    &mut self,
    action: DurationAction,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    let DurationAction::Match { viewer, edge } = action else {
      return Ok(());
    };
    self.require_duration_match()?;
    let lengths = self.viewer_durations().ok_or("Open both viewers.")?;
    let (here, other) = lengths
      .pair(viewer)
      .ok_or("Set In and Out in both viewers.")?;
    if here.ms() == other.ms() {
      return Err("Both selections already have the same duration.".into());
    }
    let range = here.adjusted(edge, other)
      .ok_or("The new edge would be outside the viewer. Move the opposite edge or shorten the longer selection.")?;
    self.set_viewer_range(viewer, range, cx)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  fn marked(bounds: Range<u64>, range: Range<u64>) -> Length {
    Length {
      bounds,
      range,
      kind: Kind::Marked,
    }
  }

  #[test]
  fn duration_matching_keeps_exact_edges_or_refuses_the_change() {
    let clip = marked(1000..2000, 1101..1401);
    let timeline = marked(0..2000, 109..1008);
    assert_eq!(clip.adjusted(Mark::In, &timeline), None);
    assert_eq!(clip.adjusted(Mark::Out, &timeline), Some(1101..2000));
    assert_eq!(timeline.adjusted(Mark::In, &clip), Some(708..1008));
    assert_eq!(timeline.adjusted(Mark::Out, &clip), Some(109..409));
    let late = marked(0..u64::MAX, u64::MAX - 22..u64::MAX);
    assert_eq!(late.adjusted(Mark::Out, &clip), None);
    assert_eq!(marked(0..500, 0..23).adjusted(Mark::In, &clip), None);
    assert_eq!(clip.adjusted(Mark::In, &clip), None);
  }

  #[test]
  fn only_explicit_ranges_can_supply_a_match() {
    let both = marked(0..1000, 100..500);
    let single = marks::Marks {
      start: Some(410),
      end: None,
    };
    let partial = Length::new(0..1000, single, None);
    let preview = Length::new(0..1000, single, Some(410..650));
    let full = Length::new(0..1000, Default::default(), None);
    assert_eq!(partial.ms(), 590);
    assert_eq!(preview.ms(), 240);
    assert_eq!(full.ms(), 1000);
    for other in [partial, preview, full] {
      assert_eq!(both.adjusted(Mark::In, &other), None);
      assert_eq!(other.adjusted(Mark::Out, &both), None);
    }
  }
}
