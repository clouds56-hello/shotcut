//! Isolate Windows decoder transfer time from disk access, decompression
//! and compositing. Use generated pixels with the same layout as 4K BGRA.
#![cfg(windows)]
use anyhow::Result;
use review_core::Size;
use review_render::Renderer;
use std::time::Instant;

#[test]
#[ignore = "run separately on an idle Windows GPU in a release build"]
fn measure_uhd_transfer() -> Result<()> {
  let renderer = Renderer::new()?;
  let gpu = renderer.gpu();
  let adapter = gpu.device.adapter_info();
  eprintln!(
    "Transfer on {:?} via {:?}",
    adapter.device_type, adapter.backend
  );
  let size = Size {
    width: 3840,
    height: 2160,
  };
  let pixels = (0..size.width * size.height * 4)
    .map(|n| (n % 239) as u8)
    .collect::<Vec<_>>();
  let layout = wgpu::TexelCopyBufferLayout {
    offset: 0,
    bytes_per_row: Some(size.width * 4),
    rows_per_image: None,
  };
  let create = || {
    gpu.device.create_texture(&wgpu::TextureDescriptor {
      label: Some("transfer check"),
      size: wgpu::Extent3d {
        width: size.width,
        height: size.height,
        depth_or_array_layers: 1,
      },
      dimension: wgpu::TextureDimension::D2,
      format: wgpu::TextureFormat::Bgra8UnormSrgb,
      mip_level_count: 1,
      sample_count: 1,
      usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
      view_formats: &[],
    })
  };
  let reused = create();
  let staging = gpu.device.create_buffer(&wgpu::BufferDescriptor {
    label: Some("transfer staging"),
    size: pixels.len() as u64,
    usage: wgpu::BufferUsages::MAP_WRITE | wgpu::BufferUsages::COPY_SRC,
    mapped_at_creation: true,
  });
  let wait = || gpu.device.poll(wgpu::PollType::wait_indefinitely());
  for mode in ["decoder", "allocate", "reuse", "queue"] {
    let mut stats: [Vec<u128>; 5] = std::array::from_fn(|_| Vec::new());
    for i in 0..72 {
      let start = Instant::now();
      let mut times = [0u128; 5];
      if mode == "decoder" {
        let input = gpu.upload_bgra(size, &pixels)?;
        times[2] = start.elapsed().as_micros();
        wait()?;
        std::hint::black_box(input);
      } else {
        let target = if mode == "allocate" {
          create()
        } else {
          reused.clone()
        };
        times[0] = start.elapsed().as_micros();
        let before = Instant::now();
        if mode == "queue" {
          gpu
            .queue
            .write_texture(target.as_image_copy(), &pixels, layout, target.size());
          times[1] = before.elapsed().as_micros();
          gpu.queue.submit([]);
        } else {
          staging
            .slice(..)
            .get_mapped_range_mut()?
            .copy_from_slice(&pixels);
          staging.unmap();
          times[1] = before.elapsed().as_micros();
          let mut encoder = gpu.device.create_command_encoder(&Default::default());
          encoder.copy_buffer_to_texture(
            wgpu::TexelCopyBufferInfo {
              buffer: &staging,
              layout,
            },
            target.as_image_copy(),
            target.size(),
          );
          gpu.queue.submit([encoder.finish()]);
          staging
            .slice(..)
            .map_async(wgpu::MapMode::Write, |result| result.unwrap());
        }
        times[2] = before.elapsed().as_micros() - times[1];
        wait()?;
        std::hint::black_box(target);
      }
      times[4] = start.elapsed().as_micros();
      times[3] = times[4] - times[..3].iter().sum::<u128>();
      if i >= 8 {
        for (stat, value) in stats.iter_mut().zip(times) {
          stat.push(value);
        }
      }
    }
    let medians = stats.map(|mut data| {
      data.sort_unstable();
      data[data.len() / 2] as f64 / 1000.
    });
    if mode == "decoder" {
      eprintln!(
        "Decoder medians in ms [upload, wait, total] {:?}",
        &medians[2..]
      );
    } else {
      eprintln!("{mode} medians in ms [allocate, write, queue, wait, total] {medians:?}");
    }
  }
  Ok(())
}
