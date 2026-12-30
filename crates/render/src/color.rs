use crate::{Gpu, Input, fullscreen::Fullscreen};
use anyhow::{Result, ensure};
use review_core::{CubeInfo, Grade, GradeSpace, Sample, TableSpace};
use wgpu::{TextureUsages as Uses, util::DeviceExt};

impl Gpu {
  /// Red varies fastest, followed by green, then blue. Keep output values
  /// outside the unit interval until the display or encoding transform.
  pub fn upload_cube(&self, info: CubeInfo, rgba: &[[f32; 4]]) -> Result<Input> {
    let n = info.edge;
    ensure!(
      info.valid()
        && n <= self.device.limits().max_texture_dimension_3d
        && rgba.len() == n.pow(3) as usize,
      "invalid 3D color table dimensions"
    );
    let mut values = Vec::<u16>::with_capacity(rgba.len() * 4);
    for &v in rgba.iter().flatten() {
      ensure!(
        v.abs() <= 65504.,
        "color table sample outside the half-float range"
      );
      values.push(half::f16::from_f32(v).to_bits());
    }
    let texture = self.device.create_texture(&wgpu::TextureDescriptor {
      label: Some("RGB color table"),
      size: wgpu::Extent3d {
        width: n,
        height: n,
        depth_or_array_layers: n,
      },
      mip_level_count: 1,
      sample_count: 1,
      dimension: wgpu::TextureDimension::D3,
      format: wgpu::TextureFormat::Rgba16Float,
      usage: Uses::TEXTURE_BINDING | Uses::COPY_DST,
      view_formats: &[],
    });
    self.queue.write_texture(
      texture.as_image_copy(),
      bytemuck::cast_slice(&values),
      wgpu::TexelCopyBufferLayout {
        offset: 0,
        bytes_per_row: Some(n * 8),
        rows_per_image: Some(n),
      },
      texture.size(),
    );
    Ok(Input {
      texture,
      cube: Some(info),
      straight: false,
      eyes: None,
      chroma: None,
      orientation: [1., 0., 0., 1.],
    })
  }
}

pub(super) struct Grading {
  pipeline: Fullscreen,
  sampler: wgpu::Sampler,
  empty_table: Input,
  empty_image: Input,
}

impl Grading {
  pub(super) fn new(gpu: &Gpu) -> Result<Self> {
    let pipeline = Fullscreen::with_transfer(gpu, "Color grade", include_str!("color.wgsl"));
    let sampler = gpu.device.create_sampler(&wgpu::SamplerDescriptor {
      mag_filter: wgpu::FilterMode::Linear,
      min_filter: wgpu::FilterMode::Linear,
      ..Default::default()
    });
    let empty_table = gpu.upload_cube(
      CubeInfo {
        edge: 2,
        min: [0.; 3],
        max: [1.; 3],
      },
      &[[0.; 4]; 8],
    )?;
    let empty_image = gpu.upload(
      review_core::Size {
        width: 1,
        height: 1,
      },
      &[0; 4],
    )?;
    Ok(Self {
      pipeline,
      sampler,
      empty_table,
      empty_image,
    })
  }

  pub(super) fn draw(
    &self,
    gpu: &Gpu,
    encoder: &mut wgpu::CommandEncoder,
    output: &wgpu::Texture,
    picture: Option<&Input>,
    table: Option<&Input>,
    (grade, at): (&Grade<Sample>, review_core::Time),
  ) -> Result<()> {
    ensure!(
      table.is_some() == grade.active_table().is_some(),
      "missing color table input"
    );
    let image = picture.unwrap_or(&self.empty_image);
    let cube = table.unwrap_or(&self.empty_table);
    let info = cube
      .cube
      .ok_or_else(|| anyhow::anyhow!("expected 3D table data"))?;
    let vector = |channels: [f64; 3], v: f64| {
      [
        channels[0] as f32,
        channels[1] as f32,
        channels[2] as f32,
        v as f32,
      ]
    };
    let lut = grade.active_table();
    let scale = |i: usize| 1. / (info.max[i] - info.min[i]);
    let display = grade.space == GradeSpace::Display;
    // Balance represents channel offsets in display stops. Keep linear
    // exposure exact and use an SDR gamma for the display controls.
    let balance = [
      0.23 * grade.temperature + 0.09 * grade.tint,
      -0.14 * grade.tint,
      -0.23 * grade.temperature + 0.09 * grade.tint,
    ];
    let gains = balance.map(|offset| {
      if display {
        (grade.exposure / 2.2 + offset).exp2()
      } else {
        (grade.exposure + offset * 2.2).exp2()
      }
    });
    // Time is a reduced fraction. Derive an exactly representable seed
    // from that local time, independent of presentation or seek order.
    let ticks = at.ticks();
    let phase = ((ticks ^ (ticks >> 32)) as u32).wrapping_mul(0x9e37_79b9) ^ at.scale();
    let params = [
      vector(grade.slope, grade.glow),
      vector(grade.offset, grade.amount),
      vector(grade.power, grade.saturation),
      [
        grade.contrast as f32,
        grade.pivot as f32,
        lut.map_or(0., |l| l.amount as f32),
        f32::from(lut.is_some_and(|l| l.space == TableSpace::Srgb)),
      ],
      [info.min[0], info.min[1], info.min[2], info.edge as f32],
      [scale(0), scale(1), scale(2), f32::from(picture.is_none())],
      [
        output.width() as f32,
        output.height() as f32,
        f32::from(display),
        (phase & 0x00ff_ffff) as f32,
      ],
      vector(gains, grade.sharpen),
      [
        grade.shadows as f32,
        grade.highlights as f32,
        grade.vignette as f32,
        grade.grain as f32,
      ],
    ];
    let buffer = gpu
      .device
      .create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("color grade controls"),
        contents: bytemuck::cast_slice(&params),
        usage: wgpu::BufferUsages::UNIFORM,
      });
    let frame = image.texture.create_view(&Default::default());
    let lookup = cube.texture.create_view(&Default::default());
    let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
      label: Some("color grade inputs"),
      layout: &self.pipeline.layout(),
      entries: &[
        wgpu::BindGroupEntry {
          binding: 0,
          resource: wgpu::BindingResource::TextureView(&frame),
        },
        wgpu::BindGroupEntry {
          binding: 1,
          resource: wgpu::BindingResource::TextureView(&lookup),
        },
        wgpu::BindGroupEntry {
          binding: 2,
          resource: wgpu::BindingResource::Sampler(&self.sampler),
        },
        wgpu::BindGroupEntry {
          binding: 3,
          resource: buffer.as_entire_binding(),
        },
      ],
    });
    self.pipeline.draw(encoder, output, &group);
    Ok(())
  }
}
