//! Approximate the aperture's disc with a Gaussian of the same second
//! moment. Composite coplanar art before defocusing the premultiplied
//! result. Padding gives the lens access to contributions outside the gate.
use super::{Draw, Graph};
use anyhow::{Context, Result};
use review_core::{BlendMode, Picture, Size};

impl Graph {
  pub(super) fn expose(&mut self, p: &Picture, size: Size, mut draws: Vec<Draw>) -> Result<usize> {
    // A nested scene contributes real space, unlike a flattened shot clip.
    draws.sort_by(Draw::by_depth);
    if p.camera.lens.is_none_or(|l| l.aperture == 0.) {
      return Ok(self.composite(size, draws));
    }
    let output_scale = (f64::from(size.width) / f64::from(p.size.width))
      .min(f64::from(size.height) / f64::from(p.size.height));
    let mut stack = Vec::new();
    let mut iter = draws.into_iter().peekable();
    while let Some(first) = iter.next() {
      let z = first.z;
      let sigma =
        (0.5 * p.camera.blur_radius(z, p.content.size(), p.size) * output_scale).min(256.);
      if sigma < 0.18 {
        stack.push(first);
        continue;
      }
      // Blur each run of coplanar pictures with the same blend operator.
      // The result must still screen against everything behind the run.
      let blend = first.quad.blend;
      let transfer = first.quad.transfer;
      let mut group = vec![first];
      while let Some(item) =
        iter.next_if(|d| d.z == z && d.quad.blend == blend && d.quad.transfer == transfer)
      {
        group.push(item);
      }
      // Collapse each finished stack so a long shot needs a bounded set
      // of full-size soft layers in flight at any point in the graph.
      if stack.len() > 1 {
        let index = self.composite(size, std::mem::take(&mut stack));
        stack.push(Self::full(index));
      }
      if blend == BlendMode::Erase {
        // Erasing an empty surface would lose the mask. Accumulate the
        // union of coverage, soften it and erase the backdrop once.
        for item in &mut group {
          item.quad.blend = BlendMode::Normal;
        }
      }
      let mut softened = self.defocus(size, group, sigma)?;
      softened.quad.blend = blend;
      softened.quad.transfer = transfer;
      stack.push(softened);
    }
    Ok(self.composite(size, stack))
  }

  fn defocus(&mut self, size: Size, mut group: Vec<Draw>, sigma: f64) -> Result<Draw> {
    let pad = ((3. * sigma).ceil() as u32 + 2).next_multiple_of(16);
    let extend = |n: u32| {
      n.checked_add(2 * pad)
        .context("lens overscan exceeds canvas limits")
    };
    let padded = Size {
      width: extend(size.width)?,
      height: extend(size.height)?,
    };
    let scale = [
      size.width as f32 / padded.width as f32,
      size.height as f32 / padded.height as f32,
    ];
    for draw in &mut group {
      for (i, k) in scale.into_iter().enumerate() {
        draw.quad.center[i] *= k;
        draw.quad.x[i] *= k;
        draw.quad.y[i] *= k;
      }
    }
    let input = self.composite(padded, group);
    // The composite already filters in normalized UVs. Crop and upsample
    // together, avoiding a full-sized intermediate for a wide aperture.
    let (output, _) = self.blur(input, padded, padded, sigma)?;
    let mut cropped = Self::full(output);
    cropped.quad.x[0] /= scale[0];
    cropped.quad.y[1] /= scale[1];
    Ok(cropped)
  }
}
