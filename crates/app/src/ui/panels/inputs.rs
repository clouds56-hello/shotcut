mod selections;
mod uses;
use super::*;
use review_core::Alignment;
pub(super) use uses::UseList;
pub(super) fn readout_field(timing: Option<review_core::PanoramaReadout>) -> Div {
  let value = timing.map_or_else(
    || "Off".to_owned(),
    |v| format!("{:.2} → {:.2} ms", v.first_row_ms, v.last_row_ms),
  );
  field("Row correction", value)
}

pub(super) fn water_fields(panel: Div, fit: Option<review_core::WaterCalibration>) -> Div {
  let model = fit.unwrap_or_default();
  panel
    .child(field(
      "Water fit",
      if fit.is_some() {
        "Recording"
      } else {
        "Estimate"
      },
    ))
    .child(field(
      "Max angle F / R",
      format!(
        "{:.1}° / {:.1}°",
        model.front.limit().water_degrees - model.margin_degrees,
        model.rear.limit().water_degrees - model.margin_degrees
      ),
    ))
    .child(field(
      "Min. gap per side",
      format!("≈ {:.1}°", model.gap_degrees()),
    ))
}

pub(super) fn framing_margin(
  key: &'static str,
  label: &'static str,
  margins: Option<review_core::FrameMargins>,
  warning: u32,
) -> Stateful<Div> {
  let (text, color, hint) = if let Some(margins) = margins {
    let distances = [
      ("left", margins.left),
      ("top", margins.top),
      ("right", margins.right),
      ("bottom", margins.bottom),
    ];
    let (side, margin) = margins.nearest();
    let value = |v: f64| {
      if v > 0. && v < 0.1 {
        "<0.1".to_owned()
      } else if v < 10. {
        format!("{v:.1}")
      } else {
        format!("{v:.0}")
      }
    };
    let (text, color) = if margin < 0. {
      (format!("{} px past {side}", value(-margin)), warning)
    } else if matches!(key, "shot-guide-a" | "shot-guide-b") {
      (format!("{} px to {side}", value(margin)), MINT)
    } else {
      (
        if key == "source-margin" {
          "Inside image"
        } else {
          "Inside gate"
        }
        .to_owned(),
        MINT,
      )
    };
    let hint = format!(
      "{} · {}",
      if key == "source-margin" {
        "Gate in source pixels"
      } else {
        "Guide in output pixels"
      },
      distances
        .into_iter()
        .map(|(name, v)| format!("{name} {v:+.1}"))
        .collect::<Vec<_>>()
        .join("  ")
    );
    (text, color, hint)
  } else {
    (
      "No measurement".into(),
      DIM,
      "The guide is missing or could not be projected at this time".to_owned(),
    )
  };
  icons::hinted(row(), key, hint.clone())
    .aria_label(format!("{label} · {text}"))
    .aria_description(hint)
    .gap_1()
    .py(px(3.))
    .child(txt(label, SOFT, 12.))
    .child(space())
    .child(strong(text, color, 11.5))
}

impl Review {
  fn suggested_camera(
    &self,
    path: &review_core::CameraSuggestion,
    frame: &review_core::SuggestedFrame,
    cx: &mut Context<Self>,
  ) -> Div {
    let m = &self.model;
    let c = frame.camera;
    let center = [
      c.x / f64::from(frame.size.width) + 0.5,
      c.y / f64::from(frame.size.height) + 0.5,
    ];
    let gate = format!("{} × {}", frame.gate.width, frame.gate.height);
    let mut info = section()
      .child(
        row()
          .child(heading(Icon::Camera, "Suggested camera"))
          .child(space())
          .child(card("Preview", SOFT, HOVER)),
      )
      .when(m.viewpoints() == crate::model::Viewpoints::Film, |b| {
        b.child(self.clip_tabs(0., cx))
      })
      .when(!path.guides.is_empty(), |b| {
        b.child(framing_margin(
          "guide-margin",
          "Guide",
          frame.guide_margins_px,
          AMBER,
        ))
      })
      .when(frame.outside, |b| {
        b.child(framing_margin(
          "source-margin",
          "Image edge",
          Some(frame.source_margins_px),
          RED,
        ))
      })
      .child(field("Gate", gate))
      .child(field(
        "Center",
        format!("{:.1}%   {:.1}%", 100. * center[0], 100. * center[1]),
      ))
      .child(field(
        "Zoom · Roll",
        format!("{:.2}×   {:+.1}°", c.zoom, c.roll),
      ));
    // Keep nearby keys reachable without building thousands of UI elements.
    let keys = &path.keys;
    let index = keys.partition_point(|k| k.at <= frame.at);
    let first = index.saturating_sub(3).min(keys.len().saturating_sub(5));
    let last = (first + 5).min(keys.len());
    let count = if keys.len() <= 5 {
      format!(
        "{} {}",
        keys.len(),
        if keys.len() == 1 { "key" } else { "keys" }
      )
    } else {
      format!("{}–{} of {} keys", first + 1, last, keys.len())
    };
    info = info.child(
      row()
        .pt_1()
        .gap_1()
        .child(Icon::Animation.draw(BLUE, 14.))
        .child(strong(count, SOFT, 11.))
        .child(space())
        .child(txt("Clip time", DIM, 11.)),
    );
    for (i, k) in keys.iter().enumerate().take(last).skip(first) {
      let end = k.at == m.duration();
      let at = if end { m.last_frame() } else { k.at };
      let current = frame.at == at;
      let active = if end { current } else { index == i + 1 };
      let label = if end {
        "End".to_string()
      } else {
        seconds(k.at)
      };
      let to = if end {
        "last playable frame".to_string()
      } else {
        label.clone()
      };
      let tip = format!(
        "Go to {to} · center {:.1}% {:.1}% · {:.2}× · {:+.1}° · {:?}",
        k.center[0] * 100.,
        k.center[1] * 100.,
        k.zoom,
        k.roll,
        k.easing
      );
      info = info.child(
        clickable(("framing-key", i), tip)
          .px_1()
          .h(px(23.))
          .rounded(px(4.))
          .gap_1()
          .when(current, |b| b.bg(rgb(SELECTED)))
          .hover(|b| b.bg(rgb(HOVER)))
          .child(self.trace_control(
            format!("framing-key-{i}"),
            mono(
              label,
              if current {
                MINT
              } else if active {
                BLUE
              } else {
                SOFT
              },
              11.,
            ),
          ))
          .child(space())
          .child(mono(format!("{:.2}×  {:+.1}°", k.zoom, k.roll), TEXT, 11.))
          .on_click(cx.listener(move |v, _, w, c| v.apply(Action::seek(at), w, c))),
      );
    }
    info.when(!path.note.is_empty(), |b| {
      b.child(detail(path.note.clone()))
    })
  }

  fn related_inputs(&self, id: &Id, scope: Scope, cx: &mut Context<Self>) -> Div {
    let clips = scope == Scope::Clips;
    let (key, icon, what) = if clips {
      ("same-source", Icon::Filter, "clips from")
    } else {
      ("related-shots", Icon::Camera, "shots filming")
    };
    let selected =
      self.model.scope == scope && self.library.group(scope).selection.source.as_ref() == Some(id);
    let label = if selected {
      format!("Remove filter for {what} {}", self.model.label(id))
    } else {
      format!("Show {what} {}", self.model.label(id))
    };
    let id = id.clone();
    let button = super::icon(key, icon, label, selected)
      .size(px(23.))
      .on_click(cx.listener(move |v, _, w, c| {
        let mut selection = v.library.group(scope).selection.clone();
        let input = (!selected).then(|| id.clone());
        if clips {
          selection.original(input);
        } else {
          selection.source = input;
        }
        v.show_library = true;
        v.apply(Action::Scope { scope }, w, c);
        v.library.group_mut(scope).drawer = crate::library::Drawer::Closed;
        v.library.refine(scope, selection);
        if clips && !selected {
          v.library.center_selection(&v.model);
        }
        v.thumbnails(None);
        c.notify()
      }));
    self.trace_control(key, div().flex_none().child(button))
  }

  pub(super) fn source_details(&self, id: &Id, cx: &mut Context<Self>) -> Div {
    let m = &self.model;
    let shown = self.preview.monitor_slot(m);
    let Ok(entry) = m.project.get(id) else {
      return column();
    };
    let (icon, label) = kind(&entry.object);
    let mut header = row().child(heading(icon, label));
    if let Ok(uses) = &m.occurrences
      && !uses.is_empty()
    {
      let count = count_label(uses.len(), "use");
      header = header.child(space()).child(
        clickable("jump-uses", "Show where this input is used")
          .h(px(25.))
          .px_1()
          .gap_1()
          .rounded(px(4.))
          .hover(|s| s.bg(rgb(HOVER)))
          .child(self.trace_control("jump-uses", strong(count, BLUE, 11.)))
          .child(Icon::Down.draw(BLUE, 12.))
          .on_click(cx.listener(|v, _, _, c| v.show_uses(false, c))),
      );
    }
    let parent = match &entry.object {
      Object::Clip(clip) => &clip.source,
      _ => id,
    };
    if !self.files.open {
      let clips = parent != id && self.library.clip_inputs.contains_key(parent);
      let shots = self.library.shot_inputs.contains(id);
      if (clips || shots) && !m.occurrences.as_ref().is_ok_and(|rows| !rows.is_empty()) {
        header = header.child(space());
      }
      if clips {
        header = header.child(self.related_inputs(parent, Scope::Clips, cx));
      }
      if shots {
        header = header.child(self.related_inputs(id, Scope::Shots, cx));
      }
    }
    let mut info = section()
      .child(header)
      .child(strong(entry.name.clone(), TEXT, 17.));
    if let Ok(Some(duration)) = m.project.duration(id) {
      info = info.child(field("Duration", seconds(duration)));
    }
    if !self.files.open
      && let Some(ranges) = self.library.clip_inputs.get(id)
    {
      info = info.child(self.selection_rows(id, ranges, shown, cx));
    }
    match &entry.object {
      Object::Geometry(g) => {
        info = info
          .child(field("Shape", g.label()))
          .child(field("Triangles", g.triangle_count().to_string()));
        if let review_core::Geometry::Indexed { vertices, .. } = g.as_ref() {
          info = info.child(field("Vertices", vertices.len().to_string()));
        }
        info = info.child(detail(
          "Studio lighting for inspection. Materials belong to each scene instance.",
        ));
      }
      Object::Title(title) => {
        let [r, g, b, a] = title.color.map(|v| (v * 255.).round() as u8);
        info = info
          .child(
            detail(title.text.clone())
              .p_2()
              .rounded(px(5.))
              .bg(rgb(RAISED))
              .text_color(rgb(TEXT)),
          )
          .child(field(
            "Canvas",
            format!("{} × {}", title.size.width, title.size.height),
          ))
          .child(field("Font", title.font.clone()))
          .child(field("Maximum size", format!("{} px", title.font_size)))
          .child(field(
            "Alignment",
            match title.align {
              Alignment::Left => "Left",
              Alignment::Center => "Center",
              Alignment::Right => "Right",
            },
          ))
          .child(field("Tracking", format!("{} px", title.tracking)))
          .child(field("Line height", format!("{}×", title.line_height)))
          .child(field("Color", format!("#{r:02X}{g:02X}{b:02X}{a:02X}")));
      }
      Object::Media(media) => {
        if let Some(folder) = &media.folder {
          info = info.child(
            row()
              .gap_2()
              .child(Icon::Folder.draw(SOFT, 14.))
              .child(strong(self.folder_label(folder), TEXT, 12.)),
          );
          if self.folders.locations.directory(folder).is_none() {
            info = info.child(txt("Disconnected", AMBER, 11.));
          }
        }
        if let MediaKind::Frames(frames) = &media.media {
          let size = frames.size;
          let step = frames.frame_duration;
          info = info
            .child(field("Size", format!("{} × {}", size.width, size.height)))
            .child(field(
              "Rate",
              format!("{} fps", sequences::frame_rate(step)),
            ))
            .child(field(
              "Frame length",
              format!("{}/{} s", step.ticks(), step.scale()),
            ))
            .child(field("PNG files", frames.members.len().to_string()));
          if let Some(name) = review_core::NumberedPng::parse(&media.path) {
            info = info.child(field(
              "Range",
              format!(
                "#{}–{}",
                name.number(0).unwrap(),
                name.number(frames.members.len() - 1).unwrap()
              ),
            ));
          }
        } else {
          info = info.child(detail(media.path.clone()));
        }
        if let MediaKind::Lut3d { cube } = media.media {
          let label = |[x, y, z]: [f32; 3]| format!("{x}  {y}  {z}");
          info = info
            .child(field("Lattice", format!("{}³", cube.edge)))
            .child(field("Input min", label(cube.min)))
            .child(field("Input max", label(cube.max)))
            .child(detail("Left · Reference colors\nRight · Full strength"))
            .child(self.table_encoding(id, cx));
        }
        if let MediaKind::Image { size } | MediaKind::Video { size, .. } = media.media {
          info = info.child(field("Size", format!("{} × {}", size.width, size.height)));
        }
        if let MediaKind::Panorama {
          eye_size,
          frame_duration,
          ..
        } = media.media
        {
          info = info
            .child(field("Dual fisheye", format!("2 × {eye_size}²")))
            .child(field(
              "Frame rate",
              format!("{:.3} fps", 1. / frame_duration.as_seconds()),
            ));
          info = info.child(readout_field(media.media.panorama_readout()));
          if let Some(pass) = media.media.panorama_tracking() {
            info = info
              .child(field(
                "Person tracking",
                format!("{:.1} s", pass.span.duration.as_seconds()),
              ))
              .child(detail("Click a person to follow · Drag to look around"));
          }
          if let Some(fit) = media.media.water_calibration() {
            info = water_fields(info, Some(fit));
          }
        }
        let identity = match &media.identity {
          Some(stamp) if stamp.sha256.is_some() => "Sample + full",
          Some(_) => "Sample",
          None => "None",
        };
        info = info.child(field("Saved digest", identity));
        if self.files.open && self.show_library {
          info = info.child(self.file_details(id, media, cx));
        } else if self.preview.thumbs.get(id).is_some_and(|r| r.is_err())
          || self.source_wave.error.is_some()
          || self.files.link(id).is_some_and(|link| link.state.offline())
        {
          info = info.child(self.locate_file(cx));
        }
      }
      Object::Clip(clip) => {
        info = info
          .child(self.link(
            &clip.source,
            clip.span.start.sample_plus(shown).unwrap_or_default(),
            "clip-original",
            cx,
          ))
          .child(field(
            "In – Out",
            format!(
              "{} – {}",
              seconds(clip.span.start),
              seconds(clip.span.end().unwrap_or_default())
            ),
          ));
        if let Some(q) = clip.image_quality {
          info = info.child(field("Image quality", format!("{q} / 100")));
        }
      }
      Object::Animation(a) => {
        for (i, channel) in a.channels.iter().enumerate() {
          let color = plots::channel_color(i);
          info = info.child(
            row()
              .h(px(24.))
              .child(Icon::Animation.draw(color, 14.))
              .child(txt(
                format!("  {}", plots::channel_name(channel)),
                SOFT,
                12.,
              ))
              .child(space())
              .child(mono(
                format!("{:.2}", channel.sample(shown).unwrap_or_default()),
                TEXT,
                11.,
              )),
          );
        }
      }
      _ => (),
    }
    if m.project.frame_sequence(id).is_some()
      || m
        .reference
        .as_ref()
        .is_some_and(|a| a.project.frame_sequence(id).is_some())
    {
      for (side, label, accent) in [
        (true, "A · Frame", BLUE),
        (
          false,
          if m.reference.is_some() {
            "B · Frame"
          } else {
            "Frame"
          },
          MINT,
        ),
      ] {
        if let Some(frame) = self.preview.shown_member(m, side) {
          info = info
            .child(field(label, format!("#{}", frame.number)))
            .child(detail(frame.path).text_color(rgb(accent)));
        } else if !side && let Some((first, _)) = m.project.frame_sequence(id) {
          info = info.child(detail(format!("Starts at {first}")));
        }
      }
    }
    let mut body = if matches!(entry.object, Object::Shot(_)) {
      self.take_details(id, shown, info, cx)
    } else {
      column().flex_none().child(info)
    };
    if let Some(path) = m.suggestion()
      && let Ok(frame) = m.project.camera_suggestion_at(id, shown, None)
    {
      body = body.child(self.suggested_camera(path, &frame, cx));
    }
    if let Object::Clip(clip) = &entry.object
      && (!clip.description.is_empty() || !clip.moments.is_empty())
    {
      let mut notes = section().child(heading(Icon::Shot, "Selection notes"));
      notes = notes.child(detail(clip.description.clone()));
      for (i, moment) in clip.moments.iter().enumerate() {
        let at = moment.at;
        notes = notes.child(
          clickable(("moment", i), moment.text.clone())
            .gap(px(6.))
            .py_1()
            .hover(|s| s.bg(rgb(HOVER)))
            .child(mono(seconds(at), MINT, 11.).flex_none())
            .child(txt(moment.text.clone(), TEXT, 12.))
            .on_click(cx.listener(move |v, _, w, c| v.apply(Action::seek(at), w, c))),
        );
      }

      body = body.child(notes);
    }
    if entry.object.stage().is_some() {
      body = body.child(self.scene_details(id, shown, None, cx));
    } else if (m.view_mode() != Mode::Camera || m.selected_part().is_some())
      && matches!(&entry.object, Object::Clip(_))
      && let Some(film) = m.project.filmed_input(id)
      && let Ok(at) = film.shot_at(shown)
    {
      let title = self.take_title(film.id, at, format!("Shot · {}", seconds(at)), cx);
      body = body.child(self.take_details(film.id, at, title, cx));
    }
    body.child(self.use_details(id, entry, shown, cx))
  }
}
