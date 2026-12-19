//! One readout for the Inspector and the local agent. Time-dependent values
//! follow the selected side of a transition, even before its midpoint.
mod keys;
mod panel;

use super::*;
use crate::{
  compositor::{Color, Filters, Grade},
  timing::TransitionKind,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub(in crate::review) enum Section {
  #[default]
  Overview,
  Camera,
  Speed,
  Color,
  Filters,
  Look,
  Transition,
  History,
  Audio,
  Video,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Status {
  Active,
  Bypassed,
  Off,
  Ready,
}

impl Status {
  fn new(configured: bool, bypass: bool, active: bool) -> Self {
    if bypass {
      Self::Bypassed
    } else if active {
      Self::Active
    } else if configured {
      Self::Ready
    } else {
      Self::Off
    }
  }
  fn color(self) -> u32 {
    match self {
      Self::Active => ACCENT,
      Self::Off => MUTED,
      Self::Ready => 0x90b4f8,
      Self::Bypassed => 0xf2b76a,
    }
  }
}

#[derive(Serialize)]
struct Module {
  section: Section,
  label: &'static str,
  field: Option<&'static str>,
  status: Status,
  summary: String,
  values: Vec<(&'static str, String)>,
  keys_ms: Vec<u64>,
}

#[derive(Serialize)]
struct Inspector<'a> {
  shot_id: &'a str,
  source_file: &'a str,
  retained: Range<u64>,
  output: Range<u64>,
  time_ms: u64,
  source_ms: u64,
  shot_ms: u64,
  modules: Vec<Module>,
}

fn has_filters(f: &Filters) -> bool {
  f.grain != 0.
    || f.glow != 0.
    || f.sharpen != 0.
    || f.vignette != 0.
    || (f.lut.is_some() && f.lut_strength != 0.)
}
fn has_grade(g: &Grade) -> bool {
  g.color != Color::default() || has_filters(&g.filters)
}

fn colors(c: Color) -> Vec<(&'static str, String)> {
  [
    ("Exposure", c.exposure),
    ("Temperature", c.temperature),
    ("Tint", c.tint),
    ("Contrast", c.contrast),
    ("Highlights", c.highlights),
    ("Shadows", c.shadows),
    ("Saturation", c.saturation),
  ]
  .into_iter()
  .map(|(name, v)| (name, format!("{v:+.3}")))
  .collect()
}
fn filters(f: &Filters) -> Vec<(&'static str, String)> {
  let mut rows = vec![("LUT", f.lut.clone().unwrap_or_else(|| "None".into()))];
  for (name, v) in [
    ("LUT mix", f.lut_strength),
    ("Grain", f.grain),
    ("Glow", f.glow),
    ("Vignette", f.vignette),
    ("Sharpen", f.sharpen),
  ] {
    rows.push((name, format!("{:.1}%", 100. * v)));
  }
  rows
}
fn color_summary(c: Color) -> String {
  let mut fields = colors(c).into_iter().filter(|(_, v)| v != "+0.000");
  fields
    .next()
    .map_or_else(|| "Neutral".into(), |(label, v)| format!("{label}  {v}"))
}
fn filter_summary(f: &Filters) -> String {
  if let Some(name) = &f.lut
    && f.lut_strength > 0.
  {
    return name.clone();
  }
  filters(f)
    .into_iter()
    .skip(2)
    .filter(|(_, v)| v != "0.0%")
    .map(|(k, _)| k)
    .collect::<Vec<_>>()
    .join(" · ")
}

impl Review {
  pub(super) fn bypass_strip(&self, cx: &Context<Self>) -> Div {
    let modules = self.shot_readout().map(|i| i.modules).unwrap_or_default();
    div().flex().items_center().gap_1().h(px(30.)).children(
      modules.into_iter().enumerate().filter_map(|(i, m)| {
        let field = m.field?;
        let label = m.label;
        let off = m.status == Status::Bypassed;
        let title = if off {
          format!("{label} off")
        } else {
          label.to_owned()
        };
        let action = if off { "Restore" } else { "Bypass" };
        Some(
          button(("studio-bypass", i), title, m.status == Status::Active)
            .h(px(22.))
            .text_size(px(11.))
            .when_else(
              m.status == Status::Off,
              |b| b.opacity(0.45).cursor_default(),
              |b| {
                b.tooltip(hint(format!("{action} {}", label.to_lowercase())))
                  .on_click(cx.listener(move |v, _, w, cx| {
                    v.toggle_bypass(field, cx);
                    v.focus_player(w, cx);
                  }))
              },
            ),
        )
      }),
    )
  }

  fn shot_readout(&self) -> Option<Inspector<'_>> {
    self.preview.as_ref()?;
    let (time, p) = self.monitor_point()?;
    let timing = self.tape.timing();
    let source = self.tape.shot_range(p.row)?;
    let key = self.tape.shot_key(p.row);
    let id = self.shot_id(key);
    let start = timing.start_ms(p.row);
    let end = timing.end_ms(p.row);
    let local = timing.shot_ms(p.row, time);
    let recipe = &self.tape.recipe;
    let empty = Default::default();
    let shot = recipe.shots.get(id).unwrap_or(&empty);
    let b = shot.bypass;
    let layer = recipe.layer(id, p.source_ms, local as f64);
    let camera = layer.camera.constrained(source_aspect(self.clip_at(key)));
    let keys = self.shot_key_times(p.row, Section::Camera);
    let mut modules = vec![Module {
      section: Section::Camera,
      label: "Camera",
      field: Some("camera"),
      status: Status::new(
        shot.camera.is_some(),
        b.camera,
        shot.camera.is_some() && camera != Default::default(),
      ),
      summary: if shot.camera.is_some() {
        format!("{:.2}×  ·  {} keys", camera.zoom, keys.len())
      } else {
        "Full frame".into()
      },
      values: vec![
        ("Zoom", format!("{:.3}×", camera.zoom)),
        (
          "Center X / Y",
          format!(
            "{:.1}%    {:.1}%",
            camera.center_x * 100.,
            camera.center_y * 100.
          ),
        ),
        ("Roll", format!("{:+.2}°", camera.roll_deg)),
        (
          "Clock",
          if shot.camera.as_ref().is_some_and(|p| p.uses_source_time()) {
            "Source".into()
          } else {
            "Shot".into()
          },
        ),
      ],
      keys_ms: keys,
    }];
    let rate = timing.rate_at(p.row, time as f64);
    let speed = &shot.speed;
    modules.push(Module {
      section: Section::Speed,
      label: "Speed",
      field: Some("speed"),
      status: Status::new(*speed != Default::default(), b.speed, rate != 1.),
      summary: speed_label(rate),
      values: vec![
        ("Base rate", format!("{:.2}×", speed.rate)),
        ("Output", format_time(end - start)),
        ("Source", format_time(source.end - source.start)),
        (
          "Hold",
          format!(
            "{} ms",
            speed
              .keyframes
              .iter()
              .filter(|k| source.contains(&k.source_ms))
              .map(|k| k.hold_ms)
              .sum::<u64>()
          ),
        ),
      ],
      keys_ms: self.shot_key_times(p.row, Section::Speed),
    });
    let grade_keys = self.shot_key_times(p.row, Section::Color);
    let g = layer.grade;
    modules.push(Module {
      section: Section::Color,
      label: "Color",
      field: Some("color"),
      status: Status::new(
        shot.color != Color::default()
          || shot
            .grade_keys
            .iter()
            .any(|k| k.grade.color != Color::default()),
        b.color,
        g.color != Color::default(),
      ),
      summary: color_summary(g.color),
      values: colors(g.color),
      keys_ms: grade_keys.clone(),
    });
    let f = &g.filters;
    modules.push(Module {
      section: Section::Filters,
      label: "Effects",
      field: Some("filters"),
      status: Status::new(
        has_filters(&shot.filters)
          || shot
            .grade_keys
            .iter()
            .any(|k| has_filters(&k.grade.filters)),
        b.filters,
        has_filters(f),
      ),
      summary: if has_filters(f) {
        filter_summary(f)
      } else {
        "None".into()
      },
      values: filters(f),
      keys_ms: grade_keys,
    });
    let look = &recipe.look;
    let g = recipe.grade(time as f64);
    let mut values = colors(g.color);
    values.extend(filters(&g.filters));
    modules.push(Module {
      section: Section::Look,
      label: "Global look",
      field: Some("look"),
      status: Status::new(
        look.color != Color::default()
          || has_filters(&look.filters)
          || look.grade_keys.iter().any(|k| has_grade(&k.grade)),
        look.bypass,
        has_grade(&g),
      ),
      summary: if has_filters(&g.filters) {
        filter_summary(&g.filters)
      } else {
        color_summary(g.color)
      },
      values,
      keys_ms: look
        .grade_keys
        .iter()
        .map(|k| k.time_ms)
        .filter(|&t| t <= timing.duration_ms())
        .collect(),
    });
    let sample = timing.sample(time as f64);
    let row = self.current_edit().map_or(p.row, |edit| edit.row);
    let overlap = sample.first.row == row && sample.second.is_some();
    let from = self.shot_id(self.visible[row]);
    let next = self.visible.get(row + 1).map(|&i| self.shot_id(i));
    let join = next
      .map(|to| recipe.transition(from, to))
      .unwrap_or_default();
    let mut values = vec![
      ("From", from.to_owned()),
      ("To", next.unwrap_or("End").to_owned()),
      ("Duration", format!("{} ms", join.duration_ms)),
    ];
    let mut times = Vec::new();
    if next.is_some() {
      let begin = timing.start_ms(row + 1);
      times.push(begin);
      if join.duration_ms > 0 {
        values.push(("Curve", join.curve.description()));
        times.push(timing.transition_midpoint(row));
        times.push(timing.end_ms(row));
      }
      values.push(("Start", format_time(begin)));
    }
    modules.push(Module {
      section: Section::Transition,
      label: "Transition",
      field: None,
      status: Status::new(join.kind != TransitionKind::Cut, false, overlap),
      summary: if overlap {
        format!("{:?}  {:.0}%", sample.kind, sample.video_progress() * 100.)
      } else if next.is_none() {
        "End".into()
      } else {
        format!("{:?}", join.kind)
      },
      values,
      keys_ms: times,
    });
    Some(Inspector {
      shot_id: id,
      source_file: self.clip_at(key).recording_name(),
      retained: source,
      output: start..end,
      time_ms: time,
      source_ms: timing.source_ms(p.row, time),
      shot_ms: local,
      modules,
    })
  }

  pub(super) fn inspect_state(&self) -> Result<Value, String> {
    let info = self
      .shot_readout()
      .ok_or("Open a sequence to inspect a shot.")?;
    let changes = self
      .tape
      .changes()
      .map(|(applied, lines)| json!({"applied":applied,"changes":lines}))
      .collect::<Vec<_>>();
    let mut inspector = json!(info);
    inspector["audio"] = self.inspected_audio();
    inspector["video"] = self.inspected_video();
    inspector["transition"] = self.inspected_transition();
    Ok(json!({"inspector":inspector,
      "comparison":self.comparison_readout(),
      "overlap":self.monitor_overlap(info.time_ms, self.tape.timing().sample(info.time_ms as f64)),
      "section":self.studio.section,"history":changes,
      "preview_layer_changes":self.tape.historical.map(|_| &self.tape.layers.preview_changes),
      "key_navigation":info.key_navigation(self.studio.section, self.tape_duration()),
      "version":self.preview.as_ref().and_then(|p|p.version),"unsaved":self.sequence_changed(),
      "music_changed":self.sequence_music_changed(),"can_undo":self.can_revisit_order(false),"can_redo":self.can_revisit_order(true)}))
  }
}
