//! A2 moves are previews until mouse-up. Neither the player nor the draft
//! writer sees intermediate offsets, even if the pointer crosses many cuts.
use super::{
  placement::{Plan, Target},
  *,
};
use crate::review::viewport::Viewport;
use gpui::{MouseDownEvent, Point};

const SNAP_PX: f64 = 7.;
const MOVE_PX: f32 = 3.;

pub(super) enum Kind {
  Move,
  Edge(Handle),
  Curve(waveforms::CurveDrag, Pixels),
  Volume(volume::Gesture),
}

pub(in crate::review) struct Drag {
  origin_x: Pixels,
  last_position: Point<Pixels>,
  width: Pixels,
  viewport: Viewport,
  initial: Placement,
  pub(super) preview: Placement,
  pub(super) kind: Kind,
  moved: bool,
  pub(super) plan: Plan,
}

fn tolerance(view: Viewport, width: Pixels) -> u64 {
  (SNAP_PX * view.span() as f64 / f64::from(f32::from(width).max(1.)))
    .round()
    .min(MAX_DISTANCE_MS as f64) as u64
}

impl Drag {
  // Dragging a fade leaves the mapping of A2 source samples unchanged.
  pub(in crate::review) fn fade_preview(&self) -> Option<Region> {
    if matches!(
      self.kind,
      Kind::Edge(Handle::FadeIn | Handle::FadeOut) | Kind::Curve(..)
    ) {
      self.preview.region(self.viewport.duration())
    } else {
      None
    }
  }

  pub(in crate::review) fn adjusting_volume(&self) -> bool {
    matches!(self.kind, Kind::Volume(_) | Kind::Curve(..))
  }

  pub(in crate::review) fn hint(&self, compact: bool) -> String {
    let operation = match self.kind {
      Kind::Edge(handle) => handle.label(),
      Kind::Curve(..) => "Fade curve",
      Kind::Move => "Move A2",
      Kind::Volume(_) => "Volume",
    };
    if compact {
      format!("{operation}   ·   Esc to cancel")
    } else {
      format!("{operation}   ·   ⌥ Free move   ·   Esc to cancel")
    }
  }

  #[cfg(feature = "visual-tests")]
  pub(in crate::review) fn control(&self) -> &'static str {
    match self.kind {
      Kind::Edge(handle) => handle.id(),
      Kind::Curve(curve, _) => curve.edge.music_curve_id(),
      Kind::Move => "music-move",
      Kind::Volume(_) => "music-volume",
    }
  }

  fn begin(
    initial: Placement,
    hits: Option<&hits::Hits>,
    viewport: Viewport,
    bounds: Bounds<Pixels>,
    event: &MouseDownEvent,
  ) -> Option<Self> {
    let width = bounds.size.width.max(px(1.));
    let time = viewport.time(f64::from((event.position.x - bounds.left()) / width));
    let visible = initial.slice(viewport.start()..viewport.end())?.source;
    let sample = (i128::from(time) - i128::from(initial.start_ms))
      .clamp(i128::from(visible.start), i128::from(visible.end)) as u64;
    let radius = tolerance(viewport, width);
    let pixels = f32::from(width) * (visible.end - visible.start) as f32 / viewport.span() as f32;
    let selected = hits
      .and_then(|hits| hits.visible_hit(&visible, pixels, sample))
      .map(|(number, ms)| (Some(number), ms));
    let (hit, source_ms) = [
      selected,
      (visible.start == initial.retained().start).then_some((None, visible.start)),
      (visible.end == initial.retained().end).then_some((None, visible.end)),
    ]
    .into_iter()
    .flatten()
    .filter(|(_, ms)| !event.modifiers.alt && ms.abs_diff(sample) <= radius)
    .min_by_key(|(_, ms)| ms.abs_diff(sample))
    .unwrap_or((None, sample));
    let tape_ms = source_ms.checked_add_signed(initial.start_ms)?;
    let plan = initial
      .place(
        viewport.duration(),
        source_ms,
        hit,
        tape_ms,
        Target::Position,
      )
      .ok()?;
    Some(Self {
      origin_x: event.position.x,
      last_position: event.position,
      width,
      viewport,
      initial,
      preview: initial,
      kind: Kind::Move,
      moved: false,
      plan,
    })
  }

  pub(super) fn state(&self) -> serde_json::Value {
    let mut value = serde_json::json!(self.plan);
    if let Kind::Edge(handle) = self.kind {
      value["handle"] = serde_json::json!(handle);
      value["clip"] = serde_json::json!(self.preview.clip);
      value["region"] = serde_json::json!(self.preview.region(self.viewport.duration()));
    } else if let Kind::Curve(edit, _) = self.kind {
      value["handle"] = serde_json::json!(match edit.edge {
        FadeEdge::In => "curve_in",
        FadeEdge::Out => "curve_out",
      });
      value["clip"] = serde_json::json!(self.preview.clip);
      value["region"] = serde_json::json!(self.fade_preview());
      value["midpoint_pct"] =
        serde_json::json!(self.fade_preview().map(|r| r.envelope().curve(edit.edge)));
    } else if let Kind::Volume(edit) = &self.kind {
      value["handle"] = serde_json::json!(edit.handle());
      value["gain_percent"] = serde_json::json!(edit.preview.percent(self.plan.source_ms));
      value["volume_keys"] = serde_json::json!(edit.preview);
    }
    value
  }

  fn edge(&mut self, handle: Handle, at: u64, target: Target, reset: bool) {
    let duration = self.viewport.duration();
    let Some(r) = self.initial.region(duration) else {
      return;
    };
    let anchor = handle.time(r);
    let mut next = self.initial;
    if (reset || at != anchor)
      && let Ok(plan) = handle
        .patch(next, r, (!reset).then_some(at))
        .plan(next, duration)
    {
      next.clip = plan.clip;
    }
    self.kind = Kind::Edge(handle);
    self.preview = next;
    self.plan = Plan {
      tape_ms: at,
      source_ms: at.saturating_add_signed(-next.start_ms),
      hit: None,
      target,
      start_ms: next.start_ms,
      delta_ms: i128::from(at) - i128::from(anchor),
    };
  }

  fn curve(&mut self, edit: waveforms::CurveDrag, value: FadeCurve) {
    let mut next = self.initial;
    match edit.edge {
      FadeEdge::In => next.clip.fade_in_midpoint_pct = value,
      FadeEdge::Out => next.clip.fade_out_midpoint_pct = value,
    }
    let Some(r) = next.region(self.viewport.duration()) else {
      return;
    };
    let at = r.envelope().midpoint(edit.edge).round() as u64;
    self.preview = next;
    self.plan = Plan {
      tape_ms: at,
      source_ms: at.saturating_add_signed(-next.start_ms),
      hit: None,
      target: Target::Position,
      start_ms: next.start_ms,
      delta_ms: 0,
    };
  }

  fn update(
    &mut self,
    position: Point<Pixels>,
    free: bool,
    tape: &tape::SourceTape,
    playhead: u64,
  ) {
    self.last_position = position;
    if let Kind::Curve(edit, y) = self.kind {
      let delta = f32::from(position.y - y);
      self.curve(edit, edit.update(delta, free));
      self.moved = self.initial != self.preview;
      return;
    }
    let dx = position.x - self.origin_x;
    self.moved |=
      dx.abs() >= px(MOVE_PX) || matches!(&self.kind,Kind::Volume(g) if g.moved(position.y));
    if !self.moved {
      return;
    }
    let shift = if matches!(&self.kind, Kind::Volume(_)) && dx.abs() < px(MOVE_PX) {
      0
    } else {
      (f64::from(dx / self.width) * self.viewport.span() as f64).round() as i128
    };
    let source = self.plan.source_ms;
    let duration = self.viewport.duration();
    let (origin, (min, max)) = match &self.kind {
      Kind::Curve(..) => return,
      Kind::Edge(handle) => {
        let Some(r) = self.initial.region(duration) else {
          return;
        };
        (
          i128::from(handle.time(r)),
          handle.limits(self.initial, r, duration),
        )
      }
      Kind::Volume(g) => {
        let Some(r) = self.initial.region(duration) else {
          return;
        };
        g.anchor(r)
      }
      Kind::Move => {
        let retained = self.initial.retained();
        (
          i128::from(source) + i128::from(self.initial.start_ms),
          (
            u64::from(source == retained.end),
            duration - u64::from(source == retained.start),
          ),
        )
      }
    };
    let at = (origin + shift).clamp(i128::from(min), i128::from(max)) as u64;
    let radius = tolerance(self.viewport, self.width);
    let snap = [
      Some((playhead, Target::Playhead)),
      tape.nearest_join(at).map(|ms| (ms, Target::Cut)),
      Some((0, Target::Start)),
      Some((duration, Target::End)),
    ]
    .into_iter()
    .flatten()
    .filter(|&(ms, _)| {
      !free
        && shift != 0
        && (min..=max).contains(&ms)
        && self.viewport.contains(ms)
        && ms.abs_diff(at) <= radius
    })
    .min_by_key(|(ms, _)| ms.abs_diff(at));
    let (dest, target) = snap.unwrap_or((at, Target::Position));
    match &mut self.kind {
      Kind::Curve(..) => (),
      Kind::Edge(handle) => {
        let edge = *handle;
        self.edge(edge, dest, target, false);
      }
      Kind::Volume(g) => {
        self.plan = g.plan(self.initial, dest, target);
        g.update(self.plan, position.y, free, self.initial.duration_ms);
      }
      Kind::Move => {
        if let Ok(plan) = self
          .initial
          .place(duration, source, self.plan.hit, dest, target)
        {
          self.preview.start_ms = plan.start_ms;
          self.plan = plan;
        }
      }
    }
  }
}

impl Review {
  pub(in crate::review) fn can_move_music(&self) -> bool {
    self.can_trim() && !self.comparison.active() && !self.music.loading() && !self.assets.pending()
  }

  pub(super) fn begin_music_drag(
    &mut self,
    kind: Kind,
    bounds: Bounds<Pixels>,
    event: &MouseDownEvent,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if !self.can_move_music() {
      return;
    }
    let Some(track) = self.music.track.as_ref() else {
      return;
    };
    let Some(mut drag) = Drag::begin(
      track.placement,
      (!self.waveforms.hidden).then_some(&track.hits),
      self.projected_viewport(),
      bounds,
      event,
    ) else {
      return;
    };
    let Some(region) = drag.initial.region(drag.viewport.duration()) else {
      return;
    };
    let reset = matches!(kind, Kind::Edge(_) | Kind::Curve(..)) && event.click_count == 2;
    match kind {
      Kind::Move => {}
      Kind::Curve(edit, y) => {
        drag.kind = Kind::Curve(edit, y);
        drag.curve(
          edit,
          if reset {
            FadeCurve::default()
          } else {
            region.envelope().curve(edit.edge)
          },
        );
      }
      Kind::Edge(handle) => drag.edge(handle, handle.time(region), Target::Position, reset),
      Kind::Volume(g) => {
        drag.plan = g.plan(drag.initial, g.anchor(region).0 as u64, Target::Position);
        drag.moved = event.modifiers.alt && g.initial != g.preview;
        drag.kind = Kind::Volume(g);
      }
    }
    self.clear_skim(cx);
    self.assets.stop();
    self.select_timeline(cx);
    self.focus_player(window, cx);
    self.pause_for_input(cx);
    if reset {
      self.commit_music_drag(drag, cx);
    } else {
      self.tape.music_drag = Some(drag);
    }
    cx.notify();
  }

  pub(in crate::review) fn cancel_music_drag(&mut self, cx: &mut Context<Self>) {
    if self.tape.music_drag.take().is_some() {
      cx.notify();
    }
  }

  pub(in crate::review) fn move_music_drag(
    &mut self,
    position: Point<Pixels>,
    free: bool,
    finish: bool,
    cx: &mut Context<Self>,
  ) {
    let Some(mut drag) = self.tape.music_drag.take() else {
      return;
    };
    // Keep the preview if only the modifier changed before mouse-up.
    if !finish || drag.last_position != position {
      drag.update(position, free, &self.tape, self.tape_position());
    }
    if !finish {
      self.tape.music_drag = Some(drag);
    } else if drag.moved {
      self.commit_music_drag(drag, cx);
    }
    cx.notify();
  }

  fn commit_music_drag(&mut self, drag: Drag, cx: &mut Context<Self>) {
    if self.can_move_music()
      && let Some(track) = &mut self.music.track
      && track.placement == drag.initial
    {
      let before = track.settings();
      match drag.kind {
        Kind::Volume(g) if track.curve == g.initial && g.preview != g.initial => {
          track.curve = g.preview
        }
        Kind::Move | Kind::Edge(_) | Kind::Curve(..) if drag.preview != drag.initial => {
          track.set_placement(drag.preview)
        }
        _ => return,
      }
      self.music.error = None;
      self.record_music_input(Some(before), cx);
      self.sync_music(cx);
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use gpui::{point, size};

  #[test]
  fn option_keeps_the_grabbed_sample_and_disables_snapping_on_a_zoomed_tape() {
    let tape = tape::SourceTape::default();
    let hits = hits::Hits::new(vec![1000, 5754]);
    let mut viewport = Viewport::fit(10_000);
    viewport.zoom(5., 0.5);
    assert_eq!(viewport.span(), 2000);
    let begin = |alt| {
      let mut event = MouseDownEvent {
        position: point(px(600.), px(3.)),
        ..Default::default()
      };
      event.modifiers.alt = alt;
      Drag::begin(
        Placement {
          start_ms: -750,
          duration_ms: 14_000,
          clip: Default::default(),
        },
        Some(&hits),
        viewport,
        Bounds::new(point(px(100.), px(0.)), size(px(1000.), px(42.))),
        &event,
      )
      .unwrap()
    };
    let mut drag = begin(false);
    assert_eq!(drag.plan.hit, Some(2));
    drag.update(point(px(700.), px(3.)), false, &tape, 5200);
    assert_eq!(drag.plan.target, Target::Playhead);
    assert_eq!(drag.plan.start_ms, -554);
    drag.update(point(px(700.), px(3.)), true, &tape, 5200);
    assert_eq!(drag.plan.target, Target::Position);
    assert_eq!(drag.plan.start_ms, -550);
    let mut free = begin(true);
    assert_eq!(free.plan.hit, None);
    assert_eq!(free.plan.source_ms, 5750);
    free.update(point(px(697.), px(3.)), true, &tape, 5200);
    assert_eq!(free.plan.tape_ms, 5194);
    assert_eq!(free.plan.start_ms, -556);
    assert_eq!(tolerance(Viewport::fit(3_600_000), px(1000.)), 350);
  }
}
