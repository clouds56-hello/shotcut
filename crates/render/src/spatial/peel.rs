//! Resolve translucent intersections at each coverage sample. Behind a
//! bounded number of exact hits, keep the ordinary sorted tail. A flat
//! shot never initializes these pipelines or scratch textures.
use super::*;
use review_core::{Faces, Geometry};

// Per-sample bytes: two pairs of depth and priority (4 bytes each), one
// linear layer and one linear accumulation target (8 bytes each).
const BYTES_PER_SAMPLE: u64 = 32;
const BUDGET: u64 = 128 * 1024 * 1024;
const MAX_PEELS: usize = 6;
pub(super) const ORDER: Format = Format::Rgba8Unorm;

/// Bound the absolute slopes of the displacement in both texture
/// directions. On either triangle the derivatives are the horizontal
/// and vertical edge differences. A displacement with Lipschitz
/// constant below one in the max norm cannot fold the panel. Leave
/// a small margin for the vertex buffer's single precision.
fn single_sheet(grid: &review_core::Mesh) -> bool {
  if grid.amount == 0. {
    return true;
  }
  let width = usize::from(grid.columns);
  let mut x = [0_f64; 2];
  let mut y = x;
  for (i, p) in grid.offsets.iter().enumerate() {
    for k in 0..2 {
      if i % width != 0 {
        x[k] = x[k].max(f64::from((p[k] - grid.offsets[i - 1][k]).abs()));
      }
      if i >= width {
        y[k] = y[k].max(f64::from((p[k] - grid.offsets[i - width][k]).abs()));
      }
    }
  }
  (0..2).all(|k| {
    grid.amount * (x[k] * f64::from(grid.columns - 1) + y[k] * f64::from(grid.rows - 1)) < 0.999
  })
}

fn possible_hits(surface: &Surface) -> usize {
  match (&*surface.geometry, &surface.grid) {
    (Geometry::Panel, None) => 1,
    (Geometry::Panel, Some(grid)) if single_sheet(grid) => 1,
    (Geometry::Panel, Some(grid)) => 2 * usize::from(grid.columns - 1) * usize::from(grid.rows - 1),
    (Geometry::Box | Geometry::Sphere | Geometry::Cylinder, _) => {
      if surface.faces == Faces::Both {
        2
      } else {
        1
      }
    }
    (Geometry::Indexed { triangles, .. }, _) => triangles.len(),
  }
}

/// Depth writes protect opaque fragments in any order. Once a partial
/// contribution has been blended, every subsequent hit must lie on or
/// ahead of it. Equal depths follow the original drawing order.
pub(super) fn layers(scene: &StagePass) -> usize {
  let mut count = 0;
  let mut ordered = true;
  let mut near = f64::NEG_INFINITY;
  let mut solid_overlap = false;
  for surface in &scene.surfaces {
    let [low, high] = surface.depth_range;
    ordered &= low >= near;
    if surface.input.is_none() && surface.tint[3] >= 1. {
      // A solid may coincide with the last translucent fragment.
      // Resolve that fragment too before drawing the solid background.
      solid_overlap |= low <= near;
    } else {
      let hits = possible_hits(surface);
      count += hits.min(MAX_PEELS + 1);
      ordered &= hits == 1;
      near = near.max(high);
    }
    if !ordered && count > MAX_PEELS {
      return MAX_PEELS;
    }
  }
  if ordered {
    0
  } else {
    count
      .saturating_sub(usize::from(!solid_overlap))
      .min(MAX_PEELS)
  }
}

fn band_height(size: Size, samples: u32) -> u32 {
  let max =
    (BUDGET / (BYTES_PER_SAMPLE * u64::from(size.width) * u64::from(samples))).max(1) as u32;
  size.height.div_ceil(size.height.div_ceil(max))
}

struct Pipelines {
  previous: wgpu::BindGroupLayout,
  first: wgpu::RenderPipeline,
  next: wgpu::RenderPipeline,
  tail: super::Pipelines,
  beneath: Fullscreen,
  resolve: Fullscreen,
}

impl Pipelines {
  fn new(gpu: &Gpu, surface: &wgpu::BindGroupLayout, samples: u32) -> Result<Self> {
    let device = &gpu.device;
    let errors = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let ms = samples > 1;
    let texture = |binding, sample_type| wgpu::BindGroupLayoutEntry {
      binding,
      visibility: wgpu::ShaderStages::FRAGMENT,
      ty: wgpu::BindingType::Texture {
        sample_type,
        view_dimension: wgpu::TextureViewDimension::D2,
        multisampled: ms,
      },
      count: None,
    };
    let previous = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
      label: Some("prior surface and film strip"),
      entries: &[
        texture(0, wgpu::TextureSampleType::Depth),
        texture(1, wgpu::TextureSampleType::Float { filterable: false }),
        wgpu::BindGroupLayoutEntry {
          binding: 2,
          visibility: wgpu::ShaderStages::VERTEX,
          ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
          },
          count: None,
        },
      ],
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
      label: Some("translucent surfaces"),
      bind_group_layouts: &[Some(surface), Some(&previous)],
      immediate_size: 0,
    });
    let load = if ms {
      include_str!("peel_ms.wgsl")
    } else {
      include_str!("peel_single.wgsl")
    };
    let shader = gpu.image_shader(
      "translucent surfaces",
      &[include_str!("stage.wgsl"), load, include_str!("peel.wgsl")].join("\n"),
    );
    let raster = Raster {
      gpu,
      shader: &shader,
      layout: &layout,
      count: samples,
      vertex: "strip_vertex",
    };
    let first = raster.pipeline("closest", true, true);
    let next = raster.pipeline("farther", true, true);
    let tail = super::Pipelines {
      opaque: raster.pipeline("rear_solid", true, false),
      fractional: raster.pipeline("rear_coverage", false, false),
    };
    let declaration = if ms {
      "@group(0) @binding(0) var image:texture_multisampled_2d<f32>;
       fn load_color(pixel:vec2<i32>,i:u32)->vec4<f32>{return textureLoad(image,pixel,i32(i));}"
    } else {
      "@group(0) @binding(0) var image:texture_2d<f32>;
       fn load_color(pixel:vec2<i32>,i:u32)->vec4<f32>{return textureLoad(image,pixel,0);}"
    };
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
      label: Some("composite depth layers"),
      source: wgpu::ShaderSource::Wgsl(
        format!(
          "const COUNT:u32={samples}u;\n{declaration}\n{}",
          include_str!("beneath.wgsl")
        )
        .into(),
      ),
    });
    let beneath = wgpu::BlendComponent {
      src_factor: wgpu::BlendFactor::OneMinusDstAlpha,
      dst_factor: wgpu::BlendFactor::One,
      operation: wgpu::BlendOperation::Add,
    };
    let beneath = Fullscreen::sampled(
      gpu,
      "accumulate",
      &shader,
      Some(wgpu::BlendState {
        color: beneath,
        alpha: beneath,
      }),
      samples,
    );
    let resolve = Fullscreen::sampled(gpu, "resolve_strip", &shader, None, 1);
    if let Some(e) = pollster::block_on(errors.pop()) {
      bail!("{e}");
    }
    Ok(Self {
      previous,
      first,
      next,
      tail,
      beneath,
      resolve,
    })
  }
}

struct Strip {
  y: u32,
  height: u32,
  previous: [wgpu::BindGroup; 2],
}

struct Targets {
  size: Size,
  samples: u32,
  z: [wgpu::TextureView; 2],
  order: [wgpu::TextureView; 2],
  layer: wgpu::TextureView,
  composite: wgpu::TextureView,
  read_layer: wgpu::BindGroup,
  read_composite: wgpu::BindGroup,
  strips: Vec<Strip>,
}

impl Targets {
  fn new(gpu: &Gpu, size: Size, samples: u32, pipelines: &Pipelines) -> Result<Self> {
    let height = band_height(size, samples);
    let view = |format| -> Result<wgpu::TextureView> {
      Ok(
        gpu
          .multisample(
            Size { height, ..size },
            format,
            Uses::RENDER_ATTACHMENT | Uses::TEXTURE_BINDING,
            samples,
          )?
          .create_view(&Default::default()),
      )
    };
    let z = [view(DEPTH)?, view(DEPTH)?];
    let order = [view(ORDER)?, view(ORDER)?];
    let layer = view(LINEAR)?;
    let composite = view(LINEAR)?;
    let read = |pipeline: &Fullscreen, view: &wgpu::TextureView| {
      gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("depth layer"),
        layout: &pipeline.layout(),
        entries: &[wgpu::BindGroupEntry {
          binding: 0,
          resource: wgpu::BindingResource::TextureView(view),
        }],
      })
    };
    let read_layer = read(&pipelines.beneath, &layer);
    let read_composite = read(&pipelines.resolve, &composite);
    let strips = (0..size.height)
      .step_by(height as usize)
      .map(|y| {
        // Transform the entire gate onto the smaller attachment. Project
        // then clip, including off-axis samples for the active pupil.
        let scale = size.height as f32 / height as f32;
        let gate = [1., scale, 0., 1. - scale + 2. * y as f32 / height as f32];
        let buffer = gpu
          .device
          .create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("film strip"),
            contents: bytemuck::bytes_of(&gate),
            usage: wgpu::BufferUsages::UNIFORM,
          });
        let previous = std::array::from_fn(|i| {
          gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("prior surface"),
            layout: &pipelines.previous,
            entries: &[
              wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&z[i]),
              },
              wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&order[i]),
              },
              wgpu::BindGroupEntry {
                binding: 2,
                resource: buffer.as_entire_binding(),
              },
            ],
          })
        });
        Strip {
          y,
          height: height.min(size.height - y),
          previous,
        }
      })
      .collect();
    Ok(Self {
      size,
      samples,
      z,
      order,
      layer,
      composite,
      read_layer,
      read_composite,
      strips,
    })
  }
}

#[derive(Default)]
pub(super) struct Peeling {
  single: Option<Pipelines>,
  aa: Option<Pipelines>,
  targets: Option<Targets>,
}

impl Peeling {
  pub(super) fn release(&mut self) {
    self.targets = None;
  }

  pub(super) fn prepare(
    &mut self,
    gpu: &Gpu,
    size: Size,
    samples: u32,
    surface: &wgpu::BindGroupLayout,
  ) -> Result<()> {
    let set = if samples > 1 {
      &mut self.aa
    } else {
      &mut self.single
    };
    if set.is_none() {
      *set = Some(Pipelines::new(gpu, surface, samples)?);
    }
    if !self
      .targets
      .as_ref()
      .is_some_and(|t| t.size == size && t.samples == samples)
    {
      self.release();
      let pipelines = if samples > 1 { &self.aa } else { &self.single };
      self.targets = Some(Targets::new(
        gpu,
        size,
        samples,
        pipelines.as_ref().unwrap(),
      )?);
    }
    Ok(())
  }

  pub(super) fn draw(
    &self,
    encoder: &mut wgpu::CommandEncoder,
    output: &wgpu::TextureView,
    items: &[Item],
    pupil: u32,
    count: usize,
  ) -> usize {
    let t = self.targets.as_ref().expect("prepared depth layers");
    let p = if t.samples > 1 {
      self.aa.as_ref()
    } else {
      self.single.as_ref()
    }
    .unwrap();
    let load = |first| {
      if first {
        wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
      } else {
        wgpu::LoadOp::Load
      }
    };
    for strip in &t.strips {
      for i in 0..=count {
        let current = i % 2;
        let tail = i == count;
        let mut attachments = [Some(clear(&t.layer)), None];
        if !tail {
          attachments[1] = Some(clear(&t.order[current]));
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
          label: Some(if tail {
            "deep background"
          } else {
            "next surface"
          }),
          color_attachments: if tail {
            &attachments[..1]
          } else {
            &attachments
          },
          depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: &t.z[current],
            depth_ops: Some(wgpu::Operations {
              load: wgpu::LoadOp::Clear(0.),
              store: if tail {
                wgpu::StoreOp::Discard
              } else {
                wgpu::StoreOp::Store
              },
            }),
            stencil_ops: None,
          }),
          ..Default::default()
        });
        pass.set_bind_group(1, &strip.previous[1 - current], &[]);
        if tail {
          p.tail.draw_tail(&mut pass, items, pupil);
        } else {
          pass.set_pipeline(if i == 0 { &p.first } else { &p.next });
          for item in items {
            pass.set_bind_group(0, &item.group, &[]);
            item.shape.draw(&mut pass, pupil);
          }
        }
        drop(pass);
        p.beneath
          .write_view(encoder, &t.composite, &t.read_layer, load(i == 0), None);
      }
      p.resolve.write_view(
        encoder,
        output,
        &t.read_composite,
        load(strip.y == 0),
        Some((strip.y, t.size.width, strip.height)),
      );
    }
    t.strips.len() * (2 * (count + 1) + 1)
  }
}

fn clear(view: &wgpu::TextureView) -> wgpu::RenderPassColorAttachment<'_> {
  wgpu::RenderPassColorAttachment {
    view,
    depth_slice: None,
    resolve_target: None,
    ops: wgpu::Operations {
      load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
      store: wgpu::StoreOp::Store,
    },
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn strips_cover_every_row_under_a_fixed_attachment_budget() {
    for (width, height) in [
      (1, 1),
      (1280, 720),
      (1920, 1080),
      (2560, 1440),
      (3840, 2160),
      (3841, 2161),
      (8192, 8192),
    ] {
      for samples in [1, 4] {
        let h = band_height(Size { width, height }, samples);
        assert!(h > 0 && h <= height);
        assert!(u64::from(width * h * samples) * BYTES_PER_SAMPLE <= BUDGET);
        assert_eq!(
          (0..height)
            .step_by(h as usize)
            .map(|y| h.min(height - y))
            .sum::<u32>(),
          height
        );
      }
    }
  }
}
