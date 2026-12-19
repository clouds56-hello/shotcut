//! Reuse a rig's named parameters for light on individual parts and for a
//! focus pull across the assembled shot. Neither changes coverage at the mesh.
use super::*;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Light {
  parameter: String,
  rgb: [f32; 3],
  #[serde(skip)]
  index: usize,
}

#[derive(Deserialize, Serialize)]
#[serde(untagged, deny_unknown_fields)]
pub(super) enum Focus {
  Ramp {
    sigma: f32,
    hold_through: usize,
    clear_by: Option<usize>,
    soft_by: Option<usize>,
  },
  Curve {
    sigma: f32,
    parameter: String,
    #[serde(skip)]
    index: usize,
  },
}

impl Focus {
  pub(super) fn bind(&mut self, version: u32, parameters: &[Parameter]) -> Result<Option<usize>> {
    match self {
      Self::Ramp {
        sigma,
        hold_through,
        clear_by,
        soft_by,
      } => {
        ensure!(
          (0.0..=32.).contains(sigma)
            && clear_by
              .xor(*soft_by)
              .is_some_and(|end| end > *hold_through),
          "Invalid focus change."
        );
        Ok(None)
      }
      Self::Curve {
        sigma,
        parameter,
        index,
      } => {
        ensure!(
          version >= 2,
          "A focus parameter requires motion scene version 2."
        );
        *index = parameters
          .iter()
          .position(|p| p.id == *parameter)
          .context("Unknown focus parameter.")?;
        ensure!(
          (0.0..=32.).contains(sigma) && parameters[*index].samples.iter().all(|v| *v >= 0.),
          "Invalid focus curve."
        );
        Ok(Some(*index))
      }
    }
  }
}

impl Shot {
  pub fn focus_sigma(&self, frame: usize, strengths: &[f32]) -> f32 {
    match &self.focus {
      None => 0.,
      Some(Focus::Curve { sigma, index, .. }) => {
        (sigma * self.parameters[*index].samples[frame] * strengths[*index]).min(32.)
      }
      Some(Focus::Ramp {
        sigma,
        hold_through,
        clear_by,
        soft_by,
      }) => {
        let end = clear_by.or(*soft_by).unwrap();
        let fraction =
          (frame.saturating_sub(*hold_through) as f32 / (end - hold_through) as f32).min(1.);
        let amount = if clear_by.is_some() {
          1. - fraction
        } else {
          fraction
        };
        amount * sigma
      }
    }
  }

  pub(super) fn blur(&self, frame: usize, strengths: &[f32], render_width: u32) -> f32 {
    self.focus_sigma(frame, strengths) * render_width as f32 / self.size[0] as f32
  }

  pub fn focus_parameter(&self) -> Option<&str> {
    match &self.focus {
      Some(Focus::Curve { parameter, .. }) => Some(parameter),
      _ => None,
    }
  }
}

impl Layer {
  pub(super) fn bind_lights(&mut self, version: u32, parameters: &[Parameter]) -> Result<()> {
    ensure!(
      version >= 2 || self.lighting.is_empty(),
      "Layer lighting requires motion scene version 2."
    );
    let mut used = HashSet::new();
    for light in &mut self.lighting {
      light.index = parameters
        .iter()
        .position(|p| p.id == light.parameter)
        .context("Unknown light parameter.")?;
      ensure!(
        used.insert(light.index) && light.rgb.iter().all(|x| x.abs() <= 8.),
        "Repeated or invalid light on {}.",
        self.id
      );
    }
    Ok(())
  }

  pub fn lit_by(&self, index: usize) -> bool {
    self.lighting.iter().any(|t| t.index == index)
  }

  pub fn has_lights(&self) -> bool {
    !self.lighting.is_empty()
  }

  pub fn rgb_gain(&self, shot: &Shot, frame: usize, strengths: &[f32]) -> [f32; 3] {
    let mut rgb = [1.; 3];
    for light in &self.lighting {
      let value = shot.parameters[light.index].samples[frame] * strengths[light.index];
      for (gain, channel) in rgb.iter_mut().zip(light.rgb) {
        *gain += value * channel;
      }
    }
    rgb.map(|c| c.clamp(0., 8.))
  }
}
