//! The cards above are an index. Every lane here has the same linear time
//! axis. Retain the original time origin for keys, layers and audio.
use super::*;
use crate::review::filmstrip::{FrameGrid, Tile, placeholder};
use crate::session::TimelineThumbnails;
use gpui::{PathBuilder, point, rgba};
use scrub::KeyBand;

fn label(name: &'static str, height: f32, color: u32) -> Div {
  div()
    .flex_none()
    .h(px(height))
    .w(px(lanes::GUTTER))
    .flex()
    .items_center()
    .pl(px(8.))
    .text_size(px(11.))
    .text_color(rgb(color))
    .child(name)
}

// A narrow segment needs an identity even when the label would collapse
// to an ellipsis. Use the first shot number, as on the cards above it.
fn chapter_caption(title: &str, first: usize, width: f32) -> Option<String> {
  let number = format!("{first:02}");
  let needed = (number.len() * 7 + 5) as f32;
  let approximate: f32 = title
    .chars()
    .take(8)
    .map(|c| if c.is_ascii() { 6. } else { 11. })
    .sum();
  if width >= 46. || width >= approximate + 8. {
    Some(title.to_string())
  } else {
    (width >= needed).then_some(number)
  }
}

fn marks(times: Vec<(u64, bool)>, span: Range<u64>, at: u64) -> Div {
  let size = (span.end - span.start) as f32;
  div().size_full().bg(rgb(0x201f2b)).child(
    canvas(
      |_, _, _| (),
      move |rect, _, w, _| {
        let cy = rect.center().y;
        let mut line = PathBuilder::stroke(px(1.));
        line.move_to(point(rect.left(), cy));
        line.line_to(point(rect.right(), cy));
        if let Ok(path) = line.build() {
          w.paint_path(path, rgba(0xc8acee4a))
        }
        for (scene, color) in [(true, 0xc4a9f8), (false, GOLD)] {
          let mut points = PathBuilder::fill();
          let mut last = None;
          for &(time, world) in &times {
            if scene != world || !span.contains(&time) {
              continue;
            }
            let x = rect.left()
              + (rect.size.width * ((time - span.start) as f32 / size))
                .clamp(px(0.), rect.size.width);
            if last.is_some_and(|p| x - p < px(2.)) {
              continue;
            }
            last = Some(x);
            let r = if time == at { px(6.) } else { px(4.) };
            points.move_to(point(x, cy - r));
            points.line_to(point(x + r, cy));
            points.line_to(point(x, cy + r));
            points.line_to(point(x - r, cy));
            points.close();
          }
          if last.is_some()
            && let Ok(path) = points.build()
          {
            w.paint_path(path, rgb(color))
          }
        }
      },
    )
    .size_full(),
  )
}

impl Review {
  // Use the same progressive source strip and retimed sample positions as
  // Tracks. Opening a shot must not launch a Program render for every tile.
  fn primary_strip(
    &self,
    f: &Focus,
    width: f32,
    height: f32,
    window: &Window,
    cx: &Context<Self>,
  ) -> Div {
    let mode = self.studio.tracks.thumbnails;
    let entry = &self.tape.map.entries()[f.row];
    let clip = self.clip_at(entry.index);
    let strip = div()
      .relative()
      .size_full()
      .overflow_hidden()
      .bg(rgb(0x162639));
    if mode == TimelineThumbnails::None {
      return strip
        .flex()
        .items_center()
        .pl_2()
        .text_size(px(11.))
        .text_color(rgb(TEXT))
        .child(clip.input_title().to_owned());
    }
    let source = self.source_dir.as_deref();
    let span = f.span.clone();
    let at = entry.source_at(span.start + (span.end - span.start) / 2);
    let poster = self
      .thumbnails
      .primary_frame(source, clip, at, window, cx)
      .ok();
    if clip.image_sha256.is_some() {
      let w = (height * 16. / 9. + 108.).min(width);
      return strip
        .flex()
        .items_center()
        .child(timeline::still_strip(poster, w, height, true).flex_none())
        .when(width > w + 36., |s| {
          s.child(
            div()
              .min_w(px(0.))
              .truncate()
              .text_size(px(11.))
              .text_color(rgb(0x9acbff))
              .child(clip.input_title().to_owned()),
          )
        });
    }
    let view = Viewport::interval(self.tape.duration(), span.clone());
    let mut grid = FrameGrid::new(view, width, crate::thumbnails::CLIP_THUMBNAILS);
    let cell = height * 16. / 9.;
    let tiles = if mode == TimelineThumbnails::HeadTail {
      grid.head_tail(span, |t| entry.source_at(t), width, cell)
    } else {
      grid
        .tiles(span, |t| entry.source_at(t), cell)
        .unwrap_or_default()
    };
    let frames = self.thumbnails.timeline_strip(
      source,
      clip,
      tiles.len(),
      |i| tiles[i].source_ms,
      window,
      cx,
    );
    strip.children(
      Tile::display(tiles, frames, poster.as_ref()).map(|(tile, image)| {
        let w = (tile.width - 1.).max(1.);
        let body = match image {
          Ok(frame) => overview::tape_image(frame, w, height),
          Err(reason) => placeholder(reason, w, height),
        };
        body.absolute().top_0().left(px(tile.left))
      }),
    )
  }

  // A chapter that returns later in the film gets another interval.
  // Leave gaps for untitled shots, at exactly their duration on the ruler.
  pub(super) fn shot_chapters(&self, focus: &Focus, width: f32, cx: &Context<Self>) -> Option<Div> {
    let outline = self.program_outline();
    if outline.shots.iter().all(|shot| shot.chapter.is_empty()) {
      return None;
    }
    let duration = self.tape.duration().max(1) as f32;
    let x = |ms: u64| (ms as f32 / duration * width).round();
    let mut spans = div()
      .relative()
      .flex_1()
      .h(px(21.))
      .bg(rgb(0x13181d))
      .overflow_hidden();
    for range in outline.shots.chunk_by(|a, b| a.chapter == b.chapter) {
      let first = &range[0];
      let last = &range[range.len() - 1];
      let row = first.number - 1;
      let here = (row..last.number).contains(&focus.row);
      let left = x(first.start_ms);
      let w = x(last.end_ms) - left;
      if first.chapter.is_empty() || w < 1. {
        continue;
      }
      let range_label = if first.number == last.number {
        format!("Shot {:02}", first.number)
      } else {
        format!("Shots {:02}–{:02}", first.number, last.number)
      };
      let tip = format!(
        "{}   ·   {range_label}\n{}  –  {}\nGo to chapter start",
        first.chapter,
        playhead::format(first.start_ms),
        playhead::format(last.end_ms)
      );
      let chapter = div()
        .id(("shot-chapter", row))
        .absolute()
        .left(px(left))
        .w(px(w))
        .h_full()
        .flex()
        .items_center()
        .overflow_hidden()
        .bg(rgb(if here { 0x243c3e } else { 0x202831 }))
        .border_l_1()
        .border_color(rgb(GOLD))
        .cursor_pointer()
        .role(gpui::Role::Button)
        .aria_label(tip.clone())
        .tooltip(hint(tip))
        .hover(|d| d.bg(rgb(SELECTED)))
        .children(
          chapter_caption(&first.chapter, first.number, w).map(|caption| {
            div()
              .truncate()
              .px(px(if w < 46. { 2. } else { 5. }))
              .text_size(px(11.))
              .text_color(rgb(if here { ACCENT } else { TEXT }))
              .child(caption)
          }),
        )
        .on_click(cx.listener(move |v, _, window, cx| v.visit_shot(row, false, window, cx)));
      #[cfg(feature = "visual-tests")]
      let chapter = chapter.child(self.measure_monitor(&format!("shot-chapter-{}", first.number)));
      spans = spans.child(chapter);
    }
    Some(
      div()
        .flex()
        .flex_none()
        .child(label("Chapters", 21., GOLD))
        .child(spans),
    )
  }

  fn shot_timing_bar(&self, focus: &Focus, width: f32) -> Div {
    let outline = self.program_outline();
    let duration = self.tape.duration().max(1) as f32;
    let x = |ms: u64| (ms as f32 / duration * width).round();
    let mut last = 0.;
    div()
      .relative()
      .size_full()
      .bg(rgb(0x1b252e))
      .overflow_hidden()
      .children(outline.shots.iter().enumerate().filter_map(|(row, shot)| {
        let start = x(shot.start_ms);
        let end = x(shot.end_ms);
        let current = row == focus.row;
        if end - last < 1. && !current {
          return None;
        }
        last = end;
        let w = (end - start).max(1.);
        let section =
          !shot.chapter.is_empty() && (row == 0 || outline.shots[row - 1].chapter != shot.chapter);
        let color = if current {
          0x3a817e
        } else if row % 2 == 0 {
          0x354c63
        } else {
          0x283d50
        };
        Some(
          div()
            .absolute()
            .left(px(start))
            .h_full()
            .w(px(w))
            .overflow_hidden()
            .flex()
            .items_center()
            .bg(rgb(color))
            .border_l_1()
            .border_color(rgb(if section { GOLD } else { BASE }))
            .when(w >= if shot.number >= 100 { 25. } else { 19. }, |d| {
              d.child(
                div()
                  .pl(px(3.))
                  .truncate()
                  .text_size(px(10.))
                  .text_color(rgb(TEXT))
                  .child(if w < 60. {
                    format!("{:02}", shot.number)
                  } else {
                    format!("{:02}   {}", shot.number, shot.title)
                  }),
              )
            }),
        )
      }))
  }

  fn shot_sound(&self, f: &Focus, width: f32) -> Div {
    let tape = &self.tape.map;
    let timing = tape.timing();
    let viewport = Viewport::interval(tape.duration_ms(), f.span.clone());
    let visible = tape.visible_entries(f.span.start, f.span.end);
    div()
      .relative()
      .size_full()
      .overflow_hidden()
      .bg(rgb(0x122521))
      .children(visible.filter_map(|i| {
        let entry = &tape.entries()[i];
        let span = timing.placement_range(i);
        let output = span.start.max(f.span.start)..span.end.min(f.span.end);
        if output.is_empty() {
          return None;
        }
        let left = viewport.fraction(output.start) as f32 * width;
        let w = viewport.fraction(output.end) as f32 * width - left;
        let audio = self.displayed_audio(entry.index);
        let (interval, clock) = if timing.retimed(i) {
          (output.clone(), Some((timing.clone(), i)))
        } else {
          (entry.visible_source(output.clone())?, None)
        };
        Some(
          self
            .waveform_lane(
              entry.index,
              interval,
              waveforms::Lane::Tape {
                selected: i == f.row,
                width: w,
                gain: audio.amplitude(),
                fades: Some((audio.fades(timing, i), output)),
                timing: clock,
              },
            )
            .absolute()
            .left(px(left))
            .h_full()
            .w(px(w)),
        )
      }))
  }

  pub(super) fn shot_lanes(
    &self,
    f: &Focus,
    width: f32,
    local: bool,
    compact: bool,
    window: &Window,
    cx: &Context<Self>,
  ) -> Div {
    let span = if local {
      f.span.clone()
    } else {
      0..self.tape.duration()
    };
    let duration = span.end - span.start;
    let pos = self.tape_position().clamp(span.start, span.end) - span.start;
    let view = Viewport::fit(duration);
    let mut names = div().flex_none().flex().flex_col().child(
      div()
        .flex_none()
        .h(px(lanes::RULER))
        .w(px(lanes::GUTTER))
        .flex()
        .items_center()
        .text_size(px(11.))
        .text_color(rgb(MUTED))
        .child(self.playback_ruler_button(cx)),
    );
    let mut body = div()
      .relative()
      .flex_1()
      .min_w(px(0.))
      .overflow_hidden()
      .flex()
      .flex_col()
      .child(
        div()
          .relative()
          .h(px(lanes::RULER))
          .child(ruler::ruler(view, width, pos, None, None)),
      );
    let mut lane = |name, color, height, content: Div| {
      names = std::mem::replace(&mut names, div()).child(label(name, height, color));
      body = std::mem::replace(&mut body, div()).child(
        div()
          .relative()
          .flex_none()
          .h(px(height))
          .overflow_hidden()
          .child(content),
      );
    };
    let mut bands = Vec::new();
    let mut top = lanes::RULER;
    if local {
      let height = if compact { 32. } else { 46. };
      top += height;
      let hidden = self.primary_hidden_in_monitor();
      lane(
        if hidden {
          "V1 · Hidden"
        } else {
          "V1 · Source"
        },
        0x9acbff,
        height,
        self
          .primary_strip(f, width, height, window, cx)
          .when(hidden, |d| d.opacity(0.48)),
      );
    } else {
      lane("Shots", ACCENT, 21., self.shot_timing_bar(f, width));
    }
    let mut keys: Vec<_> = self
      .scene_camera_keys()
      .iter()
      .filter(|k| span.contains(&k.time_ms))
      .map(|k| (k.time_ms, true))
      .collect();
    for row in if local {
      f.row..f.row + 1
    } else {
      0..self.visible.len()
    } {
      keys.extend(
        self
          .shot_key_times(row, studio::Section::Camera)
          .into_iter()
          .map(|at| (at, false)),
      );
    }
    keys.sort_unstable();
    // A source crop can animate inside an independently moving scene.
    // Keep distinct clocks on separate rows in detail, including their
    // empty spans, so the viewer stays steady across cuts.
    let effects = &self.tape.recipe.shots;
    let scene = !self.scene_camera_keys().is_empty();
    let source = effects.values().any(|s| s.camera.is_some());
    if local && scene && source {
      let (world, v1) = keys.into_iter().partition::<Vec<_>, _>(|&(_, world)| world);
      for (name, color, times) in [("V1 cam", GOLD, v1), ("Scene cam", 0xceb3f7, world)] {
        bands.push(KeyBand::new(top, 19., &times, &span));
        top += 19.;
        let track = marks(times, span.clone(), span.start + pos);
        #[cfg(feature = "visual-tests")]
        let track = track.child(self.measure_monitor(if name == "V1 cam" {
          "shot-v1-keys"
        } else {
          "shot-camera-keys"
        }));
        lane(name, color, 19., track);
      }
    } else if scene || source {
      if local {
        bands.push(KeyBand::new(top, 19., &keys, &span));
        top += 19.;
      }
      let track = marks(keys, span.clone(), span.start + pos);
      #[cfg(feature = "visual-tests")]
      let track = track.child(self.measure_monitor("shot-camera-keys"));
      lane("Camera", if scene { 0xceb3f7 } else { GOLD }, 19., track)
    }
    if local {
      let speed: Vec<_> = self
        .shot_key_times(f.row, studio::Section::Speed)
        .into_iter()
        .map(|t| (t, false))
        .collect();
      if effects.values().any(|s| !s.speed.keyframes.is_empty()) {
        bands.push(KeyBand::new(top, 18., &speed, &span));
        let track = marks(speed, span.clone(), span.start + pos);
        #[cfg(feature = "visual-tests")]
        let track = track.child(self.measure_monitor("shot-speed-keys"));
        lane("Speed", SPEED, 18., track)
      }
      if !self.waveforms.hidden {
        lane(
          "A1 · Clips",
          0x8bd9ae,
          if compact { 17. } else { 24. },
          self.shot_sound(f, width),
        )
      }
    }
    if let Some(music) = self.music.lane(span.clone(), self.tape.duration()) {
      lane(
        "A2 · Music",
        0xd4baff,
        if compact { 20. } else { 28. },
        music.size_full(),
      );
    }
    let x = px((view.fraction(pos) as f32 * width).min(width - 1.));
    div().flex_none().flex().child(names).child(
      body
        .child(
          div()
            .absolute()
            .top_0()
            .bottom_0()
            .left(x)
            .w(px(1.5))
            .bg(rgb(PLAYHEAD)),
        )
        .child(
          div()
            .absolute()
            .top_0()
            .left(x - px(3.))
            .w(px(7.))
            .h(px(6.))
            .bg(rgb(PLAYHEAD)),
        )
        .children(self.shot_hover(&span, width, local))
        .child(self.seek_surface(span, bands, cx)),
    )
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn small_chapters_keep_a_readable_title_or_a_shot_number() {
    assert_eq!(chapter_caption("Exit", 23, 34.).as_deref(), Some("Exit"));
    assert_eq!(chapter_caption("The end", 111, 29.).as_deref(), Some("111"));
    assert_eq!(chapter_caption("Opening", 2, 22.).as_deref(), Some("02"));
    assert!(chapter_caption("Opening", 1, 7.).is_none());
  }
}
