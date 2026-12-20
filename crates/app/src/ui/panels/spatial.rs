//! Show the shared mesh, its particular material and the lights affecting it.
use super::*;
use review_core::{Emitter, Layer, Lighting, Material, Transform};

fn swatch(values: [f32; 3]) -> Div {
  let [r, g, b] = values.map(|c| (c.clamp(0., 1.).powf(1. / 2.2) * 255.).round() as u32);
  div()
    .size(px(10.))
    .rounded(px(3.))
    .flex_none()
    .bg(rgb((r << 16) | (g << 8) | b))
    .border_1()
    .border_color(rgb(EDGE))
}
fn tint(name: &'static str, rgb: [f32; 3]) -> Div {
  row()
    .gap_1()
    .flex_none()
    .h(px(22.))
    .child(txt(name, SOFT, 11.).flex_none())
    .child(space())
    .child(swatch(rgb))
    .child(mono(
      format!("{:.2}  {:.2}  {:.2}", rgb[0], rgb[1], rgb[2]),
      TEXT,
      10.,
    ))
}

pub(super) fn xyz([x, y, z]: [f64; 3]) -> String {
  format!("{x:.1}   {y:.1}   {z:.1}")
}

impl Review {
  pub(super) fn lighting_details(
    &self,
    scene: &Id,
    lighting: &Lighting,
    cx: &mut Context<Self>,
  ) -> Div {
    let mut section = section()
      .child(
        row()
          .child(heading(Icon::Light, "Lighting"))
          .child(space())
          .child(txt("Preview only", SOFT, 10.5)),
      )
      .child(tint("Ambient", lighting.ambient));
    if lighting.use_parent {
      section = section.child(detail("Placed instances use the outer scene's lighting."));
    }
    for (i, light) in lighting.lights.iter().enumerate() {
      let muted = self
        .model
        .visibility
        .unlit
        .contains(&(scene.clone(), light.id.clone()));
      let (kind, info) = match light.source {
        Emitter::Directional { toward } => ("Directional".into(), format!("To   {}", xyz(toward))),
        Emitter::Point { position, radius } => (
          format!("Point · r {radius:.0}"),
          format!("XYZ  {}", xyz(position)),
        ),
      };
      section = section.child(
        column()
          .flex_none()
          .py(px(3.))
          .gap(px(1.))
          .child(
            row()
              .gap_1()
              .child(swatch(light.color))
              .child(strong(
                light.id.to_string(),
                if muted { DIM } else { TEXT },
                12.,
              ))
              .child(space())
              .child(mono(format!("{:.2}×", light.intensity), SOFT, 10.5))
              .child(
                button(
                  cx,
                  ("light", i),
                  if muted { Icon::Hidden } else { Icon::Eye },
                  format!(
                    "{} {} in preview",
                    if muted { "Enable" } else { "Disable" },
                    light.id
                  ),
                  muted,
                  Action::PreviewLight {
                    scene: scene.clone(),
                    light: light.id.clone(),
                    enabled: muted,
                  },
                )
                .size(px(23.)),
              ),
          )
          .child(
            row()
              .child(txt(kind, if muted { DIM } else { BLUE }, 11.))
              .child(space())
              .when(muted, |r| r.child(txt("Off", AMBER, 11.))),
          )
          .child(mono(info, SOFT, 10.5)),
      );
    }
    section
  }

  pub(super) fn instance_details(
    &self,
    layer: &Layer,
    local: Option<Time>,
    cx: &mut Context<Self>,
  ) -> Div {
    let mut body = column().flex_none().gap(px(2.)).pb(px(5.));
    let Ok(entry) = self.model.project.get(&layer.source) else {
      return body;
    };
    let at = layer
      .timing(local.unwrap_or_default())
      .map(|t| t.input)
      .unwrap_or(layer.offset);
    if let Object::Geometry(g) = &entry.object {
      let mat = layer
        .material
        .as_ref()
        .cloned()
        .unwrap_or_else(Material::default);
      body = body
        .child(self.link(&layer.source, Time::ZERO, "instance-shape", cx))
        .child(field("Shape", g.label()))
        .child(field(
          "Shading",
          if mat.unlit { "Unlit" } else { "Diffuse" },
        ))
        .child(field(
          "Faces",
          match mat.faces {
            review_core::Faces::Both => "Both",
            review_core::Faces::Front => "Front",
            review_core::Faces::Back => "Back",
          },
        ))
        .child(tint("Albedo", mat.albedo));
      if let Some(id) = mat.texture {
        body = body
          .child(txt("Texture", SOFT, 11.))
          .child(self.link(&id, at, "instance-map", cx));
      }
    } else {
      let (icon, label) = kind(&entry.object);
      body = body
        .child(
          row()
            .gap_1()
            .child(icon.draw(SOFT, 14.))
            .child(txt(label, SOFT, 11.)),
        )
        .child(self.link(&layer.source, at, "spatial-artwork", cx));
    }
    body
  }
}

pub(super) fn angles(t: Transform) -> Div {
  row()
    .child(txt("Yaw / Pitch", SOFT, 10.5))
    .child(space())
    .child(mono(format!("{:.1}°  {:.1}°", t.yaw, t.pitch), TEXT, 10.5))
}
