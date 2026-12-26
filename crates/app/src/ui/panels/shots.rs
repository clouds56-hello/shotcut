use super::switches::LayerButtons;
use super::*;
use crate::model::{LayerEdge, LayerSample, PartList};
use review_core::{Content, Effect, Layer, Motion, Picture, Projection};

struct LayerRow<'a> {
  owner: &'a Id,
  layer: &'a Layer,
  clock: LayerSample,
  z: Option<f64>,
  opacity: f64,
  focus: Option<String>,
  tree: Option<(Time, usize)>,
  buttons: LayerButtons<'a>,
}

pub(super) fn opacity_field(authored: f64, now: f64) -> Div {
  let percent = |v: f64| format!("{:.1}%", v * 100.);
  let value = if percent(authored) == percent(now) {
    percent(now)
  } else {
    format!("{} → {}", percent(authored), percent(now))
  };
  field("Opacity", value)
}

fn placement_opacity(value: f64) -> String {
  let n = value * 100.;
  if n > 0. && n < 1. {
    "Opacity <1%".into()
  } else if n > 99. && n < 100. {
    "Opacity >99%".into()
  } else {
    format!("Opacity {n:.0}%")
  }
}

fn post_value(name: &'static str, v: &review_core::Scalar, value: String) -> Div {
  let count = v.keys().len();
  if count == 0 {
    field(name, value)
  } else {
    field(format!("{name} · {count} keys"), value)
  }
}

fn blend_field(layer: &Layer) -> Option<Div> {
  (layer.blend != review_core::BlendMode::Normal
    || layer.blend_space != review_core::BlendSpace::Linear)
    .then(|| {
      field(
        "Blend",
        match layer.blend {
          review_core::BlendMode::Erase => "Erase · Alpha".to_owned(),
          mode => format!("{mode:?} · {}", layer.blend_space.label()),
        },
      )
    })
}

impl Review {
  pub(super) fn scene_details(
    &self,
    scene: &Id,
    at: Time,
    picture: Option<&Picture>,
    cx: &mut Context<Self>,
  ) -> Div {
    let m = &self.model;
    let mut body = section();
    let project = self.preview.shown_project(m);
    let Ok(entry) = project.get(scene) else {
      return body;
    };
    let illumination = entry.object.lighting();
    let Some(s) = entry.object.stage() else {
      return body;
    };
    let sample = m
      .sample_performance(project, self.preview.monitor_slot(m))
      .filter(|x| x.matches(scene, at));
    let pose = match sample.map_or_else(|| project.scene_pose(scene, at), |s| s.pose()) {
      Ok(pose) => pose,
      Err(e) => return body.child(detail(e.to_string())),
    };
    let Some(list) = m.part_list_in(project, scene) else {
      return body;
    };
    let motion = self.rig_details(s, &pose, list, cx);
    body = body.px(px(9.)).child(
      row()
        .gap_1()
        .child(
          if !s.layers.is_empty() && m.source.is_none() && !m.reference_only() {
            row()
              .h(px(31.))
              .gap_1()
              .child(self.scene_button("scene-track-toggle", scene, true, cx))
              .child(strong("Layers", TEXT, 12.))
          } else {
            heading(Icon::Layers, "Layers")
          },
        )
        .child(space())
        .child(txt("Preview only", SOFT, 10.5))
        .when(!s.rig.is_empty() && !s.layers.is_empty(), |r| {
          r.child(self.scene_jump(SceneSection::Layers, SceneSection::Motion, cx))
        })
        .when(illumination.is_some_and(|l| !l.lights.is_empty()), |r| {
          r.child(self.scene_jump(SceneSection::Layers, SceneSection::Lighting, cx))
        })
        .child(self.hierarchy_button(scene, list, cx)),
    );
    // Both orders address the same pose slots. Animated depth never
    // reorders controls under the pointer.
    let mask = m.visibility.mask(project, scene);
    let draw = |i: usize, part: Option<crate::model::PartRow<'_>>, cx: &mut Context<Self>| {
      let layer = &s.layers[i];
      let sample = &pose.layers[i];
      let clock = LayerSample::new(layer.span, at, m.step());
      let expanded = m
        .expanded_layer
        .as_ref()
        .is_some_and(|(owner, key)| owner == scene && *key == layer.id);
      let members = part
        .filter(|row| row.part.descendants > 0)
        .map(|row| row.part.descendants + 1);
      let line = self.layer_row(
        LayerRow {
          owner: scene,
          buttons: LayerButtons::new(scene, layer, members, &mask),
          layer,
          clock,
          tree: part.map(|p| (at, p.part.descendants)),
          z: Some(sample.world.z),
          opacity: sample.opacity,
          focus: picture.filter(|p| p.camera.lens.is_some()).map(|p| {
            let depth = p
              .camera
              .point_depth(sample.world.position(), s.size, p.size);
            if depth.behind_eye() {
              return if illumination.is_some() {
                "Center behind eye".into()
              } else {
                "Behind camera".into()
              };
            }
            let Some(radius) = depth.blur_radius_px else {
              return "No lens reading".into();
            };
            let label = if expanded || illumination.is_some() {
              "Center"
            } else {
              "Blur radius"
            };
            format!("{label} {} px", crate::ui::resolution::radius_label(radius))
          }),
        },
        cx,
      );
      let line = match part {
        Some(item) => self.part_row(scene, item, line, cx),
        None => line,
      };
      if expanded {
        let spatial = illumination
          .and_then(|_| project.get(&layer.source).ok())
          .map(|e| &e.object);
        let input_at = layer.timing(clock.local).map_or(layer.offset, |t| t.input);
        let mut readout = column()
          .flex_none()
          .child(opacity_field(layer.opacity, sample.opacity));
        if let Some(blend) = blend_field(layer) {
          readout = readout.child(blend);
        }
        if let Some(mesh) = &sample.mesh {
          readout = readout.child(
            row()
              .w_full()
              .child(txt("Grid", SOFT, 11.))
              .child(space())
              .child(mono(
                format!(
                  "{} × {}    {:.1}%",
                  mesh.columns,
                  mesh.rows,
                  mesh.amount * 100.
                ),
                0x77d7ff,
                11.,
              )),
          );
        }
        self.detail_scroll().expanded(
          line,
          column()
            .flex_none()
            .when(members.is_some(), |c| {
              c.child(LayerButtons::new(scene, layer, None, &mask).root(self, cx))
            })
            .children(self.instance_controls(scene, &layer.id, clock, cx))
            .child(self.trace_control("layer-surface", readout))
            .when_some(spatial, |c, input| {
              c.child(self.instance_input(layer, input, input_at, cx))
            })
            .when_some(list.selected_group(), |c, selected| {
              c.child(self.attachment_reading(scene, selected, cx))
            })
            .child(self.pose_details(s, sample, &pose, spatial, cx))
            .when(matches!(spatial, Some(Object::Geometry(_))), |c| {
              c.child(self.material_details(layer, input_at, cx))
            }),
        )
      } else {
        line
      }
    };
    body = if list.tree && list.mixed() {
      let expanded = m
        .expanded_layer
        .as_ref()
        .is_some_and(|(owner, _)| owner == scene);
      let order_time = self.detail_scroll().order_time(scene, at, expanded);
      let (primary, remaining) = list.input_rows(project, s, order_time);
      body
        .children(primary.into_iter().map(|i| draw(i, None, cx)))
        .when(!remaining.is_empty(), |body| {
          body.child(
            row()
              .h(px(23.))
              .gap_1()
              .child(txt("Other layers", SOFT, 11.))
              .child(div().flex_1().h(px(1.)).bg(rgb(EDGE))),
          )
        })
        .children(remaining.into_iter().map(|i| draw(i, None, cx)))
    } else if list.tree {
      body.children(
        list
          .rows()
          .map(|part| draw(part.part.index, Some(part), cx)),
      )
    } else {
      body.children((0..s.layers.len()).rev().map(|i| draw(i, None, cx)))
    };
    let scroll = self.detail_scroll();
    let body = scroll.section(SceneSection::Layers.key().into(), body);
    let motion = column()
      .flex_none()
      .child(scroll.section(SceneSection::Motion.key().into(), motion))
      .when_some(illumination, |c, lights| {
        c.child(scroll.section(
          SceneSection::Lighting.key().into(),
          self.lighting_details(scene, lights, at, cx),
        ))
      });
    // Show composed inputs before lengthy parameter lists. Rigs made
    // entirely of drawings keep their motion readings at the top.
    let (first, second) = if list.composed(project) {
      (body, motion)
    } else {
      (motion, body)
    };
    column().flex_none().child(first).child(second)
  }

  fn post_details(
    &self,
    owner: &Id,
    post: &[Effect],
    at: Time,
    is_sequence: bool,
    cx: &mut Context<Self>,
  ) -> Div {
    let heading_text = if is_sequence {
      "Sequence output"
    } else {
      "Shot output"
    };
    let mut current = post
      .iter()
      .filter(|effect| {
        effect
          .overlay()
          .is_none_or(|layer| layer.span.local(at).ok().flatten().is_some())
      })
      .peekable();
    if current.peek().is_none() {
      return div();
    }
    let mut effects = section().child(heading(
      if is_sequence {
        Icon::Video
      } else {
        Icon::Layers
      },
      heading_text,
    ));
    if self.model.view_mode() != Mode::Camera {
      effects = effects.child(txt("Visible in Camera", BLUE, 11.));
    }
    let project = self.preview.shown_project(&self.model);
    let mask = self.model.visibility.mask(project, owner);
    for effect in current {
      effects = effects.child(match effect {
        Effect::Grade { id, grade } => self.grade_row(owner, id, grade, at, cx),
        Effect::Exposure { stops } => {
          post_value("Exposure", stops, format!("{:+.2} EV", stops.at(at)))
        }
        Effect::Saturation { amount } => post_value(
          "Saturation",
          amount,
          format!("{:.0}%", amount.at(at) * 100.),
        ),
        Effect::Contrast { amount } => {
          post_value("Contrast", amount, format!("{:.0}%", amount.at(at) * 100.))
        }
        Effect::Blur { sigma } => {
          post_value("Gaussian blur", sigma, format!("{:.2} px", sigma.at(at)))
        }
        Effect::Overlay { layer } => {
          let clock = LayerSample::new(layer.span, at, self.model.step());
          let line = self.layer_row(
            LayerRow {
              owner,
              buttons: LayerButtons::new(owner, layer, None, &mask),
              layer,
              clock,
              z: None,
              opacity: project
                .layer_at(layer, clock.local)
                .map_or(layer.opacity, |(_, value, _)| value),
              focus: None,
              tree: None,
            },
            cx,
          );
          if let Some(controls) = self.instance_controls(owner, &layer.id, clock, cx) {
            column().flex_none().child(line).child(controls)
          } else {
            line
          }
        }
      });
    }
    effects
  }

  fn layer_row(&self, row_data: LayerRow<'_>, cx: &mut Context<Self>) -> Div {
    let m = &self.model;
    let LayerRow {
      owner,
      layer,
      clock,
      z,
      opacity,
      focus,
      buttons,
      tree,
    } = row_data;
    let project = self.preview.shown_project(m);
    let branch = tree.filter(|(_, n)| *n > 0);
    let nested = z
      .and_then(|_| PartList::stage_layers(project, &layer.source))
      .filter(|_| branch.is_none());
    let portrait = nested.is_some() || branch.is_some();
    let key = (owner.clone(), layer.id.clone());
    let element = |role: &str| SharedString::from(format!("{role}-{owner}-{}", layer.id));
    let mut line = row().flex_none().gap(px(3.)).h(px(if nested.is_some() {
      54.
    } else if branch.is_some() {
      46.
    } else if focus.is_some() {
      28.
    } else {
      38.
    }));
    let name = crate::model::label_in(project, &layer.source);
    let label = if z.is_some() {
      crate::model::part_label(project, &layer.id, &layer.source, layer.name.as_deref())
    } else {
      layer.name.clone().unwrap_or_else(|| name.clone())
    };
    let source = layer.source.clone();
    let active = layer.visible && clock.edge.is_none();
    let timing = layer.timing(clock.local).ok();
    let source_time = timing.map_or(layer.offset, |t| t.input);
    let mapped = !layer.time_map.is_empty();
    let opened = m.expanded_layer.as_ref() == Some(&key);
    let show_input =
      active && (mapped || opened) && project.duration(&layer.source).ok().flatten().is_some();
    let inline = matches!(layer.motion, Some(Motion::Inline { .. }));
    let depth = if active {
      z.map_or_else(
        || {
          format!(
            "{:.2}–{:.2}s",
            layer.span.start.as_seconds(),
            layer.span.end().unwrap_or_default().as_seconds()
          )
        },
        |value| format!("Z {}", monitor::signed_z(value)),
      )
    } else if !layer.visible {
      "Disabled".into()
    } else if clock.edge == Some(LayerEdge::Entry) {
      format!("From {}", seconds(layer.span.start))
    } else {
      format!("To {}", seconds(layer.span.end().unwrap_or(clock.at)))
    };
    let readout = row()
      .gap_1()
      .when_some(branch, |line, (_, count)| {
        line.child(txt(count_label(count + 1, "part"), BLUE, 10.5).flex_none())
      })
      .when_some(nested, |line, count| {
        if active && opacity < 1. {
          line.child(txt(placement_opacity(opacity), AMBER, 10.5).flex_none())
        } else if active {
          line.child(txt(count_label(count, "layer"), BLUE, 10.5).flex_none())
        } else {
          line
        }
      })
      .when(!portrait || !active || focus.is_some(), |line| {
        line.child(mono(depth, DIM, 10.))
      })
      .when(active && inline, |el| {
        el.child(Icon::Animation.draw(MINT, 11.))
      })
      .when_some(
        timing.filter(|_| active && mapped && !opened && z.is_some()),
        |el, t| el.child(mono(retime::label(t), AMBER, 10.)),
      );
    let (readout, annotation) = match focus {
      Some(value) => (
        None,
        Some(
          readout
            .pl(px(4.))
            .h(px(15.))
            .when(active, |r| r.child(space()).child(mono(value, SOFT, 10.))),
        ),
      ),
      None => (Some(readout), None),
    };
    let driven = layer.controls.is_some() && !m.reference_only();
    let photographed = nested.and_then(|_| {
      let scene = project.input_scene(&source)?;
      (scene != &source).then_some(scene)
    });
    let open = |inside: Option<&Id>| {
      if driven {
        Action::InspectPerformance {
          owner: owner.clone(),
          layer: layer.id.clone(),
          source: source.clone(),
          inside: inside.cloned(),
          at: clock.at,
        }
      } else {
        let at = inside
          .and_then(|_| project.scene_time(&source, source_time).ok())
          .unwrap_or(source_time);
        Action::InspectInput {
          id: inside.unwrap_or(&source).clone(),
          at,
        }
      }
    };
    let inspect = open(None);
    let pose = Action::LayerDetails {
      placement: None,
      scene: owner.clone(),
      layer: (!opened).then(|| layer.id.clone()),
    };
    let hint = format!(
      "{} pose for {label}    {owner} / {}",
      if opened { "Collapse" } else { "Inspect" },
      layer.id
    );
    if z.is_some() && tree.is_none() {
      line = line.child(
        picture_button(
          cx,
          element("disclose"),
          if opened { Icon::Down } else { Icon::Arrow },
          hint.clone(),
          opened,
          pose.clone(),
        )
        .size(px(18.)),
      );
    }
    let tile = if let Some((at, _)) = branch {
      self.detail_tile(Tile::branch(owner, &layer.id, at), 40., 40.)
    } else if nested.is_some() {
      // Sample the entire placed scene, including its control overrides,
      // without cropping to the shot. Disabled inputs remain inspectable.
      self.detail_tile(Tile::branch(owner, &layer.id, clock.at), 48., 48.)
    } else if let Some(model) = ModelTile::for_layer(project, owner, layer) {
      self.detail_tile(model.tile(false, clock.at), 34., 22.)
    } else if show_input {
      self.sample_thumbnail(&layer.source, source_time, 34., 22.)
    } else {
      self.inspector_thumbnail(&layer.source, 34., 22.)
    };
    let tile = if opened {
      self.trace_control("selected-input", div().flex_none().child(tile))
    } else {
      tile
    };
    let tile = if portrait {
      self.trace_control(
        format!("portrait-{}", layer.id),
        div().flex_none().child(tile),
      )
    } else {
      tile
    };
    let tip = if let Some(scene) = photographed {
      let scene = crate::model::label_in(project, scene);
      format!("Open {scene} before framing and effects")
    } else if driven {
      format!("Open {name} with this layer's motion")
    } else if branch.is_some() {
      format!("Open root artwork · {name}")
    } else if let Some(count) = nested {
      format!("Open {name} · {}", count_label(count, "layer"))
    } else {
      format!("Open {name}")
    };
    let tip = match clock.edge {
      Some(LayerEdge::Entry) => format!("{tip} · Entry at {}", seconds(clock.at)),
      Some(LayerEdge::Exit) => format!("{tip} · Last sample at {}", seconds(clock.at)),
      None if nested.is_some() && active && opacity < 1. => {
        format!("{tip} · {}", placement_opacity(opacity))
      }
      None => tip,
    };
    let input = open(photographed);
    line = line.child(
      clickable(element("layer"), format!("{tip}    {owner} / {}", layer.id))
        .flex_none()
        .rounded(px(4.))
        .hover(|s| s.bg(rgb(HOVER)))
        .child(tile)
        .on_click(cx.listener(move |v, _, w, c| v.apply_displayed(input.clone(), w, c))),
    );
    let (action, tip) = if z.is_some() {
      (pose, hint)
    } else {
      (inspect, tip)
    };
    let color = if (!active && branch.is_none()) || !buttons.state.shown() {
      DIM
    } else if opened {
      MINT
    } else {
      TEXT
    };
    let toggle = clickable(element("pose"), tip)
      .w_full()
      .min_w_0()
      .h_full()
      .rounded(px(4.))
      .px(px(2.))
      .when(opened, |b| b.bg(rgb(SELECTED)))
      .hover(|s| s.bg(rgb(HOVER)))
      .child(
        column()
          .flex_1()
          .min_w_0()
          .child(txt(label, color, 12.))
          .children(readout),
      )
      .on_click(cx.listener(move |v, _, w, c| v.apply_displayed(action.clone(), w, c)));
    line = line.child(self.trace_control(
      format!("pose-{owner}-{}", layer.id),
      div().min_w_0().flex_1().h_full().child(toggle),
    ));
    if photographed.is_some() {
      let camera = picture_button(
        cx,
        element("film"),
        Icon::Camera,
        format!("Open the framing and effects of {name}"),
        false,
        open(None),
      )
      .size(px(21.));
      line = line.child(self.trace_control(
        format!("film-{owner}-{}", layer.id),
        div().flex_none().child(camera),
      ));
    }
    if let Some(Motion::Asset { id }) = &layer.motion {
      line = line.child(
        picture_button(
          cx,
          element("motion"),
          Icon::Animation,
          "Inspect layer animation",
          false,
          Action::InspectInput {
            id: id.clone(),
            at: clock.local,
          },
        )
        .size(px(23.)),
      );
    }
    if layer.visible || branch.is_some() {
      line = line.child(buttons.controls(self, cx));
    }
    // Keep a fixed row height as an animated fade crosses full opacity.
    // An eye switch changes preview visibility alone.
    let line = match annotation {
      None => line,
      Some(note) => column()
        .flex_none()
        .child(line)
        .child(note)
        .when(active && opened, |el| el.children(self.inspector_point())),
    };
    let line = if z.is_none()
      && let Some(field) = blend_field(layer)
    {
      column().flex_none().child(line).child(field)
    } else {
      line
    };
    let overlay = z.is_none()
      && (layer.opacity != 1.
        || layer
          .motion
          .as_ref()
          .and_then(|motion| project.animation(motion).ok())
          .is_some_and(|a| {
            a.channels
              .iter()
              .any(|c| c.property == review_core::Property::Opacity)
          }));
    let line = if overlay {
      column()
        .flex_none()
        .child(line)
        .child(opacity_field(layer.opacity, opacity))
    } else {
      line
    };
    if mapped
      && (opened || z.is_none())
      && let Some(timing) = timing
    {
      column()
        .flex_none()
        .gap_1()
        .child(line)
        .child(self.speed_readout(owner, Some(layer), clock.local, timing, cx))
    } else {
      line
    }
  }

  fn reference_shot(&self, cut: &review_core::Cut, local: Time) -> Div {
    let m = &self.model;
    let Some(a) = &m.reference else {
      return section();
    };
    let Ok(shot) = a.project.get(&cut.shot) else {
      return section();
    };
    let mut panel = section()
      .child(heading(Icon::Shot, "Reference shot"))
      .child(strong(shot.name.clone(), TEXT, 14.))
      .child(field("In shot", seconds(local)))
      .child(field("Duration", seconds(cut.span.duration)));
    if let Ok(s) = a.project.shot(&cut.shot)
      && let Ok(e) = a.project.get(&s.source)
    {
      panel = panel.child(field("Input", e.name.clone()));
      if let Ok(zoom) = a.project.camera_zoom_at(s, local) {
        panel = panel.child(field("Camera", camera::zoom_label(zoom)));
      }
      if !s.time_map.is_empty()
        && let Ok(clock) = s.timing(local)
      {
        panel = panel.child(field("Speed", retime::label(clock)));
      }
    }
    panel.child(detail(if m.reference_only() {
      "This sequence is only in the reference."
    } else if matches!(
      m.reference.as_ref().map(|r| &r.source),
      Some(ReferenceSource::Update { .. })
    ) {
      "The working copy has ended."
    } else {
      "The sequence on B has ended."
    }))
  }

  pub(super) fn shot_details(&self, cx: &mut Context<Self>) -> Div {
    let m = &self.model;
    let at = self.preview.monitor_slot(m);
    let Some(cut) = self.preview.inspected_cut(m) else {
      if let Some(Ok(p)) = m.position_at(true, self.preview.front_slot(m)) {
        return self.reference_shot(p.cut, p.local);
      }
      return section().child(detail("No shot at this time."));
    };
    let local = at.sample_since(cut.span.start).unwrap_or_default();
    let mut body = column().flex_none();
    if let Some(pair) = m.timeline_overlap_at(at) {
      let name = blend_name(pair.transition.blend);
      let mut info = section()
        .gap_1()
        .child(
          row()
            .child(heading(Icon::Blend, name))
            .child(space())
            .child(mono(seconds(pair.transition.duration), SOFT, 11.)),
        )
        .child(
          row()
            .w_full()
            .h(px(3.))
            .rounded(px(2.))
            .bg(rgb(EDGE))
            .child(
              div()
                .h_full()
                .w(gpui::relative(pair.progress as f32))
                .rounded(px(2.))
                .bg(rgb(MINT)),
            ),
        );
      for (i, (label, side)) in [("Outgoing", pair.outgoing), ("Incoming", pair.incoming)]
        .into_iter()
        .enumerate()
      {
        let selected = side.placement == cut.placement;
        let placement = side.placement.clone();
        let title = m.timeline_label(&side.shot);
        let time = at.sample_since(side.span.start).unwrap_or_default();
        let thumb = self.side_thumbnail(&side.shot, time, 48., 27., m.reference_only());
        info = info.child(
          clickable(
            ("transition-side", i),
            format!("Inspect {label} · {title} at {}", elapsed(time)),
          )
          .gap_2()
          .w_full()
          .h(px(47.))
          .px_1()
          .rounded(px(5.))
          .bg(rgb(if selected { SELECTED } else { RAISED }))
          .hover(|s| s.bg(rgb(HOVER)))
          .child(thumb)
          .child(
            column()
              .flex_1()
              .gap(px(2.))
              .child(strong(title, if selected { MINT } else { TEXT }, 12.))
              .child(
                row()
                  .gap_1()
                  .child(txt(label, SOFT, 10.5))
                  .child(space())
                  .child(mono(seconds(time), SOFT, 10.5).flex_none()),
              ),
          )
          .on_click(cx.listener(move |v, _, w, c| {
            v.apply_displayed(
              Action::InspectTransition {
                placement: placement.clone(),
              },
              w,
              c,
            )
          })),
        );
      }
      body = body.child(info);
    }
    if m.reference_only() {
      return body.child(self.reference_shot(cut, local));
    }
    let n = m.cuts.partition_point(|c| c.span.start <= cut.span.start);
    let title = self.take_title(&cut.shot, local, format!("SHOT {n:02}"), cx);
    body.child(self.take_details(&cut.shot, local, title, cx))
  }

  // Only the sequence inspector puts the shot name directly above its input.
  fn scene_shortcut(&self, id: &Id) -> Option<Icon> {
    let m = &self.model;
    if m.source.is_some() {
      return None;
    }
    let project = self.preview.shown_project(m);
    let shot = project.shot(id).ok()?;
    let input = project.get(&shot.source).ok()?;
    input.object.stage()?;
    (project.get(id).ok()?.name == input.name).then(|| kind(&input.object).0)
  }

  pub(super) fn take_title(
    &self,
    id: &Id,
    at: Time,
    context: String,
    cx: &mut Context<Self>,
  ) -> Div {
    let m = &self.model;
    let project = self.preview.shown_project(m);
    let Ok(shot) = project.shot(id) else {
      return section();
    };
    let action = self.inspector_input(id, at);
    let label = crate::model::label_in(project, id);
    let shortcut = self.scene_shortcut(id).map(|icon| {
      let button = picture_button(
        cx,
        "input",
        icon,
        format!("Inspect scene {label}"),
        false,
        Action::InspectInput {
          id: shot.source.clone(),
          at: shot.timing(at).map(|t| t.input).unwrap_or(shot.offset),
        },
      )
      .size(px(23.));
      self.trace_control("input", div().flex_none().child(button))
    });
    let open = clickable(
      "open-shot",
      format!("Inspect {label} in Shots at {}", elapsed(at)),
    )
    .w_full()
    .gap_1()
    .rounded(px(4.))
    .hover(|s| s.bg(rgb(HOVER)))
    .child(strong(label, TEXT, 17.).flex_1())
    .child(Icon::Arrow.draw(SOFT, 14.))
    .on_click(cx.listener(move |v, _, w, c| v.apply_displayed(action.clone(), w, c)));
    section()
      .when(shortcut.is_some(), |s| s.py(px(5.)))
      .gap(px(if shortcut.is_some() { 3. } else { 7. }))
      .child(
        row()
          .child(strong(context, MINT, 11.))
          .child(space())
          .child(mono(format!("{} total", seconds(shot.duration)), SOFT, 11.)),
      )
      .child(
        row()
          .w_full()
          .gap_1()
          .child(self.trace_control("open-shot", div().flex_1().min_w_0().child(open)))
          .children(shortcut),
      )
  }

  pub(super) fn original_button(&self, compact: bool, cx: &mut Context<Self>) -> Option<Div> {
    let m = &self.model;
    let active = m.shot_original_pair();
    if !m.can_compare_shot_original() || (m.reference.is_some() && !active) {
      return None;
    }
    let (help, action) = if active {
      (
        "End original comparison    B",
        Action::Compare { revision: None },
      )
    } else {
      (
        "Compare the full original with the edit at this frame",
        Action::CompareShotOriginal {},
      )
    };
    if compact {
      let key = "frame-original";
      let control = button(cx, key, Icon::Compare, help, active, action).size(px(24.));
      return Some(self.trace_control(key, div().flex_none().child(control)));
    }
    let key = "compare-shot-original";
    let label = if active {
      "End original comparison"
    } else if m.can_compare_shot_cameras() {
      "Original"
    } else {
      "Compare original"
    };
    Some(self.comparison_button(key, label, help.into(), active, action, cx))
  }

  fn comparison_button(
    &self,
    key: &'static str,
    label: &'static str,
    help: String,
    active: bool,
    action: Action,
    cx: &mut Context<Self>,
  ) -> Div {
    let color = if active { MINT } else { BLUE };
    let control = clickable(key, help)
      .h(px(25.))
      .gap_1()
      .px_1()
      .rounded(px(4.))
      .w_full()
      .bg(rgb(if active { SELECTED } else { RAISED }))
      .hover(|s| s.bg(rgb(HOVER)))
      .child(Icon::Compare.draw(color, 15.).flex_none())
      .child(strong(label, color, 11.5))
      .on_click(cx.listener(move |v, _, w, c| v.apply(action.clone(), w, c)));
    self.trace_control(key, div().min_w_0().flex_1().child(control))
  }

  fn shot_camera_control(&self, id: &Id, cx: &mut Context<Self>) -> Option<Div> {
    let m = &self.model;
    let active = m.shot_camera_pair();
    let original = self.original_button(false, cx);
    if !m.can_compare_shot_cameras() || (m.reference.is_some() && !active) {
      return original.map(|button| {
        let mut panel = column().flex_none().child(row().flex_none().child(button));
        if m.shot_original_pair()
          && let Some(input) = self.preview.shown_original()
        {
          panel = panel
            .child(field("Shot", m.label(&input.shot)))
            .child(field("Original", m.label(&input.source)));
          if input.outline.is_none() && m.visible_guides() {
            panel = panel.child(detail(
              "The shot frame does not fully meet the recording plane.",
            ));
          }
        }
        panel
      });
    }
    let has = m.project.shot_has_suggestion(id);
    let key = "compare-shot-cameras";
    let (name, help, action) = if active {
      (
        "End camera comparison",
        "Return to the authored camera    B".to_owned(),
        Action::Compare { revision: None },
      )
    } else {
      let help = if m.source.is_some() {
        "Compare the suggested and authored cameras at the same input time".to_owned()
      } else {
        format!(
          "Compare suggested and authored cameras · {} of {} shots",
          m.suggested_shots(),
          m.cuts.len()
        )
      };
      (
        if original.is_some() {
          "Suggestion"
        } else if has {
          "Compare suggestion"
        } else {
          "Compare other shots"
        },
        help,
        Action::CompareShotCameras {},
      )
    };
    let choices = row()
      .flex_none()
      .gap_1()
      .when_some(original, |r, control| r.child(control))
      .child(self.comparison_button(key, name, help, active, action, cx));
    let mut panel = column().flex_none().child(choices);
    if active {
      panel = panel.child(self.guide_controls(cx));
    }
    if active && let Some(shown) = self.preview.shown_cameras() {
      let placement = self.preview.inspected_cut(m).map(|cut| &cut.placement);
      if let Some(sample) = shown
        .iter()
        .find(|s| &s.shot == id && s.placement.as_ref() == placement)
      {
        if let Some(pair) = &sample.framing {
          let suggested = &pair.suggested;
          panel = panel.child(
            row()
              .py(px(3.))
              .gap_1()
              .child(txt("Clip time", SOFT, 11.5))
              .child(space())
              .child(mono(elapsed(suggested.at), TEXT, 11.)),
          );
          if suggested.subject.is_some() {
            panel = panel
              .child(inputs::framing_margin(
                "shot-guide-a",
                "Suggested",
                suggested.guide_margins_px,
                AMBER,
              ))
              .child(self.trace_control(
                "guide-reading",
                div().w_full().flex_none().child(inputs::framing_margin(
                  "shot-guide-b",
                  "In edit",
                  pair.authored_guide_margins_px,
                  AMBER,
                )),
              ));
          } else {
            panel = panel.child(detail("No guide at this time."));
          }
          if let Ok(clip) = m.project.clip(&suggested.clip)
            && let Some(path) = &clip.suggested_camera
            && !path.note.trim().is_empty()
          {
            panel = panel.child(
              icons::hinted(
                div().w_full().overflow_hidden(),
                "suggestion-note",
                path.note.clone(),
              )
              .aria_label("Camera suggestion note")
              .aria_description(path.note.clone())
              .child(txt(path.note.clone(), SOFT, 11.5)),
            );
          }
        } else {
          panel = panel.child(detail("No suggestion for this shot."));
        }
      } else if self.preview.ready(m) && m.overlap().is_some() {
        panel = panel.child(detail("Only the outgoing shot is visible here."));
      }
    }
    // A held frame may still show the previous placement. Let the
    // requested pair lay out both measurements before revealing them.
    if active && (self.preview.ready(m) || self.transport.playing()) {
      panel = self
        .detail_scroll()
        .section(framing::COMPARISON.into(), panel);
    }
    Some(panel)
  }

  pub(super) fn take_details(
    &self,
    id: &Id,
    local: Time,
    title: Div,
    cx: &mut Context<Self>,
  ) -> Div {
    let m = &self.model;
    let mut body = column().flex_none();
    let project = self.preview.shown_project(m);
    let Ok(shot) = project.shot(id) else {
      return body;
    };
    // A tracked camera depends on the posed target. Sample the same
    // placement as the visible clip, including any held input frame.
    let shown = self.preview.monitor_slot(m);
    let placed = m
      .source
      .as_ref()
      .and_then(|source| project.filmed_input(source))
      .filter(|film| film.id == id && film.shot_at(shown).ok() == Some(local))
      .and_then(|_| m.sample_performance(project, shown));
    let pic = match placed.map_or_else(|| project.picture(id, local), |p| p.picture(true)) {
      Ok(pic) => pic,
      Err(e) => return body.child(section().child(detail(e.to_string()))),
    };
    body = body.child(title.when(self.scene_shortcut(id).is_none(), |header| {
      header.child(self.link(
        &shot.source,
        shot.timing(local).map(|t| t.input).unwrap_or(shot.offset),
        "input",
        cx,
      ))
    }));
    if !shot.time_map.is_empty()
      && let Ok(timing) = shot.timing(local)
    {
      body = body.child(section().child(self.speed_readout(id, None, local, timing, cx)));
    }
    let has_layers = shot.post.iter().any(|e| {
      matches!(
        e,
        Effect::Overlay { .. } | Effect::Blur { .. } | Effect::Grade { .. }
      )
    });
    let sequence_post = m.sequence.as_ref().and_then(|seq| {
      let s = project.sequence(seq).ok()?;
      (m.source.is_none() && !s.post.is_empty()).then_some((seq, &s.post))
    });
    let show_post = has_layers || sequence_post.is_some();
    let post = |mut panel: Div, cx: &mut Context<Self>| {
      if show_post && !shot.post.is_empty() {
        panel = panel.child(self.post_details(id, &shot.post, local, false, cx));
      }
      if let Some((seq, effects)) = sequence_post {
        panel =
          panel.child(self.post_details(seq, effects, self.preview.monitor_slot(m), true, cx));
      }
      panel
    };
    // In the camera view, keep composed subjects above finishing
    // overlays. An animated camera retains its key navigation strip.
    let subjects = m.view_mode() == Mode::Camera
      && matches!(&pic.content, Content::Scene { scene, .. } if m.part_list_in(project, scene).is_some_and(|list| list.composed(project)));
    let layers_first = subjects && shot.motion.is_none();
    if layers_first && let Content::Scene { scene, at, .. } = &pic.content {
      body = body.child(self.scene_details(scene, *at, Some(&pic), cx));
    }
    if shot.motion.is_none() {
      body = post(body, cx);
    }
    let cam = pic.camera;
    let lens = match cam.projection {
      Projection::Orthographic => "Orthographic",
      Projection::Panorama(_) => "360° reframe",
      Projection::Perspective { .. } => "Perspective",
    };
    // Speed and output controls compete for space in the final view.
    // Always show the camera keys. Spatial views start with the full pose.
    let expanded = self.detail_scroll().camera_details.get().unwrap_or(
      !subjects && (!show_post || shot.time_map.is_empty() || m.view_mode() != Mode::Camera),
    );
    let header = row()
      .child(self.camera_disclosure(expanded, cam.zoom, shot.motion.is_some(), cx))
      .child(space())
      .when(shot.motion.is_some(), |el| {
        let clock = if matches!(shot.motion, Some(Motion::Input { .. })) {
          "Input"
        } else {
          "Shot"
        };
        el.child(card(clock, MINT, SELECTED))
          .child(self.camera_buttons(id, local, cx))
      });
    let mut camera = column()
      .flex_none()
      .gap(px(2.))
      .child(field("Projection", lens))
      .map(|panel| {
        if let Some(view) = cam.panorama() {
          panel
            .child(field(
              "Yaw / Pitch",
              format!(
                "{:.1}°   {:.1}°",
                super::super::panorama_yaw(cam),
                cam.pitch
              ),
            ))
            .child(field(
              "Horizontal FOV",
              format!("{:.1}°", view.fov_at(cam.zoom)),
            ))
            .child(field(
              "Correction",
              super::super::camera::correction_label(
                view.correction(),
                view.mapping(cam.zoom).compression(),
              ),
            ))
            .when_some(view.follow, |panel, follow| {
              panel.child(field(
                "Shot follow",
                match follow {
                  review_core::PanoramaFollow::Ahead => "Ahead".to_owned(),
                  review_core::PanoramaFollow::Person(id) => format!("Person {id}"),
                },
              ))
            })
            .when_some(view.auto_zoom, |panel, zoom| {
              panel
                .child(field(
                  "Auto zoom",
                  format!(
                    "{:.1}% · {}",
                    zoom.target_height * 100.,
                    super::super::camera::zoom_response(zoom.response)
                  ),
                ))
                .child(field(
                  "FOV range",
                  format!("{:.0}° – {:.0}°", zoom.min_fov, zoom.max_fov),
                ))
            })
            .child(field("Horizon", format!("{:?}", view.horizon)))
            .child(field("Stitch", format!("{:?}", view.stitch)))
            .map(|panel| match &pic.content {
              Content::Panorama { water, readout, .. } => {
                let panel = panel.child(super::inputs::readout_field(*readout));
                if view.stitch == review_core::Stitch::Water {
                  super::inputs::water_fields(panel, *water)
                } else {
                  panel
                }
              }
              _ => panel,
            })
        } else if matches!(
          pic.content,
          Content::Scene {
            lighting: Some(_),
            ..
          }
        ) {
          let panel = panel
            .child(field("Pivot", spatial::xyz(cam.pivot())))
            .child(field(
              "Yaw / Pitch",
              format!("{:.1}°   {:.1}°", cam.yaw, cam.pitch),
            ));
          if let Projection::Perspective { distance } = cam.projection {
            panel.child(field("Distance", format!("{distance:.1}")))
          } else {
            panel
          }
        } else {
          panel.child(field("Position", format!("{:.1}   {:.1}", cam.x, cam.y)))
        }
      });
    if cam.keep_covered {
      camera = camera.child(field("Edges", "Keep covered".to_owned()));
    }
    if cam.roll != 0. {
      camera = camera.child(field("Roll", format!("{:.1}°", cam.roll)));
    }
    if let Some(tracking) = &shot.tracking {
      camera = camera
        .child(self.related_layer(
          "framing-target",
          "Following",
          &shot.source,
          &tracking.target.layer,
          cx,
        ))
        .child(rig::point_label(&tracking.target));
      if let Some(actual) = pic
        .target
        .and_then(|p| cam.project(p, pic.content.size(), pic.size))
      {
        let pct = |p: [f64; 2]| format!("{:.1}%   {:.1}%", p[0] * 100., p[1] * 100.);
        camera = camera.child(field("In frame", pct(actual)));
        if pct(actual) != pct(tracking.screen) {
          camera = camera.child(field("Before offset", pct(tracking.screen)));
        }
      }
    }
    if let Some(lens) = cam.lens {
      let focus = field("Focus distance", camera::FOCUS.format(lens.focus_distance));
      let focus = if m.source.is_none() && m.camera_track.optics.available && !self.mixing() {
        let open = m.lens_open();
        let toggle = button(
          cx,
          "lens-toggle",
          Icon::Curves,
          camera::lens_hint(open),
          open,
          Action::LensCurves { open: !open },
        )
        .size(px(22.));
        row()
          .gap_1()
          .child(focus.flex_1())
          .child(self.trace_control("inspector-lens-curves", div().flex_none().child(toggle)))
      } else {
        focus
      };
      camera = camera
        .child(focus)
        .child(field("Aperture", camera::PUPIL.format(lens.aperture)));
      if let Some(target) = &shot.focus_target {
        camera = camera
          .child(self.related_layer(
            "focus-target",
            "Focus target",
            &shot.source,
            &target.layer,
            cx,
          ))
          .child(rig::point_label(target));
      }
    }
    if let Some(Motion::Asset { id }) = &shot.motion {
      camera = camera.child(self.link(id, local, "motion-input", cx));
    }
    let camera = section()
      .py(px(if expanded { 9. } else { 4. }))
      .child(header)
      .when_some(self.shot_camera_control(id, cx), |el, c| el.child(c))
      .when(expanded, |el| el.child(camera));
    body = body.child(self.camera_panel(camera));
    if !subjects && shot.motion.is_some() {
      body = post(body, cx);
    }
    if !layers_first && let Content::Scene { scene, at, .. } = &pic.content {
      body = body.child(self.scene_details(scene, *at, Some(&pic), cx));
    } else if let Content::Media { input, .. } | Content::Panorama { input, .. } = &pic.content
      && input.media != shot.source
    {
      body = body.child(
        section()
          .child(heading(Icon::Video, "Original"))
          .child(self.link(&input.media, input.at, "original", cx))
          .child(field("Source time", seconds(input.at))),
      );
    }
    if subjects && shot.motion.is_some() {
      body = post(body, cx);
    }
    if !show_post && !shot.post.is_empty() {
      body = body.child(self.post_details(id, &shot.post, local, false, cx));
    }
    body
  }
}
