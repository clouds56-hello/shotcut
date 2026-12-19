//! A layer is a reference, not a retained V1 source interval. A pinned
//! sequence can refer to footage that never appears in its parent's trim.
use super::*;

impl Review {
  pub(in crate::review::projects) fn open_linked_layer(
    &mut self,
    target: LayerTarget,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.can_navigate_project()?;
    let id = target.sequence_id.as_str();
    let placement = target.placement_id.as_str();
    let clip_id = target.clip_id.as_str();
    let guard = target.if_usage.as_deref();
    if self.preview.is_some() {
      return Err("Open a layer from Clips or Files.".into());
    }
    let clip = if self.files.active() {
      if self.files.has_form() {
        return Err("Finish the clip form first.".into());
      }
      &self.library.clips[self.linked_index(clip_id)?]
    } else {
      self
        .current()
        .filter(|clip| clip.segment_id == clip_id)
        .ok_or("The selected source clip changed. Read the current clip again.")?
    };
    let stale = "The layer reference changed. Read the current uses again.";
    let usage = self
      .library_uses
      .layers(clip)
      .iter()
      .find(|l| l.sequence_id == id && l.placement == placement)
      .filter(|l| guard.is_none_or(|key| key == l.usage_id))
      .ok_or(stale)?
      .clone();
    self.prepare_sequence(id, false, true, cx)?;
    // Resolve again on the working tape, before leaving Files or Clips or
    // dismissing a parked historical preview. Never trust a cached row.
    let tape = self.working_tape(id).ok_or(stale)?;
    let stage = tape.recipe.scene.as_deref().ok_or(stale)?;
    let track = stage
      .tracks
      .iter()
      .find(|t| t.id == usage.track)
      .ok_or(stale)?;
    let (current, inputs) = track
      .at(usage.start_ms)
      .and_then(|p| LayerUse::link(id, track, p))
      .ok_or(stale)?;
    if current != usage || !inputs.contains(&clip_id) {
      return Err(stale.into());
    }
    let time = target.tape_ms.unwrap_or(usage.start_ms);
    if !(usage.start_ms..usage.end_ms).contains(&time) {
      return Err("Choose a time inside this layer.".into());
    }
    if time >= tape.duration() {
      return Err("Layer time is beyond the end of the cut.".into());
    }
    if self.tabs[id].comparison.active() {
      return Err("Close the cut comparison before opening this layer.".into());
    }
    if self.tabs[id].tape.historical.is_some() {
      self.resume_history(id, cx)?;
    }
    let layers = &mut self
      .tabs
      .get_mut(id)
      .expect("prepared layer target")
      .tape
      .layers;
    layers.clear_pair();
    layers.filter = Default::default();
    layers.confirm_visibility = false;
    layers.picker = Default::default();
    self.show_match(id, time, View::Program, cx);
    self.select_timeline(cx);
    self.select_layer(usage.placement, window, cx);
    Ok(())
  }
}

impl LayerUse {
  pub(super) fn action(&self, clip_id: &str, tape_ms: Option<u64>) -> Action {
    Action::OpenLayer(LayerTarget {
      sequence_id: self.sequence_id.clone(),
      placement_id: self.placement.clone(),
      clip_id: clip_id.to_owned(),
      if_usage: Some(self.usage_id.clone()),
      tape_ms,
    })
  }

  pub(in crate::review) fn destination(&self) -> String {
    format!("{} · {}", self.sequence_id, self.placement)
  }

  pub(in crate::review) fn row(
    &self,
    index: usize,
    clip_ids: &[String],
    view: &Review,
    entity: &Entity<Review>,
  ) -> Option<Stateful<Div>> {
    let clip_id = clip_ids.first()?;
    let matched = view
      .file_layer_match()
      .filter(|(link, _, _)| *link == self)
      .map(|(_, _, at)| at);
    let action = self.action(clip_id, matched);
    let entity = entity.downgrade();
    let name = self.destination();
    let interval = format!(
      "{} – {}",
      format_time(self.start_ms),
      format_time(self.end_ms)
    );
    let visibility = if self.hidden { "Hidden · " } else { "" };
    let kind = self.pin.as_ref().map_or_else(
      || {
        if view.files.active() {
          clip_id.to_owned()
        } else {
          "Layer".to_owned()
        }
      },
      |pin| {
        if view.files.active() && clip_ids.len() > 1 {
          format!("Pin r{} · {} clips", pin.revision, clip_ids.len())
        } else {
          format!("Pin r{}", pin.revision)
        }
      },
    );
    let source = self.pin.as_ref().map_or_else(
      || format!("Clip {clip_id}"),
      |p| {
        let mut names = clip_ids[..clip_ids.len().min(5)].join(", ");
        if clip_ids.len() > 5 {
          names.push('…')
        }
        format!("Referenced by {} r{}\n{}", p.sequence_id, p.revision, names)
      },
    );
    let verb = matched.map_or_else(
      || "Open".into(),
      |ms| format!("Return at {} to", format_time(ms)),
    );
    let tip = format!(
      "{verb} {name} on track {}\n{visibility}{source}\nTimeline {interval}",
      self.track
    );
    let kind = if let Some(at) = matched {
      format!("Return · {}", format_time(at))
    } else {
      format!("{visibility}{kind} · {}", format_time(self.start_ms))
    };
    let accent = if self.hidden { MUTED } else { USED };
    let button = div()
      .id(("library-layer-use", index))
      .role(gpui::Role::Button)
      .aria_label(tip.clone())
      .tooltip(hint(tip))
      .cursor_pointer()
      .flex()
      .items_center()
      .gap_1()
      .bg(rgb(if matched.is_some() { 0x243c56 } else { RAISED }))
      .hover(|s| s.bg(rgb(BORDER)))
      .rounded(px(3.))
      .px_2()
      .py_1()
      .h(px(48.))
      .flex_none()
      .child(Icon::Layers.glyph(accent))
      .child(
        div()
          .flex_1()
          .min_w(px(0.))
          .flex()
          .flex_col()
          .child(div().truncate().child(name))
          .child(
            div()
              .truncate()
              .text_color(rgb(accent))
              .text_size(px(11.))
              .child(kind),
          ),
      )
      .child(Icon::MatchTimeline.glyph(accent))
      .on_click(move |_, w, cx| {
        let _ = entity.update(cx, |v, cx| v.navigate_project(action.clone(), w, cx));
      });
    #[cfg(feature = "visual-tests")]
    let button = button.when(index == 0, |b| {
      b.relative()
        .child(view.measure_monitor("library-layer-use"))
    });
    Some(button)
  }
}
