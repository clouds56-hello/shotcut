use super::*;
use review_core::Alignment;
impl Review {
  pub(super) fn source_details(&self, id: &Id, cx: &mut Context<Self>) -> Div {
    let m = &self.model;
    let Ok(entry) = m.project.get(id) else {
      return column();
    };
    let (icon, label) = kind(&entry.object);
    let mut info =
      section()
        .child(heading(icon, label))
        .child(strong(entry.name.clone(), TEXT, 17.));
    if let Ok(Some(duration)) = m.project.duration(id) {
      info = info.child(field("Duration", seconds(duration)));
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
        info = info.child(detail(
          self.file_location(media.folder.as_ref(), &media.path),
        ));
        if let Some(folder) = &media.folder {
          info = info.child(field("Source folder", folder.to_string()));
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
            clip.span.start.sample_plus(m.current()).unwrap_or_default(),
            "clip-original",
            cx,
          ))
          .child(field("In", seconds(clip.span.start)))
          .child(field("Out", seconds(clip.span.end().unwrap_or_default())));
        if let Some(q) = clip.image_quality {
          info = info.child(field("Image quality", format!("{q} / 100")));
        }
        info = info.child(detail(clip.description.clone()));
        for (i, moment) in clip.moments.iter().enumerate() {
          let at = moment.at;
          info = info.child(
            clickable(("moment", i), moment.text.clone())
              .gap(px(6.))
              .py_1()
              .hover(|s| s.bg(rgb(HOVER)))
              .child(mono(seconds(at), MINT, 11.).flex_none())
              .child(txt(moment.text.clone(), TEXT, 12.))
              .on_click(cx.listener(move |v, _, w, c| v.apply(Action::Seek { at }, w, c))),
          );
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
                format!("{:.2}", channel.sample(m.current()).unwrap_or_default()),
                TEXT,
                11.,
              )),
          );
        }
      }
      _ => (),
    }
    let mut body = if matches!(entry.object, Object::Shot(_)) {
      self.take_details(id, m.current(), "FILMED INPUT".into(), cx)
    } else {
      column().flex_none().child(info)
    };
    if entry.object.stage().is_some() {
      body = body.child(self.scene_details(id, m.current(), None, cx));
    }
    let mut references = section().child(heading(Icon::Shot, "Used in project"));
    let uses = match &m.occurrences {
      Ok(uses) => uses,
      Err(err) => return body.child(references.child(detail(err.clone()))),
    };
    for (i, usage) in uses.iter().enumerate() {
      let sequence = usage.sequence.clone();
      let destination = m.label(&sequence);
      let matched = if m.duration() == Time::ZERO {
        None
      } else {
        usage.sequence_time(m.current()).ok().flatten()
      };
      let still = m.duration() == Time::ZERO;
      // A single source frame can occupy a long hold. Keep the reviewer's
      // exact place inside it when following the link back to this use.
      let parked = m.sequence.as_ref() == Some(&sequence)
        && usage
          .input_time(m.at)
          .ok()
          .flatten()
          .is_some_and(|time| still || time == m.current());
      let middle = || {
        usage
          .span
          .duration
          .portion(1, 2)
          .and_then(|offset| usage.span.start.plus(offset))
          .unwrap_or(usage.span.start)
      };
      let at = if parked {
        m.at
      } else if still {
        middle()
      } else {
        matched.unwrap_or(usage.span.start)
      };
      let time = if !usage.enabled {
        "Disabled"
      } else if parked {
        "Here"
      } else if still {
        "Middle"
      } else if matched.is_some() {
        "Match"
      } else {
        "Start"
      };
      let placement = usage.shot.as_ref().map(|_| usage.placement.clone());
      let layer = usage
        .shot
        .as_ref()
        .filter(|_| usage.post.is_none())
        .and_then(|shot| {
          let root = &m.project.shot(shot).ok()?.source;
          let obj = &m.project.get(root).ok()?.object;
          let layer = usage.layers.first()?;
          (obj.stage().is_some() && obj.layer(layer).is_some()).then(|| layer.clone())
        });
      let route = usage
        .layers
        .iter()
        .map(|i| i.as_str())
        .collect::<Vec<_>>()
        .join("  /  ");
      let grade = usage
        .grade
        .as_ref()
        .zip(usage.post.as_ref())
        .map(|(pass, owner)| crate::control::GradeTarget {
          owner: owner.clone(),
          pass: pass.clone(),
        });
      let name = if let (Some(pass), Some(owner)) = (&usage.grade, &usage.post) {
        format!("{} · {pass}", m.label(owner))
      } else {
        match (&usage.shot, &usage.post) {
          (Some(shot), Some(_)) => format!("{} · Overlay", m.label(shot)),
          (Some(shot), None) => m.label(shot),
          (None, Some(_)) => format!("Overlay · {}", usage.placement),
          _ => format!("Audio · {}", usage.placement),
        }
      };
      let name = if let Some(binding) = &usage.binding {
        format!("{binding} · {name}")
      } else {
        name
      };
      let thumb = match &usage.shot {
        _ if still || usage.binding.is_some() || !usage.clocks.is_empty() => {
          self.sample_thumbnail(&sequence, at, 52., 30.)
        }
        Some(id) => self.inspector_thumbnail(id, 52., 30.),
        None if usage.post.is_some() => self.inspector_thumbnail(id, 52., 30.),
        None => row()
          .w(px(52.))
          .h(px(30.))
          .justify_center()
          .bg(rgb(0x212f45))
          .rounded(px(4.))
          .child(Icon::Music.draw(BLUE, 17.)),
      };
      let thumb = if i == 0 {
        self.trace_control("first-use", div().flex_none().child(thumb))
      } else {
        thumb
      };
      references = references.child(
        clickable(
          ("use", i),
          if route.is_empty() {
            format!("Go to {destination} · {name} at {}", seconds(at))
          } else {
            format!("Go to {destination} · {name} · {route} at {}", seconds(at))
          },
        )
        .w_full()
        .py(px(5.))
        .gap_2()
        .hover(|s| s.bg(rgb(HOVER)))
        .child(thumb)
        .child(
          column()
            .flex_1()
            .child(row().gap_1().child(Icon::Video.draw(DIM, 11.)).child(txt(
              destination,
              SOFT,
              11.,
            )))
            .child(strong(name, TEXT, 12.))
            .when(!route.is_empty(), |c| c.child(txt(route, SOFT, 10.5)))
            .child(mono(
              format!("{time}  {}", seconds(at)),
              if (parked || matched.is_some()) && usage.enabled {
                MINT
              } else {
                SOFT
              },
              10.5,
            )),
        )
        .child(Icon::Arrow.draw(SOFT, 14.))
        .on_click(cx.listener(move |v, _, w, c| {
          v.apply(
            Action::Visit {
              grade: grade.clone(),
              sequence: sequence.clone(),
              at,
              placement: placement.clone(),
              layer: layer.clone(),
            },
            w,
            c,
          )
        })),
      );
    }
    if uses.is_empty() {
      references = references.child(detail("No placements in this project."));
    }
    body.child(references)
  }
}
