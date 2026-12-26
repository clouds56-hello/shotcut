//! Show the shared mesh, its particular material and the lights affecting it.
use super::*;
use review_core::{Emitter, Layer, LightContribution, Lighting, Material};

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
    at: Time,
    cx: &mut Context<Self>,
  ) -> Div {
    let mut section = section()
      .child(
        row()
          .child(heading(Icon::Light, "Lighting"))
          .child(space())
          .child(txt("Preview only", SOFT, 10.5))
          .when(!lighting.lights.is_empty(), |r| {
            r.child(self.scene_jump(SceneSection::Lighting, SceneSection::Layers, cx))
          }),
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
      let (mut kind, info) = match light.source {
        Emitter::Directional { toward } => ("Directional".into(), format!("To   {}", xyz(toward))),
        Emitter::Point { position, radius } => (
          format!("Point · r {radius:.0}"),
          format!("XYZ  {}", xyz(position)),
        ),
      };
      match light.contribution {
        LightContribution::Both => {}
        LightContribution::Diffuse => kind.push_str(" · Diffuse"),
        LightContribution::Specular => kind.push_str(" · Specular"),
      }
      let keys = light.intensity.keys().len();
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
              .when(keys > 0, |r| {
                r.child(txt(format!("{keys} keys"), BLUE, 10.5))
              })
              .child(mono(format!("{:.2}×", light.intensity.at(at)), SOFT, 10.5))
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

  pub(super) fn instance_input(
    &self,
    layer: &Layer,
    input: &Object,
    at: Time,
    cx: &mut Context<Self>,
  ) -> Div {
    let body = column().flex_none().gap(px(2.)).pb(px(5.));
    if let Object::Geometry(g) = input {
      body
        .child(self.link(&layer.source, Time::ZERO, "instance-shape", cx))
        .child(field("Shape", g.label()))
    } else {
      let (icon, label) = kind(input);
      body
        .child(
          row()
            .gap_1()
            .child(icon.draw(SOFT, 14.))
            .child(txt(label, SOFT, 11.)),
        )
        .child(self.link(&layer.source, at, "spatial-artwork", cx))
    }
  }

  pub(super) fn material_details(&self, layer: &Layer, at: Time, cx: &mut Context<Self>) -> Div {
    let default = Material::default();
    let mat = layer.material.as_ref().unwrap_or(&default);
    column()
      .flex_none()
      .gap(px(2.))
      .pb(px(5.))
      .child(field(
        "Shading",
        if mat.unlit {
          "Unlit"
        } else if mat.specular.is_some() {
          "Glossy"
        } else {
          "Diffuse"
        },
      ))
      .child(field(
        "Faces",
        match mat.faces {
          review_core::Faces::Both => "Both",
          review_core::Faces::Front => "Front",
          review_core::Faces::Back => "Back",
        },
      ))
      .child(tint("Albedo", mat.albedo))
      .when_some(mat.specular, |body, highlight| {
        body
          .child(tint("Specular", highlight.color))
          .child(field("Exponent", highlight.exponent.to_string()))
          .when(mat.unlit, |body| {
            body.child(detail("Unlit skips highlights."))
          })
      })
      .when_some(mat.texture.as_ref(), |body, id| {
        body
          .child(txt("Texture", SOFT, 11.))
          .child(self.link(id, at, "instance-map", cx))
      })
  }
}
