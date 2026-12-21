use super::*;
use crate::timeline::LayerStrip;
use crate::{
  preview::{ModelTile, Tile},
  timeline::{filmstrip, sequence_grid},
};

impl Review {
  pub(super) fn overlay_tracks(
    &self,
    height: f32,
    lane_height: f32,
    cx: &mut Context<Self>,
  ) -> impl IntoElement {
    gpui::uniform_list(
      "timeline-overlays",
      self.model.overlay_rows.len(),
      cx.processor(move |v, range: std::ops::Range<usize>, _, _| {
        range
          .map(|lane| v.input_lane(lane, lane_height, &v.model.overlay_rows[lane]))
          .collect::<Vec<_>>()
      }),
    )
    .track_scroll(&self.overlay_scroll)
    .w_full()
    .h(px(height))
    .flex_none()
  }

  pub(super) fn input_lane(&self, lane: usize, lane_height: f32, items: &[LayerStrip]) -> Div {
    let m = &self.model;
    let layout = self.layout;
    let total = m.total().as_seconds();
    let first_time = f64::from(layout.view.start) * total;
    let first = items.partition_point(|block| block.end.as_seconds() <= first_time);
    let reference = m.reference_only();
    let original = reference && m.archived_sequence().is_some();
    let project = m.sequence_project();
    let height = lane_height - 2.;
    let mut line = div()
      .relative()
      .w_full()
      .h(px(height))
      .rounded(px(4.))
      .bg(rgb(0x24252e))
      .overflow_hidden();
    for (i, block) in items.iter().enumerate().skip(first) {
      let left = layout.x((block.start.as_seconds() / total) as f32);
      if left >= layout.width {
        break;
      }
      let right = layout.x((block.end.as_seconds() / total) as f32);
      let x = left.max(0.);
      let width = (right.min(layout.width) - x - 1.).max(1.);
      let Ok(owner) = project.get(&block.owner) else {
        continue;
      };
      let Some(layer) = owner.object.layer(&block.layer) else {
        continue;
      };
      // A material can carry a moving picture on a reusable solid.
      // Show the actual texture clock in its lane, not the unpainted model.
      let input = layer
        .material
        .as_ref()
        .and_then(|m| m.texture.as_ref())
        .unwrap_or(&layer.source);
      let Ok(entry) = project.get(input) else {
        continue;
      };
      let stage = block.interval.and_then(|(layer, index)| {
        let tracks = &m.scene_lanes.as_ref()?.tracks;
        Some((tracks, tracks.layers.get(layer)?.intervals.get(index)?))
      });
      let visible = stage.is_none_or(|(_, part)| part.enabled)
        && layer.visible
        && (original || m.visibility.mask(project, &block.owner).visible(&layer.id));
      let selected = stage.is_some_and(|(tracks, part)| {
        m.inspected_cut()
          .is_some_and(|cut| cut.placement == tracks.routes[part.route].placement)
      }) && m
        .selected_part()
        .is_some_and(|(owner, id)| owner == &block.owner && id == &layer.id);
      let Ok(duration) = block.end.minus(block.start) else {
        continue;
      };
      let model = ModelTile::for_layer(project, &block.owner, layer);
      let scene_sample = |local: Time| {
        let (tracks, part) = stage?;
        let at = block.start.sample_plus(local).ok()?;
        tracks.sample(part, layer, at).ok()?
      };
      let timing_at = |local: Time| -> Option<review_core::Timing> {
        if stage.is_some() {
          Some(scene_sample(local)?.timing)
        } else {
          layer.timing(local).ok()
        }
      };
      let tile_at = |at: Time| -> Option<Tile> {
        if let Some(model) = &model {
          return Some(model.tile(reference, scene_sample(at)?.scene_at));
        }
        Some(Tile {
          reference,
          id: input.clone(),
          layer: None,
          time: Some(timing_at(at)?.input),
        })
      };
      let (glyph, label, still) = match &entry.object {
        Object::Title(title) => (Icon::Title, title.text.replace('\n', " · "), true),
        obj => (
          panels::kind(obj).0,
          entry.name.clone(),
          matches!(obj, Object::Media(m) if matches!(m.media, MediaKind::Image { .. })),
        ),
      };
      let still = model.as_ref().map_or(still, |instance| !instance.animated);
      let active = block.start <= m.at && m.at < block.end && m.source.is_none();
      let (accent, bg) = if !visible {
        (DIM, RAISED)
      } else if stage.is_some() {
        (
          if selected { MINT } else { BLUE },
          if selected { SELECTED } else { 0x263247 },
        )
      } else if m.sequence.as_ref() == Some(&block.owner) {
        (0xdbc1ff, 0x423654)
      } else {
        (0x9acca9, 0x2a403b)
      };
      let timing = active
        .then(|| m.at.sample_since(block.start).ok().and_then(timing_at))
        .flatten();
      let mut tip = format!(
        "{}  ·  {}  ·  {}  ·  {} – {}",
        owner.name,
        layer.id,
        label,
        seconds(block.start),
        seconds(block.end)
      );
      if let Some((tracks, part)) = stage {
        let route = &tracks.routes[part.route];
        tip.push_str(&format!(
          "  ·  {}  ·  {}  ·  {}",
          route.placement,
          count_label(part.keys.len(), "key"),
          count_label(part.bindings.len(), "binding")
        ));
      }
      let mut readout = timing.filter(|_| !still).map(input_label);
      if let Some((input, rate, _)) = &readout {
        tip.push_str(&format!("  ·  Playhead input {input}  ·  {rate}"));
      }
      let mut cell = div()
        .id(SharedString::from(format!(
          "{}-{lane}-{i}",
          if stage.is_some() { "scene" } else { "overlay" }
        )))
        .absolute()
        .left(px(x))
        .h(px(height))
        .w(px(width))
        .overflow_hidden()
        .rounded(px(4.))
        .bg(rgb(bg))
        .border_1()
        .border_color(rgb(if selected || active || width < 4. {
          accent
        } else {
          bg
        }))
        .tooltip(move |_, cx| cx.new(|_| icons::Tip(tip.clone().into())).into());
      let inner = (width - 2.).max(0.);
      let slot = (height - 4.) * 16. / 9.;
      let mut caption = 0. ..inner;
      if inner >= 20. {
        if still {
          let w = slot.min(if inner < 75. { inner } else { inner * 0.54 });
          // A still has no input clock. Reuse its library image on B
          // and keep A separate even for assets with the same ID.
          let tile = if let Some(model) = &model {
            model.tile(reference, layer.span.start)
          } else {
            Tile {
              reference,
              id: input.clone(),
              layer: None,
              time: reference.then_some(Time::ZERO),
            }
          };
          cell = cell.child(self.overlay_sample(tile, 0., w, height, visible));
          caption.start = w;
        } else {
          let start = x - left;
          let full = (right - left).max(1.);
          let frame = sequence_grid(m, reference);
          let detailed = frame.is_some_and(|step| {
            step.as_seconds() * f64::from(full) / duration.as_seconds() >= f64::from(slot)
          });
          let samples = filmstrip(
            block.start,
            duration,
            frame,
            full,
            slot,
            start..(start + inner),
          );
          if detailed {
            caption.end = 0.;
          }
          let mut named = false;
          for (offset, len, at) in samples {
            let a = (offset - start).max(0.);
            let b = (offset + len - start).min(inner);
            if b - a < 3. {
              continue;
            }
            if detailed {
              let Some(tile) = tile_at(at) else {
                continue;
              };
              let span = b - a;
              let show_name = !named && span >= slot + 88.;
              let room = if show_name {
                (span - slot).min(190.)
              } else if span > slot + 86. {
                80.
              } else {
                0.
              };
              let image_width = slot.min(span);
              let image_x = a + (span - image_width - room) * 0.5;
              cell = cell
                .child(
                  div()
                    .absolute()
                    .top_0()
                    .left(px(a))
                    .h(px(height - 2.))
                    .w(px((span - 1.).max(1.)))
                    .bg(rgba(0x10111470)),
                )
                .child(self.overlay_sample(tile, image_x, image_width, height, visible));
              if show_name {
                // In the frame grid the caption belongs to this picture.
                // The playhead may be several pictures farther along.
                readout = timing_at(at).map(input_label);
                caption = image_x + image_width..image_x + image_width + room;
                named = true;
              } else if room > 0.
                && let Some(sample) = timing_at(at)
              {
                cell = cell.child(
                  row()
                    .absolute()
                    .left(px(image_x + image_width + 6.))
                    .h(px(height - 2.))
                    .gap(px(3.))
                    .child(
                      (if sample.holding {
                        Icon::Pause
                      } else {
                        Icon::Clock
                      })
                      .draw(if sample.holding { AMBER } else { DIM }, 11.),
                    )
                    .child(mono(seconds(sample.input), SOFT, 10.)),
                );
              }
              continue;
            }
            if caption.start == 0. {
              caption.start = b;
            } else if a - caption.start < slot * 2.45 {
              continue;
            } else {
              caption.end = caption.end.min(a);
            }
            if let Some(tile) = tile_at(at) {
              cell = cell.child(self.overlay_sample(tile, a, b - a, height, visible));
            }
          }
        }
      }
      let room = caption.end - caption.start;
      if room >= 21. {
        let details = if room >= 92. && height >= 29. {
          readout
        } else {
          None
        };
        let color = if active && visible { TEXT } else { accent };
        let marked =
          stage.is_some_and(|(_, part)| !part.keys.is_empty() || !part.bindings.is_empty());
        let caption = column()
          .absolute()
          .left(px(caption.start))
          .justify_center()
          .h(px(height - if marked { 9. } else { 2. }))
          .w(px(room))
          .px(px(5.))
          .overflow_hidden()
          .child(
            row()
              .gap(px(4.))
              .h(px(14.))
              .child((if visible { glyph } else { Icon::Hidden }).draw(accent, 12.))
              .when(room >= 43., |r| r.child(txt(label, color, 11.5))),
          );
        cell = cell.child(if let Some((input, rate, tint)) = details {
          caption.child(
            row()
              .h(px(13.))
              .gap(px(7.))
              .child(mono(input, SOFT, 10.))
              .child(mono(rate, tint, 10.)),
          )
        } else {
          caption
        });
      } else if !visible && inner >= 17. {
        cell = cell.child(
          row()
            .absolute()
            .left(px(1.))
            .top(px(1.))
            .bg(rgb(PANEL))
            .rounded(px(3.))
            .p(px(2.))
            .child(Icon::Hidden.draw(SOFT, 12.)),
        );
      }
      if let Some((_, part)) = stage {
        cell = super::scene::marks(cell, part, layout, total, x, width, height);
      }
      line = line.child(cell);
    }
    div().h(px(lane_height)).w_full().child(line)
  }

  fn overlay_sample(&self, tile: Tile, x: f32, width: f32, height: f32, visible: bool) -> Div {
    let picture = row()
      .absolute()
      .left(px(x))
      .top(px(1.))
      .w(px((width - 1.).max(1.)))
      .h(px(height - 4.))
      .rounded(px(2.))
      .bg(rgb(DARK))
      .justify_center()
      .overflow_hidden()
      .when(!visible, |row| row.opacity(0.45));
    let picture = match self.preview.tile(&tile) {
      Some(Ok(sample)) => picture.child(monitor::still(sample.clone())),
      Some(Err(_)) => picture.child(Icon::Hidden.draw(AMBER, 14.)),
      None => picture.child(div().size_full()),
    };
    self.overlay_thumbnails.observe(tile, picture)
  }
}

fn input_label(v: review_core::Timing) -> (String, String, u32) {
  (
    seconds(v.input),
    retime::label(v),
    if v.holding { AMBER } else { TEXT },
  )
}
