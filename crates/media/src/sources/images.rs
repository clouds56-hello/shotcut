//! A render can change on every sample. Keep its members in the same
//! verified still cache as ordinary pictures, with a smaller rolling
//! limit so a long moving input cannot fill it with old textures.
use super::{Cached, Sources, Stamp, verify};
use crate::FrameCost;
use anyhow::{Context, Result, ensure};
use review_core::{Id, Media, MediaKind, Title};
use review_render::{Gpu, Input};
use review_storage::Member;

const IMAGE_BUDGET: u64 = 512 * 1024 * 1024;
const FRAME_BUDGET: u64 = 80 * 1024 * 1024;
const FRAME_LIMIT: usize = 12;

pub(super) struct Texture {
  input: Input,
  member: bool,
}

impl Sources {
  pub(super) fn texture(
    &mut self,
    gpu: &Gpu,
    media: &Media,
    path: Member,
    stamp: Stamp,
    reads: &mut super::reads::Reads<'_>,
  ) -> Result<Input> {
    let member = self.render_timing.is_some();
    if member && let Some(cost) = &mut self.cost {
      cost.frames.get_or_insert_default().inputs += 1;
    }
    if let Some(item) = self.images.get_mut(&path)
      && item.matches(media, stamp)
    {
      if member && let Some(cost) = &mut self.cost {
        cost.frames.get_or_insert_default().hits += 1;
      }
      item.used = self.clock;
      return Ok(item.source.input.clone());
    }
    self.images.remove(&path);
    if !member {
      verify(&path, stamp, media, || true)?;
    }
    let input = match media.media {
      MediaKind::Image { size } => {
        let pixels = u64::from(size.width) * u64::from(size.height);
        ensure!(
          pixels <= 64 * 1024 * 1024,
          "image exceeds the still texture budget"
        );
        if member {
          self.make_frame_room(pixels * 4);
        }
        self.trim_images(IMAGE_BUDGET - pixels * 4);
        let mut cost = self
          .cost
          .as_mut()
          .and_then(|c| c.frames.as_mut())
          .filter(|_| member);
        let rgba = if member {
          reads
            .pixels(&path, stamp, media, cost.as_deref_mut())
            .with_context(|| format!("mismatched PNG frame '{}'", media.path))?
        } else {
          use image::ImageDecoder;
          let file = path.open_blocking(stamp)?;
          let decoder = image::ImageReader::new(std::io::BufReader::new(file.cursor()))
            .with_guessed_format()?
            .into_decoder()?;
          ensure!(
            decoder.dimensions() == (size.width, size.height),
            "image size differs from project"
          );
          let pixels = image::DynamicImage::from_decoder(decoder)?.into_rgba8();
          file.check_blocking()?;
          pixels
        };
        ensure!(
          rgba.dimensions() == (size.width, size.height),
          "image size differs from project"
        );
        FrameCost::measured(
          &mut cost,
          || gpu.upload(size, &rgba),
          |c, us| c.upload_us += us,
        )?
      }
      MediaKind::Lut3d { cube } => {
        let table = crate::cube::Cube::open(&path, stamp)?;
        ensure!(
          cube == table.info,
          "color table dimensions or domain differ from project"
        );
        self.trim_images(IMAGE_BUDGET - u64::from(cube.edge).pow(3) * 8);
        gpu.upload_cube(cube, &table.values)?
      }
      _ => unreachable!(),
    };
    self.images.insert(
      path,
      Cached {
        stamp,
        media: media.clone(),
        inserted: self.clock,
        used: self.clock,
        source: Texture {
          input: input.clone(),
          member,
        },
      },
    );
    Ok(input)
  }

  pub(super) fn image_bytes(&self) -> u64 {
    self
      .images
      .values()
      .map(|v| v.source.input.bytes())
      .chain(self.titles.values().map(|(_, i)| i.bytes()))
      .sum()
  }

  pub(super) fn frame_storage(&self, cost: &mut Option<FrameCost>) {
    for v in self.images.values().filter(|v| v.source.member) {
      let f = cost.get_or_insert_default();
      f.textures += 1;
      f.texture_bytes += v.source.input.bytes();
    }
  }

  // Reserve space before upload. A single large input may exceed the
  // rolling allowance, but still counts against the shared byte limit.
  fn make_frame_room(&mut self, bytes: u64) {
    let mut items = Vec::new();
    let mut total = bytes;
    for (path, item) in self.images.iter().filter(|(_, v)| v.source.member) {
      let size = item.source.input.bytes();
      total += size;
      items.push((item.used, path, size));
    }
    if items.len() < FRAME_LIMIT && total <= FRAME_BUDGET {
      return;
    }
    items.sort_unstable();
    let mut count = items.len();
    let mut remove = Vec::new();
    for (_, path, size) in items {
      if count < FRAME_LIMIT && total <= FRAME_BUDGET {
        break;
      }
      remove.push(path.clone());
      count -= 1;
      total -= size;
    }
    for path in remove {
      self.images.remove(&path);
    }
  }

  pub(super) fn title(&mut self, gpu: &Gpu, id: &Id, title: &Title) -> Result<Input> {
    if let Some((&used, _)) = self
      .titles
      .iter()
      .rev()
      .find(|(_, (cached, _))| title == cached)
    {
      let entry = self.titles.remove(&used).unwrap();
      let input = entry.1.clone();
      self.titles.insert(self.clock, entry);
      return Ok(input);
    }
    let rgba = crate::typography::rgba(id, title)?;
    if self.titles.len() >= 128 {
      self.titles.pop_first();
    }
    self.trim_images(IMAGE_BUDGET - rgba.len() as u64);
    let input = gpu.upload(title.size, &rgba)?;
    self
      .titles
      .insert(self.clock, (title.clone(), input.clone()));
    Ok(input)
  }

  fn trim_images(&mut self, limit: u64) {
    if self.image_bytes() <= limit {
      return;
    }
    let mut total = 0;
    let mut items = Vec::new();
    for (path, item) in &self.images {
      let cost = item.source.input.bytes();
      total += cost;
      items.push((item.used, Some(path.clone()), cost));
    }
    for (&used, (_, title)) in &self.titles {
      let cost = title.bytes();
      total += cost;
      items.push((used, None, cost));
    }
    items.sort_unstable();
    for (used, path, cost) in items {
      if total <= limit {
        break;
      }
      if let Some(path) = path {
        self.images.remove(&path);
      } else {
        self.titles.remove(&used);
      }
      total -= cost;
    }
  }
}
