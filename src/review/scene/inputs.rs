//! The source readout follows each placement's clock, including loops and holds.
//! Return small identities to the socket. Keep snapshots in the recipe.
use super::layers::measured;
use super::view::{info, line};
use super::*;
use crate::render::clock::{input_frame, recording_ms};

/// Use the same input categories for a Program hit and the shot board.
/// A single pinned PNG and a still on the primary track are both stills.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::review) enum InputKind {
  Video,
  Still,
  Frames,
  Animation,
  Text,
  Light,
  Solid,
  Sequence,
  Missing,
}

impl InputKind {
  pub(in crate::review) fn clip(clip: &Clip) -> Self {
    if clip.image_sha256.is_some() {
      Self::Still
    } else {
      Self::Video
    }
  }

  pub(in crate::review) fn of(source: &Source, clip: Option<&Clip>) -> Self {
    match source {
      Source::Clip { .. } => clip.map(Self::clip).unwrap_or(Self::Missing),
      Source::Frames { files, .. } if files.len() == 1 => Self::Still,
      Source::Frames { .. } => Self::Frames,
      Source::Animation { .. } => Self::Animation,
      Source::Sequence { .. } => Self::Sequence,
      Source::Solid { .. } => Self::Solid,
      Source::Light { .. } => Self::Light,
      Source::Text { .. } => Self::Text,
    }
  }

  pub(in crate::review) fn label(self) -> &'static str {
    match self {
      Self::Video => "Video",
      Self::Still => "Still",
      Self::Frames => "Frames",
      Self::Animation => "Mesh",
      Self::Text => "Text",
      Self::Light => "Light",
      Self::Solid => "Solid",
      Self::Sequence => "Sequence",
      Self::Missing => "Missing",
    }
  }
}

fn frames(source: &Source, ms: f64) -> Option<(usize, usize, u64)> {
  let (count, fps) = match source {
    Source::Animation { animation: a } => (a.frames, a.fps as u64),
    Source::Frames { files, fps } => (files.len(), u64::from(*fps)),
    _ => return None,
  };
  Some((input_frame(ms, fps, count), count, fps))
}

pub(super) fn png(source: &Source, ms: f64) -> Option<(usize, &str)> {
  let Source::Frames { files, fps } = source else {
    return None;
  };
  let index = input_frame(ms, u64::from(*fps), files.len());
  Some((index, files.get(index)?))
}

pub(super) fn clip<'a>(source: &Source, clips: &HashMap<&str, &'a Clip>) -> Option<&'a Clip> {
  if let Source::Clip { clip_id } = source {
    clips.get(clip_id.as_str()).copied()
  } else {
    None
  }
}

impl Review {
  pub(super) fn primary_clip(&self) -> Option<&Clip> {
    let (_, point) = self.monitor_point()?;
    self.visible.get(point.row).map(|key| self.clip_at(*key))
  }

  pub(super) fn source_identity(
    &self,
    source: &Source,
    ms: f64,
    clips: &HashMap<&str, &Clip>,
  ) -> Value {
    let mut item = match source {
      Source::Clip { clip_id } => {
        let mut source = json!({"kind":"clip","clip_id":clip_id});
        if let Some(clip) = clips.get(clip_id.as_str()) {
          if clip.image_sha256.is_some() {
            source["still"] = true.into();
          } else {
            source["recording_ms"] = json!(recording_ms(clip.start_ms, clip.end_ms, ms) as u64);
          }
        }
        source
      }
      Source::Sequence { snapshot: s } => {
        let head = self.drafts.book.head_revision(&s.sequence_id);
        json!({"kind":"sequence","sequence_id":s.sequence_id,"revision":s.revision,"head":head,
          "dirty":self.drafts.book.dirty(&s.sequence_id),"changed":head.map(|r|r!=s.revision)})
      }
      Source::Animation { animation: a } => {
        json!({"kind":"animation","motion_id":a.id,"label":a.label,
        "strengths":a.strengths,"hidden":a.hidden,"solo":a.solo})
      }
      Source::Frames { files, .. } => {
        json!({"kind":"frames","still":files.len()==1,"sha256":png(source,ms).map(|(_,hash)|hash)})
      }
      Source::Text { text, .. } => json!({"kind":"text","text":text}),
      Source::Solid { .. } => json!({"kind":"solid"}),
      Source::Light { .. } => json!({"kind":"light"}),
    };
    if let Some((index, count, fps)) = frames(source, ms) {
      item["frame_index"] = json!(index);
      item["frames"] = json!(count);
      item["fps"] = json!(fps);
    }
    item
  }

  pub(super) fn input_duration(&self, p: &Placement) -> Option<u64> {
    match &p.source {
      Source::Light { .. } | Source::Solid { .. } | Source::Text { .. } => None,
      Source::Clip { .. } => {
        let clip = &self.library.clips[self.layer_clip_row(&p.source)?];
        Some(clip.end_ms - clip.start_ms)
      }
      Source::Sequence { .. } => {
        // Only a nested cut needs the full set of bindings. Cache its
        // duration until an edit, including when the inspector is closed.
        let mut durations = self.tape.layers.duration.borrow_mut();
        if let Some(&n) = durations.get(&p.id) {
          return Some(n);
        }
        let clips = self
          .library
          .clips
          .iter()
          .map(|c| (c.segment_id.as_str(), c))
          .collect();
        let duration = p.source.duration(&clips).ok()?;
        durations.insert(p.id.clone(), duration);
        Some(duration)
      }
      _ => p.source.duration(&HashMap::new()).ok(),
    }
  }

  pub(super) fn input_line(&self, p: &Placement, at: u64, cx: &Context<Self>) -> Option<Div> {
    let ms = p.time.source_ms(p.local(at)?, self.input_duration(p)?);
    let hold = self.layer_hold(p);
    let held = hold.is_some_and(|h| at >= h.start_ms);
    let color = if held { GOLD } else { MUTED };
    let mut label = format!(
      "{}  {}",
      if held { "Held" } else { "Input" },
      format_time(ms as u64)
    );
    if let Some((index, count, _)) = frames(&p.source, ms) {
      label.push_str(&format!("  ·  {}/{count}", index + 1))
    }
    let clip = self
      .layer_clip_row(&p.source)
      .map(|i| (i, &self.library.clips[i]));
    // A held PNG has a placement duration, but no moving input clock.
    let mut row = if matches!(&p.source, Source::Frames { files, .. } if files.len()==1)
      || clip.is_some_and(|(_, c)| c.image_sha256.is_some())
    {
      let duration = format_time(p.end_ms - p.start_ms);
      line().child(info(format!("Still duration  {duration}")).text_color(rgb(MUTED)))
    } else if let Some((_, file)) = clip {
      let clock = recording_ms(file.start_ms, file.end_ms, ms);
      line().h(px(35.)).child(
        div()
          .flex()
          .flex_col()
          .min_w(px(0.))
          .flex_1()
          .line_height(px(15.))
          .text_size(px(11.))
          .child(div().truncate().text_color(rgb(color)).child(label))
          .child(
            div()
              .truncate()
              .child(format!("File    {}", format_time(clock as u64))),
          ),
      )
    } else {
      line().child(info(label).text_color(rgb(color)))
    };
    if let Some(asset) = p.source.asset()
      && let Some(stage) = self.tape.recipe.scene.as_ref()
    {
      let count = stage.use_count(asset);
      let shown = self.studio.panels.pool
        && self
          .browsed_input()
          .is_some_and(|id| stage.placed_asset(id) == Ok(asset));
      if count > 1 || shown {
        let tip = if shown {
          "Return to the previous Media Pool view    Esc".to_string()
        } else {
          format!("Find all {count} layer placements using this input in the current sequence")
        };
        let button = icon_button("scene-input-uses", Icon::Reuse, shown, tip);
        let id = p.id.clone();
        row = row.child(
          measured(self, "scene-input-uses", button).on_click(cx.listener(move |v, _, w, cx| {
            if shown {
              let _ = v.return_from_lookup(w, cx);
            } else {
              let result = v.browse_input(&id, w, cx);
              v.finish_navigation(result, w, cx);
            }
          })),
        );
      }
    }
    if let Some(h) = hold {
      let jump = icon_button(
        "scene-hold",
        Icon::HoldFrame,
        held,
        format!("Go to the first held frame\n{}", h.description()),
      );
      row = row.child(measured(self, "scene-hold", jump).on_click(cx.listener(
        move |v, _, _, cx| {
          v.seek_tape(h.start_ms, 0., cx);
          let mut viewport = v.projected_viewport();
          if viewport.zoomed() && !viewport.pinned() {
            viewport.center(h.start_ms);
            v.set_tape_window(viewport, cx);
          }
        },
      )));
    }
    if let Some((index, digest)) = png(&p.source, ms) {
      let busy = self.exporting_png;
      let copy = icon_button(
        "scene-export-png",
        if busy { Icon::Pending } else { Icon::Export },
        false,
        if busy {
          "Saving a copy of the original PNG…".to_owned()
        } else {
          format!(
            "Save a copy of input PNG {} in Artwork and show it in Finder",
            index + 1
          )
        },
      );
      let (id, digest) = (p.id.clone(), digest.to_owned());
      row = row.child(measured(self, "scene-export-png", copy).when(!busy, |b| {
        b.on_click(
          cx.listener(move |v, _, _, cx| v.export_png(id.clone(), digest.clone(), index, cx)),
        )
      }));
    }
    if matches!(&p.source, Source::Animation { .. }) {
      let id = p.id.clone();
      let inspect = self.animation_inspection_button("scene-animation", &id);
      row = row.child(
        measured(self, "scene-animation", inspect).on_click(cx.listener(move |v, _, w, cx| {
          if let Err(error) = v.inspect_animation(&id, w, cx) {
            v.tape.layers.error = Some(error);
            cx.notify()
          }
        })),
      );
    }
    if let Some((i, c)) = clip {
      if self.can_match_layer_file() && c.image_sha256.is_none() {
        let placement = p.id.clone();
        let file = icon_button(
          "scene-match-file",
          Icon::MatchFile,
          false,
          format!("Show this layer frame in {}", c.recording_tip()),
        );
        row = row.child(
          measured(self, "scene-match-file", file).on_click(cx.listener(move |v, _, w, cx| {
            let result = v.match_layer_file(&placement, cx);
            v.finish_navigation(result, w, cx);
          })),
        );
      }
      let find = icon_button(
        "scene-find",
        Icon::Locate,
        false,
        "Find this clip in Media Pool",
      );
      row = row.child(measured(self, "scene-find", find).on_click(cx.listener(
        move |v, _, _, cx| {
          if let Err(e) = v.reveal_pool_clip(i, studio::Destination::Clips, cx) {
            v.tape.layers.error = Some(e)
          }
          cx.notify()
        },
      )));
    }
    Some(row)
  }

  // Capture the frame from the displayed input line before seeking or
  // switching tabs can change it. Never expose the backing file to Finder.
  fn export_png(&mut self, id: String, digest: String, index: usize, cx: &mut Context<Self>) {
    if self.exporting_png {
      return;
    }
    self.exporting_png = true;
    let root = self.clips_dir.clone();
    let task =
      cx.background_spawn(
        async move { crate::scene::assets::export_png(&root, &digest, &id, index) },
      );
    cx.spawn(async move |view, cx| {
      let result = task.await;
      let _ = view.update(cx, |v, cx| {
        v.exporting_png = false;
        match result {
          Ok(path) if !v.offscreen => cx.reveal_path(&path),
          Ok(_) => (),
          Err(e) => v.tape.layers.error = Some(format!("Cannot export the input PNG. {e}")),
        }
        cx.notify();
      });
    })
    .detach();
    cx.notify();
  }

  pub(super) fn revision_update(&self, p: &Placement, cx: &Context<Self>) -> Option<Div> {
    let Source::Sequence { snapshot: s } = &p.source else {
      return None;
    };
    let id = p.id.clone();
    let source = s.sequence_id.clone();
    let Some(revision) = self.drafts.book.head_revision(&source) else {
      return Some(line().child(info("Source offline · using pin").text_color(rgb(MUTED))));
    };
    let state = if self.drafts.book.dirty(&source) {
      "Draft"
    } else {
      "Head"
    };
    let label = format!("{state} r{revision}");
    let key = source.clone();
    let open = icon_button(
      "scene-origin",
      Icon::OpenVersion,
      false,
      format!("Open {source} in its own tab. Keep this pin."),
    );
    let current = s.revision == revision;
    let mut row = line()
      .child(
        info(if current {
          format!("{label} · in sync")
        } else {
          label.clone()
        })
        .text_color(rgb(if current { MUTED } else { 0xf5bd79 })),
      )
      .child(
        measured(self, "scene-origin", open).on_click(cx.listener(move |v, _, _, cx| {
          if let Err(e) = v.open_sequence(&key, false, cx) {
            v.tape.layers.error = Some(e)
          }
          cx.notify()
        })),
      );
    if !current {
      let preview = self.tape.layers.pin_preview.as_ref().filter(|p| p.id == id);
      let active = preview.is_some_and(|p| p.revision == revision);
      let stale = preview.is_some() && !active;
      let preview_id = id.clone();
      let button = icon_button(
        "scene-preview-pin",
        Icon::DualViewer,
        active,
        if active {
          "Close pin preview".to_owned()
        } else {
          format!(
            "Compare {label} with pin r{} in this composition",
            s.revision
          )
        },
      );
      row = row.child(
        measured(self, "scene-preview-pin", button).on_click(cx.listener(move |v, _, _, cx| {
          if active {
            v.compare_layer(None, cx)
          } else if let Err(error) = v.preview_pin(&preview_id, revision, cx) {
            v.tape.layers.error = Some(error);
            cx.notify()
          }
        })),
      );
      let can_replace = self.can_trim() && !stale;
      let pin = icon_button(
        "scene-repin",
        Icon::Refresh,
        false,
        if stale {
          format!("Preview {label} before updating the pin")
        } else {
          format!("Replace pin r{} with {label} in this edit", s.revision)
        },
      );
      row = row.child(
        measured(self, "scene-repin", pin)
          .when(!can_replace, |b| b.opacity(0.45).cursor_default())
          .when(can_replace, |b| {
            b.on_click(cx.listener(move |v, _, _, cx| {
              if v.drafts.book.head_revision(&source) != Some(revision) {
                v.tape.layers.error = Some("The source changed. Check its latest revision.".into());
                cx.notify();
                return;
              }
              match v.drafts.book.pinned(&v.clips_dir, &source, Some(revision)) {
                Ok(pin) => v.scene_change(
                  Change::Patch {
                    id: id.clone(),
                    patch: json!({"source":{"kind":"sequence","snapshot":pin}}),
                  },
                  cx,
                ),
                Err(error) => {
                  v.tape.layers.error = Some(error);
                  cx.notify()
                }
              }
            }))
          }),
      );
    }
    Some(row)
  }
}
