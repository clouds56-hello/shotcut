mod trial;
mod view;

use super::*;
use gpui::RenderImage;
use map::Cut;
use std::{ops::Range, sync::Arc};

#[derive(Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::review) enum Side {
  Outgoing,
  Incoming,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::review) enum Version {
  Original,
  Adjusted,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Request {
  offset: i32,
  probe_ms: Option<u64>,
}

impl Side {
  const BOTH: [Self; 2] = [Self::Outgoing, Self::Incoming];

  fn retained(self, clip: Range<u64>, sample: &Range<u64>) -> Range<u64> {
    match self {
      Self::Outgoing => clip.start..sample.end,
      Self::Incoming => sample.start..clip.end,
    }
  }

  fn other(self) -> Self {
    match self {
      Self::Outgoing => Self::Incoming,
      Self::Incoming => Self::Outgoing,
    }
  }

  fn step(
    self,
    offset: i32,
    sample: &Range<u64>,
    clip: Range<u64>,
    forward: bool,
  ) -> Option<Request> {
    let probe = if forward {
      sample.end
    } else {
      sample.start.checked_sub(1)?
    };
    if !clip.contains(&probe) {
      return None;
    }
    // Positive offsets count inward, negative ones extend a saved shot.
    let offset = if forward == (self == Self::Incoming) {
      offset.checked_add(1)?
    } else {
      offset.checked_sub(1)?
    };
    Some(Request {
      offset,
      probe_ms: Some(probe),
    })
  }
}

struct Still {
  image: Arc<RenderImage>,
  bounds: Range<u64>,
  source: Range<u64>,
}

#[derive(Default)]
struct Pane {
  baseline: Range<u64>,
  asset: Option<media::PreparedMedia>,
  offset: i32,
  still: Option<Still>,
  error: Option<String>,
  reset_pending: bool,
}

impl Pane {
  fn replace(&mut self, still: Option<Still>, cx: &mut App) {
    if let Some(old) = std::mem::replace(&mut self.still, still) {
      cx.drop_image(old.image, None);
    }
  }

  fn step(&self, side: Side, forward: bool) -> Option<Request> {
    let still = self.still.as_ref()?;
    let asset = self.asset.as_ref()?;
    side.step(
      self.offset,
      &still.bounds,
      asset.start_ms..asset.end_ms,
      forward,
    )
  }
}

struct Pair {
  incoming: usize,
  selected: Side,
  panes: [Pane; 2],
  trial: Option<trial::Trial>,
  error: Option<String>,
  feedback: reference::CopyFeedback,
}

impl Pair {
  fn adjusted(&self) -> bool {
    self.panes.iter().any(|pane| pane.offset != 0)
  }

  fn row(&self, side: Side) -> usize {
    self.incoming - 1 + side as usize
  }

  // Copy the whole retained interval. Trial playback takes shorter handles
  // from these same ranges so the two operations agree on the cut.
  fn ranges(&self, version: Version) -> Option<[Range<u64>; 2]> {
    let range = |side: Side| {
      let pane = &self.panes[side as usize];
      let asset = pane.asset.as_ref()?;
      let clip = asset.start_ms..asset.end_ms;
      Some(match version {
        Version::Original => pane.baseline.clone(),
        Version::Adjusted => side.retained(clip, &pane.still.as_ref()?.bounds),
      })
    };
    Some([range(Side::Outgoing)?, range(Side::Incoming)?])
  }
}

#[derive(Default)]
pub(in crate::review) struct Comparison {
  pair: Option<Pair>,
  generation: u64,
  busy: [bool; 2],
}

impl Comparison {
  pub(in crate::review) fn decoding(&self) -> bool {
    self.active() && self.busy.contains(&true)
  }

  pub(in crate::review) fn agent_cut_state(&self) -> serde_json::Value {
    let Some(pair) = self.pair.as_ref() else {
      return serde_json::Value::Null;
    };
    let frames = pair.panes.each_ref().map(|pane| {
      serde_json::json!({
        "bounds": pane.still.as_ref().map(|still| &still.bounds),
        "offset_frames": pane.offset,
        "failed": pane.error.is_some(),
      })
    });
    serde_json::json!({
      "incoming_shot": pair.incoming + 1,
      "selected": if pair.selected == Side::Incoming { "incoming" } else {"outgoing"},
      "outgoing": frames[0], "incoming": frames[1],
      "pending": self.decoding(), "playing": self.playing(), "adjusted": pair.adjusted(),
    })
  }

  pub(in crate::review) fn can_step(&self, side: Side, forward: bool) -> bool {
    self
      .pair
      .as_ref()
      .is_some_and(|pair| pair.panes[side as usize].step(side, forward).is_some())
  }

  pub(in crate::review) fn note_frame(&self) -> Option<(usize, u64, notes::Edge)> {
    let pair = self.pair.as_ref()?;
    if pair.trial.is_some() || self.busy.contains(&true) {
      return None;
    }
    let side = pair.selected;
    let time = pair.panes[side as usize].still.as_ref()?.bounds.start;
    let edge = match side {
      Side::Outgoing => notes::Edge::Outgoing,
      Side::Incoming => notes::Edge::Incoming,
    };
    Some((pair.row(side), time, edge))
  }

  pub(super) fn current_join(&self) -> Option<(usize, Side)> {
    self
      .pair
      .as_ref()
      .map(|pair| (pair.incoming, pair.selected))
  }

  pub(super) fn selected_row(&self) -> Option<usize> {
    let pair = self.pair.as_ref()?;
    Some(pair.row(pair.selected))
  }

  pub(in crate::review) fn proposed(&self) -> Option<(usize, [Range<u64>; 2])> {
    let pair = self.pair.as_ref()?;
    if pair.trial.is_some() || self.busy.contains(&true) {
      return None;
    }
    Some((pair.incoming, pair.ranges(Version::Adjusted)?))
  }

  pub(in crate::review) fn outgoing_index(&self, visible: &[usize]) -> Option<usize> {
    visible
      .get(self.pair.as_ref()?.row(Side::Outgoing))
      .copied()
  }

  pub(in crate::review) fn adjusted(&self) -> bool {
    self.pair.as_ref().is_some_and(Pair::adjusted)
  }

  pub(in crate::review) fn expire_feedback(&mut self) -> bool {
    self
      .pair
      .as_mut()
      .is_some_and(|pair| pair.feedback.expire())
  }

  pub(in crate::review) fn active(&self) -> bool {
    self.pair.is_some()
  }

  pub(in crate::review) fn clear(&mut self, cx: &mut App) {
    if let Some(mut pair) = self.pair.take() {
      self.generation += 1;
      for pane in &mut pair.panes {
        pane.replace(None, cx);
      }
    }
  }
}

impl Review {
  // Both panes are already decoded. Reattach them after the underlying
  // player has been positioned, without applying or resetting a trial trim.
  pub(in crate::review) fn restore_comparison(
    &mut self,
    comparison: Comparison,
    cx: &mut Context<Self>,
  ) {
    let Some((row, _)) = comparison.current_join() else {
      return;
    };
    let Some(cut) = self.tape.map.cut_at(row) else {
      return;
    };
    if let Some((row, source)) = self.tape.map.playback_at(cut.join_ms, 0.) {
      self.seek_native(row, source, 0., cx);
    }
    self.tape.cut = Some(cut);
    self.comparison = comparison;
  }

  pub(in crate::review) fn comparison_join(&self) -> Option<u64> {
    let pair = self.comparison.pair.as_ref()?;
    let end = if let Some(trial) = &pair.trial {
      trial.ranges[0].end
    } else {
      pair.panes[Side::Outgoing as usize]
        .still
        .as_ref()?
        .bounds
        .end
    };
    self.tape.map.proposed_join(pair.incoming, end)
  }

  pub(in crate::review) fn cut_reference(&self) -> Option<String> {
    let (incoming, ranges) = self.comparison.proposed()?;
    let keys = [self.visible[incoming - 1], self.visible[incoming]];
    let clips = keys.map(|key| self.clip_at(key));
    let shot_ids = keys.map(|key| self.tape.placements.shot_id(key));
    reference::cut_json(clips, ranges, shot_ids)
  }

  pub(in crate::review) fn copy_cut(&mut self, cx: &mut Context<Self>) {
    if let Some(json) = self.cut_reference()
      && let Some(pair) = &mut self.comparison.pair
    {
      pair.feedback.copy(json, cx);
    }
  }

  pub(in crate::review) fn toggle_comparison(
    &mut self,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if self.preview.is_none() || self.comparing_versions() || self.tape.dragging() {
      return;
    }
    if self.comparison.active() {
      self.comparison.clear(cx);
      self.tape.clear_cut();
      if self.use_monitor() {
        self.open_monitor(self.tape_position(), 0., cx);
      }
      self.focus_player(window, cx);
      cx.notify();
    } else if let Some(cut) = self.cut_target(CutCommand::Current) {
      self.compare_cut(cut, window, cx);
    }
  }

  pub(super) fn compare_cut(&mut self, cut: Cut, window: &mut Window, cx: &mut Context<Self>) {
    if self.preview.is_none() || self.source_dir.is_none() {
      return;
    }
    self.focus_player(window, cx);
    self.load_join(cut, cx);
  }

  pub(super) fn load_join(&mut self, cut: Cut, cx: &mut Context<Self>) {
    // Seeking replaces any in-flight autoplay command, including a pending
    // neighbor swap. The single viewer will be paused at the incoming frame.
    if let Some((row, source)) = self.tape.map.playback_at(cut.join_ms, 0.) {
      self.seek_native(row, source, 0., cx)
    }
    self.tape.cut = Some(cut);
    self.comparison.pair = Some(Pair {
      incoming: cut.incoming,
      selected: Side::Outgoing,
      panes: Default::default(),
      trial: None,
      error: None,
      feedback: Default::default(),
    });
    for side in Side::BOTH {
      self.decode_pane(side, Request::default(), cx);
    }
    cx.notify();
  }

  fn decode_pane(&mut self, side: Side, request: Request, cx: &mut Context<Self>) {
    let slot = side as usize;
    let comparison = &mut self.comparison;
    if comparison.busy[slot] {
      return;
    }
    let Some(pair) = &mut comparison.pair else {
      return;
    };
    let Some(path) = self.source_dir.clone() else {
      return;
    };
    let row = pair.row(side);
    let index = self.tape.placements.source(self.visible[row]);
    let Some(entry) = self.tape.map.entry(row) else {
      return;
    };
    let retained = entry.source.clone();
    pair.error = None;
    pair.feedback.clear();
    let pane = &mut pair.panes[slot];
    pane.reset_pending = false;
    let prepared = pane.asset.take();
    let source = prepared
      .is_none()
      .then(|| self.library.clips[index].clone());
    let generation = comparison.generation;
    comparison.busy[slot] = true;
    pane.error = None;
    let root = self.clips_dir.clone();
    let work = cx.background_spawn(async move {
      let mut asset = match (prepared, source) {
        (Some(asset), _) => asset,
        (_, Some(source)) => media::preview(&root, &path, Some(&source))?,
        _ => return Err("Source unavailable.".to_owned()),
      };
      // Only the edge facing the current join can expand. The far edge
      // belongs to the previous or next cut and stays fixed.
      let baseline = retained.start.max(asset.start_ms)..retained.end.min(asset.end_ms);
      if baseline.is_empty() {
        return Err("The saved shot is outside the available source.".into());
      }
      match side {
        Side::Outgoing => asset.start_ms = baseline.start,
        Side::Incoming => asset.end_ms = baseline.end,
      }
      let mut sample = asset.clone();
      let probe = if request.offset == 0 {
        sample.start_ms = baseline.start;
        sample.end_ms = baseline.end;
        None
      } else {
        request.probe_ms
      };
      let (frame, bounds) = sample.comparison_frame(side == Side::Outgoing, probe)?;
      let image = Arc::new(RenderImage::new([frame]));
      let source = asset.start_ms..asset.end_ms;
      Ok((
        asset,
        baseline,
        Still {
          image,
          bounds,
          source,
        },
      ))
    });
    cx.spawn(async move |view, cx| {
      let result = work.await;
      let _ = view.update(cx, |view, cx| {
        let comparison = &mut view.comparison;
        comparison.busy[slot] = false;
        // Keep at most one background decode per side. Rapid changes skip
        // intermediate cuts, even when the latest target is the same row.
        if generation != comparison.generation {
          view.decode_pane(side, Request::default(), cx);
          return;
        }
        let Some(pair) = &mut comparison.pair else {
          return;
        };
        let pane = &mut pair.panes[slot];
        match result {
          Ok((asset, baseline, still)) => {
            pane.baseline = baseline;
            pane.asset = Some(asset);
            pane.replace(Some(still), cx);
            pane.offset = request.offset;
          }
          Err(message) => {
            pane.replace(None, cx);
            pane.error = Some(message);
          }
        }
        if pane.reset_pending {
          view.decode_pane(side, Request::default(), cx);
        }
        cx.notify();
      });
    })
    .detach();
    cx.notify();
  }

  pub(in crate::review) fn choose_pane(&mut self, side: Side, cx: &mut Context<Self>) {
    if let Some(pair) = &mut self.comparison.pair {
      pair.selected = side;
      cx.notify();
    }
  }

  pub(in crate::review) fn step_pane(&mut self, side: Side, forward: bool, cx: &mut Context<Self>) {
    self.choose_pane(side, cx);
    if let Some(pair) = &self.comparison.pair
      && let Some(request) = pair.panes[side as usize].step(side, forward)
    {
      self.decode_pane(side, request, cx);
    }
  }

  fn apply_comparison(&mut self, cx: &mut Context<Self>) {
    if self.can_apply_cut()
      && let Err(message) = self.apply_cut(cx)
      && let Some(pair) = &mut self.comparison.pair
    {
      pair.error = Some(message);
      cx.notify();
    }
  }

  pub(in crate::review) fn comparison_key(
    &mut self,
    key: &str,
    held: bool,
    cx: &mut Context<Self>,
  ) -> bool {
    let Some(pair) = &self.comparison.pair else {
      return false;
    };
    let side = pair.selected;
    match key {
      "a" | "b" if !held && pair.adjusted() => {
        let version = if key == "a" {
          Version::Original
        } else {
          Version::Adjusted
        };
        self.play_comparison(version, cx);
      }
      _ if pair.trial.is_some() => return false,
      "left" | "right" => self.step_pane(side, key == "right", cx),
      "tab" if !held => self.choose_pane(side.other(), cx),
      "enter" if !held && pair.adjusted() => self.apply_comparison(cx),
      "r" if !held => self.reset_comparison(cx),
      _ => return false,
    }
    true
  }

  pub(in crate::review) fn reset_comparison(&mut self, cx: &mut Context<Self>) {
    for side in Side::BOTH {
      if let Some(pair) = &mut self.comparison.pair {
        let pane = &mut pair.panes[side as usize];
        if self.comparison.busy[side as usize] {
          pane.reset_pending = pane.still.is_some();
        } else if pane.offset != 0 || pane.error.is_some() {
          self.decode_pane(side, Request::default(), cx);
        }
      }
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn retained_ranges_include_both_shown_frames_and_preserve_the_far_edges() {
    assert_eq!(Side::Outgoing.retained(40..3900, &(3810..3860)), 40..3860);
    assert_eq!(Side::Incoming.retained(120..8400, &(151..183)), 151..8400);
    assert_eq!(Side::Outgoing.retained(40..3900, &(3899..3900)), 40..3900);
    assert_eq!(Side::Incoming.retained(120..8400, &(120..121)), 120..8400);
  }

  #[test]
  fn a_saved_join_can_be_extended_in_either_direction() {
    assert_eq!(
      Side::Outgoing.step(0, &(400..450), 20..530, true),
      Some(Request {
        offset: -1,
        probe_ms: Some(450)
      })
    );
    assert_eq!(
      Side::Incoming.step(0, &(400..450), 20..530, false),
      Some(Request {
        offset: -1,
        probe_ms: Some(399)
      })
    );
  }

  #[test]
  fn an_inward_step_probes_the_adjacent_sample_and_the_return_undoes_the_offset() {
    let outgoing = |offset, range, forward| Side::Outgoing.step(offset, &range, 0..135, forward);
    assert_eq!(outgoing(0, 100..135, true), None);
    assert_eq!(
      outgoing(0, 100..135, false),
      Some(Request {
        offset: 1,
        probe_ms: Some(99)
      })
    );
    assert_eq!(
      outgoing(1, 55..100, true),
      Some(Request {
        offset: 0,
        probe_ms: Some(100)
      })
    );
    assert_eq!(outgoing(2, 0..55, false), None);
    let incoming = |offset, range, forward| Side::Incoming.step(offset, &range, 72..1000, forward);
    assert_eq!(incoming(0, 72..88, false), None);
    assert_eq!(
      incoming(0, 72..88, true),
      Some(Request {
        offset: 1,
        probe_ms: Some(88)
      })
    );
    assert_eq!(
      incoming(1, 88..110, false),
      Some(Request {
        offset: 0,
        probe_ms: Some(87)
      })
    );
    assert_eq!(incoming(20, 987..1000, true), None);
  }
}
