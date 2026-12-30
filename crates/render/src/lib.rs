//! Render evaluated pictures without a display or editor session.
#![forbid(unsafe_code)]
mod blur;
mod color;
mod fullscreen;
mod gpu;
mod graph;
mod observer;
pub use observer::{
  GridLines, GuideLayer, GuideLight, GuideLink, Guides, LayerHit, Observer, Outline, Overview,
  Point,
};
mod artwork;
mod measure;
mod panorama;
mod pipeline;
pub use panorama::{Capture, Fisheye, HeadingFilter, PanoramaGate, RowOrientations};
mod pool;
mod scopes;
pub use artwork::AlphaBounds;
mod spatial;
pub use scopes::{ColorReport, Excursions, Histogram};
mod transition;
mod video;
pub use video::VideoMatrix;

use anyhow::{Result, bail};
#[cfg(windows)]
pub use gpu::{DecoderFormat, UploadCost};
pub use gpu::{Download, Gpu, Input, Pixels};
pub use graph::fitted_gate;
use graph::{Graph, Pass, Quad};
use pipeline::Pipeline;
use pool::{Image, Pool};
use review_core::{Picture, Sample, Size};
pub use transition::transition_weight;
use wgpu::TextureUsages as Uses;

pub struct Renderer {
  gpu: Gpu,
  compose: Pipeline,
  transition: transition::Transition,
  panorama: panorama::Projector,
  blur: blur::Blur,
  grading: color::Grading,
  meter: measure::Meter<ColorReport>,
  artwork: measure::Meter<AlphaBounds>,
  export: Pipeline,
  targets: Pool,
  layer_targets: observer::picking::LayerTargets,
  spatial: Option<spatial::Spatial>,
}

pub struct Rendered {
  color: Image,
  // Keep angular calibration with the surface, never decoder textures.
  captures: Vec<(Sample, Capture)>,
  pub size: Size,
  pub passes: usize,
}

impl Rendered {
  /// Keep the frame alive until commands using this view have been submitted.
  pub fn linear_view(&self) -> wgpu::TextureView {
    self.color.input.texture.create_view(&Default::default())
  }
}

impl Renderer {
  pub fn new() -> Result<Self> {
    let gpu = Gpu::new()?;
    let errors = gpu.device.push_error_scope(wgpu::ErrorFilter::Validation);
    let compose = Pipeline::new(&gpu, false);
    let export = Pipeline::new(&gpu, true);
    let transition = transition::Transition::new(&gpu);
    let panorama = panorama::Projector::new(&gpu);
    let blur = blur::Blur::new(&gpu);
    let grading = color::Grading::new(&gpu)?;
    if let Some(error) = pollster::block_on(errors.pop()) {
      bail!("{error}")
    }
    Ok(Self {
      gpu,
      compose,
      transition,
      panorama,
      blur,
      grading,
      meter: scopes::meter(),
      artwork: artwork::meter(),
      export,
      targets: Pool::default(),
      layer_targets: Default::default(),
      spatial: None,
    })
  }

  pub fn gpu(&self) -> &Gpu {
    &self.gpu
  }

  pub fn target_allocations(&self) -> usize {
    self.targets.allocations()
  }

  /// Render on the GPU. Only an explicit capture transfers pixels to the CPU.
  pub fn render(
    &mut self,
    picture: &Picture,
    size: Size,
    source: &mut impl FnMut(&Gpu, &Sample) -> Result<Input>,
  ) -> Result<Rendered> {
    self.compose_picture(picture, None, size, source)
  }

  /// Both sides share the graph, including decoded samples and filmed clips.
  pub fn compose_picture(
    &mut self,
    picture: &Picture,
    transition: Option<&review_core::Outgoing>,
    size: Size,
    source: &mut impl FnMut(&Gpu, &Sample) -> Result<Input>,
  ) -> Result<Rendered> {
    self.execute(Graph::build(picture, transition, size)?, size, source, None)
  }

  /// Render the delivered frame, including sequence processing after joins.
  pub fn render_frame(
    &mut self,
    frame: &review_core::Frame,
    size: Size,
    source: &mut impl FnMut(&Gpu, &Sample) -> Result<Input>,
  ) -> Result<Rendered> {
    self.execute(Graph::frame(frame, size)?, size, source, None)
  }

  pub fn observe(
    &mut self,
    picture: &Picture,
    size: Size,
    observer: Observer,
    source: &mut impl FnMut(&Gpu, &Sample) -> Result<Input>,
  ) -> Result<(Rendered, Guides)> {
    self.observe_scene(None, picture, size, observer, source)
  }

  /// Supply the declaration to reserve stable inspection slots for layers
  /// that are outside the current sample or hidden by the reviewer.
  pub fn observe_scene(
    &mut self,
    project: Option<&review_core::Project>,
    picture: &Picture,
    size: Size,
    observer: Observer,
    source: &mut impl FnMut(&Gpu, &Sample) -> Result<Input>,
  ) -> Result<(Rendered, Guides)> {
    let (graph, mut guides) = Graph::observe(picture, size, observer, project)?;
    Ok((
      self.execute(graph, size, source, Some(&mut guides))?,
      guides,
    ))
  }

  fn execute(
    &mut self,
    graph: Graph,
    size: Size,
    source: &mut impl FnMut(&Gpu, &Sample) -> Result<Input>,
    mut observer: Option<&mut Guides>,
  ) -> Result<Rendered> {
    let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
    let mut results: Vec<Option<Image>> = Vec::with_capacity(graph.passes.len());
    let releases = graph.releases();
    let mut passes = 0;
    let mut captures = vec![];
    for (index, pass) in graph.passes.iter().enumerate() {
      let get = |i: usize| &results[i].as_ref().expect("live input").input;
      let output = match pass {
        Pass::Source {
          input,
          table,
          spherical,
        } => {
          let data = source(&self.gpu, input)?;
          anyhow::ensure!(
            data.cube.is_some() == *table && data.eyes.is_some() == *spherical,
            "source '{}' has the wrong texture type",
            input.media
          );
          if let Some(eyes) = &data.eyes {
            captures.push((input.clone(), eyes.capture));
          }
          Image::external(data)
        }
        Pass::Spatial(scene) => {
          let output = self.targets.take(&self.gpu, scene.size)?;
          if self.spatial.is_none() {
            self.spatial = Some(spatial::Spatial::new(&self.gpu)?);
          }
          let layers = if let Some(guides) = observer.as_deref_mut()
            && scene.surfaces.iter().any(|s| s.slot != 0)
          {
            passes += 1;
            Some(self.layer_targets.begin(&self.gpu, scene.size, guides)?)
          } else {
            None
          };
          passes += self.spatial.as_mut().expect("created pipeline").draw(
            &self.gpu,
            &mut encoder,
            &self.targets,
            spatial::Outputs {
              color: &output.input.texture,
              layers,
            },
            scene,
            get,
          )?;
          output
        }
        Pass::Composite { size, .. }
        | Pass::Panorama { size, .. }
        | Pass::Transition { size, .. }
        | Pass::Grade { size, .. }
        | Pass::Post { size, .. }
        | Pass::Blur { size, .. } => {
          passes += 1;
          let output = self.targets.take(&self.gpu, *size)?;
          let texture = &output.input.texture;
          match pass {
            Pass::Composite { draws, .. } => {
              self.compose.draw(
                &self.gpu,
                &mut encoder,
                texture,
                draws
                  .iter()
                  .map(|draw| (get(draw.input), draw.quad, None, draw.mesh.as_ref())),
              );
              if let Some(guides) = observer.as_deref_mut()
                && draws.iter().any(|d| d.slot != 0)
              {
                let target = self.layer_targets.begin(&self.gpu, *size, guides)?;
                self.compose.identify(
                  &self.gpu,
                  &mut encoder,
                  &target,
                  draws
                    .iter()
                    .filter(|draw| draw.slot != 0)
                    .map(|draw| (get(draw.input), draw)),
                );
                passes += 1;
              }
            }
            Pass::Panorama {
              input,
              camera,
              water,
              ..
            } => self.panorama.draw(
              &self.gpu,
              &mut encoder,
              texture,
              get(*input),
              *camera,
              *water,
            )?,
            Pass::Transition {
              inputs,
              blend,
              progress,
              ..
            } => self.transition.draw(
              &self.gpu,
              &mut encoder,
              texture,
              inputs.map(get),
              *blend,
              *progress,
            ),
            Pass::Blur {
              input,
              sigma,
              horizontal,
              ..
            } => self.blur.draw(
              &self.gpu,
              &mut encoder,
              texture,
              get(*input),
              *sigma,
              *horizontal,
            ),
            Pass::Grade {
              at,
              input,
              table,
              grade,
              ..
            } => self.grading.draw(
              &self.gpu,
              &mut encoder,
              texture,
              input.map(get),
              table.map(get),
              (grade, *at),
            )?,
            Pass::Post { input, effect, .. } => self.compose.draw(
              &self.gpu,
              &mut encoder,
              texture,
              [(get(*input), Quad::FULL, Some(*effect), None)],
            ),
            _ => unreachable!(),
          }
          output
        }
      };
      results.push(Some(output));
      for &old in &releases[index] {
        results[old] = None;
      }
    }
    self.gpu.queue.submit([encoder.finish()]);
    let color = results
      .pop()
      .flatten()
      .expect("graph has a final composite");
    Ok(Rendered {
      color,
      captures,
      size,
      passes,
    })
  }

  pub fn capture(&self, frame: &Rendered) -> Result<Pixels> {
    let texture = self.gpu.texture(
      frame.size,
      gpu::SRGB,
      Uses::RENDER_ATTACHMENT | Uses::COPY_SRC,
    )?;
    let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
    self.export.draw(
      &self.gpu,
      &mut encoder,
      &texture,
      [(&frame.color.input, Quad::FULL, None, None)],
    );
    self.gpu.readback(encoder, &texture)
  }
}
