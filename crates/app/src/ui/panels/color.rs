use super::*;
use review_core::{Grade, GradeSpace, GradeUse, TableSpace};
use std::collections::BTreeMap;

mod controls;
mod looks;

fn rgb_label(channels: [f64; 3]) -> String {
  let [r, g, b] = channels;
  format!("{r:.2}  {g:.2}  {b:.2}")
}

impl Review {
  pub(super) fn grade_row(
    &self,
    owner: &Id,
    id: &Id,
    authored: &Grade,
    at: Time,
    cx: &mut Context<Self>,
  ) -> Div {
    let m = &self.model;
    let grade = authored.sampled(at);
    let keyed = |property| {
      authored
        .curves
        .iter()
        .any(|curve| curve.property == property)
    };
    use review_core::GradeProperty as Prop;
    let bypass = m.visibility.bypassed.contains(&(owner.clone(), id.clone()));
    let active = m.grade_comparison() == Some((owner, id));
    let icon_id = |action: &str| SharedString::from(format!("grade/{owner}/{id}/{action}"));
    let sequence = m.sequence.as_ref() == Some(owner);
    let listing = self.coloring();
    let expanded = !listing
      || self
        .expanded_grade
        .as_ref()
        .is_some_and(|target| (&target.owner, &target.pass) == (owner, id));
    let name = strong(id.to_string(), if bypass { SOFT } else { TEXT }, 12.);
    let title = if listing {
      let label = if expanded {
        format!("Collapse {id}")
      } else {
        format!("Show settings for {id}")
      };
      let focus = (!expanded).then(|| crate::control::GradeTarget {
        owner: owner.clone(),
        pass: id.clone(),
      });
      let control = clickable(icon_id("details"), label)
        .flex_1()
        .min_w_0()
        .h_full()
        .gap_1()
        .rounded(px(3.))
        .hover(|el| el.bg(rgb(HOVER)))
        .child(
          if expanded { Icon::Down } else { Icon::Arrow }
            .draw(if bypass { SOFT } else { AMBER }, 14.),
        )
        .child(name)
        .on_click(cx.listener(move |v, _, w, c| {
          v.apply(
            Action::ColorPanel {
              open: true,
              focus: focus.clone(),
            },
            w,
            c,
          )
        }));
      self.trace_control(
        format!("expand-{owner}-{id}"),
        row().flex_1().h_full().child(control),
      )
    } else {
      row()
        .flex_1()
        .gap_1()
        .child(Icon::Color.draw(if bypass { DIM } else { AMBER }, 14.))
        .child(name)
    };
    let eye = button(
      cx,
      icon_id("eye"),
      if bypass { Icon::Hidden } else { Icon::Eye },
      if bypass {
        format!("Show grade {id}")
      } else {
        format!("Bypass grade {id} in preview")
      },
      bypass,
      Action::PreviewGrade {
        owner: owner.clone(),
        pass: id.clone(),
        enabled: bypass,
      },
    )
    .size(px(24.));
    let mut head =
      row()
        .gap_1()
        .h(px(25.))
        .child(title)
        .when(keyed(Prop::Amount), |row| {
          row.child(Icon::Curves.draw(if bypass { DIM } else { MINT }, 11.))
        })
        .child(
          mono(
            if bypass {
              "Off".into()
            } else {
              format!("{:.0}%", grade.amount * 100.)
            },
            if bypass { AMBER } else { SOFT },
            11.,
          )
          .flex_none(),
        )
        .child(self.trace_control(
          if sequence {
            "bypass-sequence"
          } else {
            "bypass-shot"
          },
          div().flex_none().child(
            self.trace_control(format!("bypass-{owner}-{id}"), div().flex_none().child(eye)),
          ),
        ));
    if m.can_inspect_color() {
      let available = m.reference.is_none() || m.grade_comparison().is_some();
      let tip = if !available {
        "End the current comparison first".into()
      } else if active {
        "End grade comparison    B".into()
      } else {
        format!("Compare with and without {id} in Camera")
      };
      let compare = icon(icon_id("compare"), Icon::Compare, tip, active).size(px(24.));
      let compare = if available {
        let action = if active {
          Action::Compare { revision: None }
        } else {
          Action::CompareGrade {
            owner: owner.clone(),
            pass: id.clone(),
          }
        };
        compare.on_click(cx.listener(move |v, _, w, c| v.apply(action.clone(), w, c)))
      } else {
        compare.opacity(0.35).cursor_default()
      };
      head = head.child(self.trace_control(
        format!("compare-{owner}-{id}"),
        div().flex_none().child(compare),
      ));
    }
    let mut body = column()
      .gap(px(2.))
      .flex_none()
      .py(px(if listing { 1. } else { 4. }))
      .child(head);
    if !expanded {
      return body;
    }
    if listing {
      let jump = clickable(
        icon_id("adjust"),
        format!("Adjust {id} · Tone, filters and LUT"),
      )
      .h(px(23.))
      .gap_1()
      .rounded(px(4.))
      .px(px(5.))
      .bg(rgb(RAISED))
      .hover(|b| b.bg(rgb(HOVER)))
      .child(Icon::Color.draw(MINT, 14.))
      .child(strong("Tone · Filters · LUT", TEXT, 11.))
      .child(space())
      .child(Icon::Down.draw(SOFT, 13.))
      .on_click(cx.listener(|v, _, _, c| {
        v.reveal_grade_settings();
        c.notify();
      }));
      body = body.child(self.trace_control("grade-adjust", div().w_full().child(jump)));
    }
    if !authored.curves.is_empty() {
      let key_count = authored.curves.iter().map(|c| c.keys.len()).sum::<usize>();
      body = body.child(field(format!("{key_count} keys"), seconds(at)));
    }
    // Source links stay next to the bypass and comparison controls.
    if let Some(lut) = &grade.lut {
      let name = m.label(&lut.source);
      let source = lut.source.clone();
      let table_space = lut.space;
      let encoding = match table_space {
        TableSpace::Srgb => "sRGB",
        TableSpace::Linear => "Linear",
      };
      let link = clickable(
        icon_id("input"),
        format!("Inspect {name} · {encoding} table"),
      )
      .rounded(px(4.))
      .w_full()
      .px(px(5.))
      .h(px(26.))
      .gap_1()
      .bg(rgb(RAISED))
      .hover(|b| b.bg(rgb(HOVER)))
      .child(txt(name, TEXT, 11.))
      .child(space())
      .child(mono(format!("{encoding} {:.0}%", lut.amount * 100.), SOFT, 10.).flex_none())
      .child(Icon::Arrow.draw(DIM, 13.))
      .on_click(cx.listener(move |v, _, w, c| {
        v.apply(
          Action::PreviewTable {
            id: source.clone(),
            space: table_space,
          },
          w,
          c,
        )
      }));
      body = body.child(self.trace_control(
        if sequence {
          "sequence-table"
        } else {
          "shot-table"
        },
        div().w_full().flex_none().child(link),
      ));
    } else if grade.neutral() && authored.curves.is_empty() {
      body = body.child(txt("Neutral", DIM, 11.));
    }
    if !listing {
      if grade.space == GradeSpace::Display {
        body = body.child(field("Working space", "Display · SDR".to_owned()));
      }
      for (name, property, value) in [
        ("Temperature", Prop::Temperature, grade.temperature),
        ("Tint", Prop::Tint, grade.tint),
        ("Shadows", Prop::Shadows, grade.shadows),
        ("Highlights", Prop::Highlights, grade.highlights),
        ("Glow", Prop::Glow, grade.glow),
        ("Grain", Prop::Grain, grade.grain),
        ("Vignette", Prop::Vignette, grade.vignette),
        ("Sharpen", Prop::Sharpen, grade.sharpen),
      ] {
        if value != 0. || keyed(property) {
          body = body.child(field(name, format!("{value:+.3}")));
        }
      }
      if grade.exposure != 0. || keyed(Prop::Exposure) {
        body = body.child(field("Exposure", format!("{:+.2} EV", grade.exposure)));
      }
      if grade.contrast != 1. || keyed(Prop::Contrast) {
        body = body.child(field("Contrast", format!("{:.0}%", grade.contrast * 100.)));
      }
      if grade.saturation != 1. || keyed(Prop::Saturation) {
        body = body.child(field(
          "Saturation",
          format!("{:.0}%", grade.saturation * 100.),
        ));
      }
      if grade.pivot != 0.18 && grade.contrast != 1. || keyed(Prop::Pivot) {
        body = body.child(field("Pivot", grade.pivot.to_string()));
      }
    }
    for (label, channels, base) in [
      ("Slope", grade.slope, 1.),
      ("Offset", grade.offset, 0.),
      ("Power", grade.power, 1.),
    ] {
      if channels != [base; 3] {
        body = body.child(field(label, rgb_label(channels)));
      }
    }
    body
  }
}

fn grade_key(owner: &Id, pass: &Id) -> SharedString {
  format!("grade/{owner}/{pass}").into()
}

fn groups(uses: &[GradeUse]) -> Vec<Vec<&GradeUse>> {
  // Keep the first occurrence in render order. A shared grade has one
  // pair of controls, even when two paths use it simultaneously.
  let mut positions = BTreeMap::new();
  let mut groups = Vec::<Vec<&GradeUse>>::new();
  for usage in uses {
    let index = positions
      .entry((&usage.owner, &usage.pass))
      .or_insert_with(|| {
        groups.push(vec![]);
        groups.len() - 1
      });
    groups[*index].push(usage);
  }
  groups
}

impl Review {
  pub fn reveal_grade(&self, owner: &Id, pass: &Id) {
    self.detail_scroll().reveal_section(grade_key(owner, pass));
  }

  pub fn reveal_grade_settings(&self) {
    self.detail_scroll().reveal_section("grade-settings".into());
  }

  fn grade_path(&self, usage: &GradeUse, index: usize) -> impl IntoElement {
    let m = &self.model;
    let project = self.preview.shown_project(m);
    let name = if let Some(placement) = &usage.placement {
      m.sequence
        .as_ref()
        .and_then(|id| project.placement(id, placement).ok())
        .and_then(|cut| project.get(&cut.shot).ok())
        .map_or_else(|| placement.to_string(), |e| e.name.clone())
    } else if let Some(input) = &m.source {
      project
        .get(input)
        .map_or_else(|_| input.to_string(), |e| e.name.clone())
    } else {
      "Sequence".to_owned()
    };
    let parts = PartPath::new(project, &usage.layer_owners, &usage.layers).under(name);
    let hint = parts.full();
    let line = row()
      .gap_1()
      .child(parts.line(SOFT, 11.))
      .child(space())
      .child(mono(seconds(usage.at), DIM, 10.).flex_none());
    icons::hinted(line, (grade_key(&usage.owner, &usage.pass), index), hint)
  }

  /// Keep the target and the way back to the pass list visible even
  /// when the value rails fill the entire scrollable inspector.
  fn color_heading(&self, uses: &[GradeUse], cx: &mut Context<Self>) -> Div {
    let m = &self.model;
    let Some(focus) = self.expanded_grade.as_ref().filter(|target| {
      self.adding_grade.is_none()
        && uses
          .iter()
          .any(|u| u.owner == target.owner && u.pass == target.pass)
    }) else {
      return row().flex_1().child(heading(
        Icon::Color,
        if m.reference.is_some() {
          "Color · B"
        } else {
          "Color"
        },
      ));
    };
    let target = (focus.owner.clone(), focus.pass.clone());
    let bypass = m.visibility.bypassed.contains(&target);
    let sequence = m.sequence.as_ref() == Some(&target.0);
    let shared = self
      .library
      .uses(&target.0)
      .project
      .filter(|&n| !sequence && n > 1);
    let name = m.label(&target.0);
    let mut tip = format!("Back to {} · {name}", target.1);
    if let Some(count) = shared {
      tip.push_str(&format!(" · Edits affect all {count} uses"));
    }
    if bypass {
      tip.push_str(" · Bypassed in preview");
    }
    let jump = clickable("grade-list", tip)
      .w_full()
      .h(px(25.))
      .rounded(px(4.))
      .gap_1()
      .hover(|b| b.bg(rgb(HOVER)))
      .child(Icon::Back.draw(MINT, 14.))
      .child(strong(
        target.1.to_string(),
        if bypass { SOFT } else { TEXT },
        12.,
      ))
      .when_some(shared, |b, count| {
        b.child(txt(format!("×{count}"), AMBER, 11.).flex_none())
      })
      .when(bypass, |b| b.child(Icon::Hidden.draw(AMBER, 13.)))
      .when(m.reference.is_some(), |b| {
        b.child(strong("B", MINT, 11.).flex_none())
      })
      .on_click(cx.listener(move |v, _, _, c| {
        v.reveal_grade(&target.0, &target.1);
        c.notify();
      }));
    self.trace_control("grade-list", row().h(px(31.)).flex_1().child(jump))
  }

  pub(super) fn color_details(&self, cx: &mut Context<Self>) -> (Div, Div) {
    let m = &self.model;
    let uses = self.shown_grades();
    let groups = groups(uses);
    let mut head = section().py(px(5.)).child(
      row()
        .child(self.color_heading(uses, cx))
        .when_some(self.preview.at(), |el, at| {
          el.child(mono(seconds(at), MINT, 11.))
        })
        .gap_1()
        .child(
          self.trace_control(
            "zebra",
            div().flex_none().child(
              button(
                cx,
                "color-warnings",
                Icon::Zebra,
                if self.show_warnings {
                  "Hide out-of-range stripes"
                } else {
                  "Mark below black in blue and above white in gold"
                },
                self.show_warnings,
                Action::ColorWarnings {
                  enabled: !self.show_warnings,
                },
              )
              .size(px(25.)),
            ),
          ),
        )
        .child(
          self.trace_control(
            "scopes",
            div().flex_none().child(
              button(
                cx,
                "color-scopes",
                Icon::Histogram,
                if self.scopes_open {
                  "Hide color scopes"
                } else {
                  "Show RGB, luma and out-of-range pixels"
                },
                self.scopes_open,
                Action::ColorScopes {
                  enabled: !self.scopes_open,
                },
              )
              .size(px(25.)),
            ),
          ),
        ),
    );
    let (tools, palette) = self.look_tools(cx);
    head = head.child(tools);
    let mut body = column().flex_none().child(palette);
    if self.show_warnings {
      body = body.child(
        row()
          .px(px(14.))
          .gap_2()
          .child(strong("Below black", BLUE, 11.))
          .child(strong("Above white", AMBER, 11.)),
      );
    }
    if let Some((owner, pass)) = m.grade_comparison()
      && !uses.iter().any(|g| (&g.owner, &g.pass) == (owner, pass))
    {
      body = body.child(section().child(txt(self.grade_label(owner, pass, false), AMBER, 11.)));
    }
    if groups.is_empty() {
      let note = if self.preview.image(false).is_some_and(|f| f.is_ok()) {
        "No named grades on this frame."
      } else {
        "Waiting for the current picture."
      };
      body = body.child(section().child(detail(note)));
    }
    // Keep the list in render order and all comparison buttons together.
    // Expanding a pass should never push the next pass below a long editor.
    let mut editor = None;
    let scroll = self.detail_scroll();
    for group in groups {
      let first = group
        .iter()
        .copied()
        .find(|usage| {
          m.source.is_none()
            && m
              .inspected_cut()
              .is_some_and(|cut| usage.placement.as_ref() == Some(&cut.placement))
        })
        .unwrap_or(group[0]);
      let (owner, pass) = (&first.owner, &first.pass);
      let Some(grade) = m.project.get(owner).ok().and_then(|e| e.object.grade(pass)) else {
        continue;
      };
      let sequence = m.sequence.as_ref() == Some(owner);
      let mut card = section()
        .py(px(6.))
        .when(m.grade_comparison() == Some((owner, pass)), |c| {
          c.bg(rgb(0x1c2b2d))
        })
        .child(
          row()
            .gap_1()
            .child(
              if sequence { Icon::Video } else { Icon::Shot }
                .draw(if sequence { MINT } else { BLUE }, 14.),
            )
            .child(strong(
              if sequence { "SEQUENCE" } else { "SHOT" },
              if sequence { MINT } else { BLUE },
              10.,
            ))
            .child(txt(m.label(owner), TEXT, 12.)),
        );
      if group.len() > 1 || !first.layers.is_empty() {
        for (index, usage) in group.into_iter().enumerate() {
          card = card.child(self.grade_path(usage, index));
        }
      }
      if self
        .expanded_grade
        .as_ref()
        .is_some_and(|t| (&t.owner, &t.pass) == (owner, pass))
      {
        let mut controls = section().py(px(5.)).child(
          row()
            .gap_1()
            .child(if sequence { Icon::Video } else { Icon::Shot }.draw(SOFT, 14.))
            .child(strong(pass.to_string(), TEXT, 12.))
            .child(space())
            .child(txt(m.label(owner), SOFT, 11.)),
        );
        if !sequence {
          controls = controls.child(self.shared_grade_note(owner));
        }
        if m
          .visibility
          .bypassed
          .contains(&(owner.clone(), pass.clone()))
        {
          controls = controls.child(txt("Bypassed in preview", AMBER, 11.));
        }
        let controls = controls.child(self.grade_controls(
          owner,
          pass,
          grade,
          &grade.sampled(first.at),
          first.at,
          cx,
        ));
        editor = Some(scroll.section("grade-settings".into(), controls));
        card = card.bg(rgb(SELECTED));
      }
      card = card.child(self.grade_row(owner, pass, grade, first.at, cx));
      body = body.child(scroll.section(grade_key(owner, pass), card));
    }
    (head, body.children(editor))
  }
}

impl Review {
  pub(super) fn table_encoding(&self, id: &Id, cx: &mut Context<Self>) -> Div {
    let mut group = row().gap_1().py_1();
    for (key, label, space) in [
      ("table-srgb", "sRGB", TableSpace::Srgb),
      ("table-linear", "Linear", TableSpace::Linear),
    ] {
      let selected = self.model.table_space == space;
      let asset = id.clone();
      let option = clickable(key, format!("Preview this table in {label}"))
        .flex_1()
        .h(px(25.))
        .justify_center()
        .rounded(px(4.))
        .bg(rgb(if selected { SELECTED } else { RAISED }))
        .hover(|c| c.bg(rgb(HOVER)))
        .child(strong(label, if selected { MINT } else { SOFT }, 11.))
        .on_click(cx.listener(move |v, _, w, c| {
          v.apply(
            Action::PreviewTable {
              id: asset.clone(),
              space,
            },
            w,
            c,
          )
        }));
      group = group.child(self.trace_control(key, row().flex_1().child(option)));
    }
    group
  }
}
