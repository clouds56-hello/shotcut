//! The shot strip stays in place while the mixer is open. Choose the
//! visible audio rows around the selection and follow the timeline zoom.
use super::*;
use crate::preview::TrackWave;
use std::ops::Range;

struct Block {
  x: f32,
  width: f32,
}

impl Block {
  fn wave(&self, wave: &TrackWave, viewport: f32, tint: u32) -> Div {
    let left = self.x.max(0.);
    let right = (self.x + self.width).min(viewport);
    if right <= left || wave.data.is_empty() {
      return div();
    }
    let n = wave.data.len() as f32;
    let start = (((left - self.x) / self.width) * n).floor() as usize;
    let stop = (((right - self.x) / self.width) * n).ceil() as usize;
    let values = wave.data[start.min(n as usize)..stop.min(n as usize)].to_vec();
    div()
      .absolute()
      .left(px(left - self.x))
      .w(px(right - left))
      .h_full()
      .child(plots::waveform(values, tint))
  }
}

impl Review {
  fn sound_block(&self, s: &Sound) -> Block {
    let total = self.model.total().as_seconds();
    Block {
      x: self.layout.x((s.span.start.as_seconds() / total) as f32),
      width: self.layout.scaled() * (s.span.duration.as_seconds() / total) as f32,
    }
  }

  pub(in crate::ui) fn mix_rows(&self, compact: bool) -> Range<usize> {
    let Some(view) = self.mix_view().filter(|_| self.mixing()) else {
      return 0..0;
    };
    let lanes = &view.wave.lanes;
    let i = self
      .selected_sound()
      .and_then(|id| view.position(id))
      .map_or(0, |i| lanes.position(i));
    let max = match (compact, self.model.shared_timeline()) {
      (true, true) => 1,
      (true, false) | (false, true) => 2,
      (false, false) => 3,
    };
    let n = lanes.rows.len();
    let from = i.saturating_sub(max / 2).min(n.saturating_sub(max));
    from..n.min(from + max)
  }

  pub(in crate::ui) fn solo_wave(&self, view: &MixView, s: &Sound, tint: u32) -> Div {
    let b = self.sound_block(s);
    let mut row = div().relative().w_full().h_full().overflow_hidden();
    if let Some(wave) = view.wave.tracks.get(&s.id) {
      row = row.child(
        div()
          .absolute()
          .left(px(b.x))
          .h_full()
          .w(px(b.width))
          .bg(rgb(0x274046))
          .child(b.wave(wave, self.layout.width, tint)),
      );
    }
    row
  }

  pub(in crate::ui) fn audio_lane(&self, lane: usize, height: f32, cx: &mut Context<Self>) -> Div {
    let mut row = div()
      .relative()
      .flex_none()
      .w_full()
      .h(px(height))
      .rounded(px(4.))
      .bg(rgb(BG))
      .overflow_hidden();
    let Some(view) = self.mix_view() else {
      return row;
    };
    let Some(cues) = view.wave.lanes.rows.get(lane) else {
      return row;
    };
    let duration = self.model.total().as_seconds();
    let left = f64::from(self.layout.view.start) * duration;
    let first = cues.partition_point(|&i| {
      view.tracks[i]
        .span
        .end()
        .is_ok_and(|t| t.as_seconds() <= left)
    });
    let mut boundary = -2.;
    for &i in &cues[first..] {
      let s = &view.tracks[i];
      let b = self.sound_block(s);
      if b.x >= self.layout.width {
        break;
      }
      let selected = self.selected_sound() == Some(&s.id);
      let solo = self.solo_sound() == Some(&s.id);
      if b.x + b.width <= 0. || (!selected && !solo && b.x + b.width < boundary) {
        continue;
      }
      // A group of sub-pixel cues shares a hit area when fully zoomed out.
      boundary = b.x.max(boundary) + 1.;
      let dim = self.solo_sound().is_some() && !solo;
      let tint = if dim {
        0x4f5660
      } else if view.side == Audition::A {
        BLUE
      } else {
        MINT
      };
      let bg = if dim {
        RAISED
      } else if view.side == Audition::A {
        0x273954
      } else {
        SELECTED
      };
      let line = if selected {
        TEXT
      } else if solo {
        MINT
      } else {
        bg
      };
      let title = format!(
        "{} · {} – {}",
        s.id,
        elapsed(s.span.start),
        elapsed(s.span.end().unwrap_or_default())
      );
      let id = s.id.clone();
      let mut cue = clickable(SharedString::from(format!("audio-block/{id}")), title)
        .absolute()
        .h_full()
        .w(px((b.width - 1.).max(1.)))
        .left(px(b.x))
        .overflow_hidden()
        .rounded(px(4.))
        .bg(rgb(bg))
        .border_1()
        .border_color(rgb(line))
        .hover(|c| c.border_color(rgb(tint)))
        .on_click(cx.listener(move |v, _, w, c| {
          v.apply(
            Action::MixerPanel {
              open: true,
              placement: Some(id.clone()),
            },
            w,
            c,
          )
        }));
      if let Some(w) = view.wave.tracks.get(&s.id)
        && b.width > 3.
      {
        cue = cue.child(b.wave(w, self.layout.width, tint));
      }
      if b.width > 18.
        && !s.envelope.is_empty()
        && let Ok(region) = view.project.sound_region(view.sequence, &s.id)
      {
        cue = cue.child(
          div()
            .absolute()
            .inset_0()
            .child(Curve::new(&region).graph(None, if dim { SOFT } else { AMBER })),
        );
      }
      let visible = (b.x + b.width).min(self.layout.width) - b.x.max(0.);
      if visible > 51. {
        cue = cue.child(
          strong(s.id.to_string(), if dim { SOFT } else { TEXT }, 10.)
            .absolute()
            .left(px(3. + (-b.x).max(0.)))
            .max_w(px(visible - 9.))
            .px(px(5.))
            .rounded(px(3.))
            .bg(rgba(0x101114d0)),
        );
      }
      row = row.child(cue);
    }
    row
  }
}
