//! Locate the per-frame DJI metadata. A cursor only reads the movie
//! tables, calibration and a bounded window of orientation packets. In particular,
//! the video payload and the trailing camera log are never buffered.
use anyhow::{Context, Result, bail, ensure};
use review_core::Time;
#[cfg(unix)]
use std::os::unix::fs::FileExt;
use std::{fs::File, ops::Range};

#[cfg(windows)]
trait ReadAt {
  fn read_exact_at(&self, data: &mut [u8], offset: u64) -> std::io::Result<()>;
}
#[cfg(windows)]
impl ReadAt for File {
  fn read_exact_at(&self, mut data: &mut [u8], mut offset: u64) -> std::io::Result<()> {
    use std::os::windows::fs::FileExt;
    while !data.is_empty() {
      let n = self.seek_read(data, offset)?;
      if n == 0 {
        return Err(std::io::ErrorKind::UnexpectedEof.into());
      }
      data = &mut data[n..];
      offset += n as u64;
    }
    Ok(())
  }
}

const MOVIE_LIMIT: u64 = 64 * 1024 * 1024;
const SAMPLE_LIMIT: u32 = 256 * 1024;
const COUNT_LIMIT: usize = 2_000_000;

fn bytes<const N: usize>(s: &[u8], i: usize) -> Result<[u8; N]> {
  Ok(
    s.get(i..)
      .and_then(|b| b.first_chunk())
      .context("truncated OSV table")?
      .to_owned(),
  )
}
fn u32_at(s: &[u8], i: usize) -> Result<u32> {
  Ok(u32::from_be_bytes(bytes(s, i)?))
}
fn u64_at(s: &[u8], i: usize) -> Result<u64> {
  Ok(u64::from_be_bytes(bytes(s, i)?))
}

fn header(raw: &[u8], available: u64) -> Result<([u8; 4], u64, u64)> {
  let (len, head) = match u32_at(raw, 0)? {
    0 => (available, 8),
    1 => (u64_at(raw, 8)?, 16),
    n => (u64::from(n), 8),
  };
  ensure!(len >= head && len <= available, "invalid OSV box size");
  Ok((bytes(raw, 4)?, len, head))
}

fn next<'a>(raw: &mut &'a [u8]) -> Result<([u8; 4], &'a [u8])> {
  let (kind, len, head) = header(raw, raw.len() as u64)?;
  let (data, rest) = raw.split_at(len as usize);
  *raw = rest;
  Ok((kind, &data[head as usize..]))
}
fn child<'a>(mut raw: &'a [u8], key: &[u8; 4]) -> Result<&'a [u8]> {
  while !raw.is_empty() {
    let (kind, payload) = next(&mut raw)?;
    if &kind == key {
      return Ok(payload);
    }
  }
  bail!("missing OSV {} box", String::from_utf8_lossy(key))
}

struct Movie {
  tables: Vec<u8>,
  payloads: Vec<Range<u64>>,
}

impl Movie {
  fn read(file: &File) -> Result<Self> {
    let mut pos = 0;
    let end = file.metadata()?.len();
    let mut tables = Vec::new();
    let mut payloads = Vec::new();
    let mut boxes = 0;
    while pos < end {
      boxes += 1;
      ensure!(boxes <= 4096, "too many top-level OSV boxes");
      let mut raw = [0; 16];
      let count = (end - pos).min(16) as usize;
      file.read_exact_at(&mut raw[..count], pos)?;
      let (kind, len, head) = header(&raw[..count], end - pos)?;
      match &kind {
        b"moov" => {
          ensure!(
            tables.is_empty() && len > head && len <= MOVIE_LIMIT,
            "unexpected OSV movie table size"
          );
          tables.resize((len - head) as usize, 0);
          file.read_exact_at(&mut tables, pos + head)?;
        }
        b"mdat" => payloads.push(pos + head..pos + len),
        _ => {}
      }
      pos += len;
    }
    ensure!(
      !tables.is_empty() && !payloads.is_empty(),
      "missing OSV movie or media data"
    );
    Ok(Self { tables, payloads })
  }

  fn metadata(&self) -> Result<(&[u8], u32)> {
    let mut tracks = self.tables.as_slice();
    while !tracks.is_empty() {
      let (kind, t) = next(&mut tracks)?;
      if &kind != b"trak" {
        continue;
      }
      let media = child(t, b"mdia")?;
      let table = child(child(media, b"minf")?, b"stbl")?;
      let desc = child(table, b"stsd")?;
      // A second stripped metadata track can follow the complete one.
      if desc.get(12..16) != Some(b"djmd") {
        continue;
      }
      ensure!(u32_at(desc, 4)? == 1, "ambiguous OSV metadata description");
      let h = child(media, b"mdhd")?;
      let scale = match h.first() {
        Some(0) => u32_at(h, 12)?,
        Some(1) => u32_at(h, 20)?,
        _ => bail!("invalid OSV media header"),
      };
      return Ok((table, scale));
    }
    bail!("missing OSV djmd calibration and attitude track")
  }
}

pub(super) struct Index {
  pub step: Time,
  samples: Vec<(u64, u32)>,
}

impl Index {
  pub fn open(file: &File, duration: Time) -> Result<Self> {
    let movie = Movie::read(file)?;
    let (table, scale) = movie.metadata()?;
    let sizes = child(table, b"stsz")?;
    let fixed = u32_at(sizes, 4)?;
    let count = u32_at(sizes, 8)? as usize;
    ensure!(
      (1..=COUNT_LIMIT).contains(&count) && (fixed != 0 || sizes.len() == 12 + count * 4),
      "invalid OSV metadata sample count"
    );
    let times = child(table, b"stts")?;
    ensure!(
      u32_at(times, 4)? == 1 && u32_at(times, 8)? as usize == count,
      "expected constant-rate OSV metadata"
    );
    let step = Time::new(u32_at(times, 12)?.into(), scale)?;
    ensure!(
      (1. / 240.0..=1.).contains(&step.as_seconds()) && step.times(count as u64)? == duration,
      "OSV metadata and video clocks disagree"
    );
    let (offsets, width) = match child(table, b"co64") {
      Ok(data) => (data, 8),
      Err(_) => (child(table, b"stco")?, 4),
    };
    let chunks = u32_at(offsets, 4)? as usize;
    ensure!(
      chunks > 0 && chunks <= count && offsets.len() == 8 + chunks * width,
      "invalid OSV chunk count"
    );
    let chunk_map = child(table, b"stsc")?;
    let runs = u32_at(chunk_map, 4)? as usize;
    ensure!(
      runs > 0 && runs <= chunks && chunk_map.len() == 8 + runs * 12 && u32_at(chunk_map, 8)? == 1,
      "invalid OSV chunk map"
    );
    let mut samples = Vec::with_capacity(count);
    for run in 0..runs {
      let entry = 8 + run * 12;
      let first = u32_at(chunk_map, entry)? as usize;
      let limit = if run + 1 == runs {
        chunks + 1
      } else {
        u32_at(chunk_map, entry + 12)? as usize
      };
      let each = u32_at(chunk_map, entry + 4)? as usize;
      ensure!(
        first < limit
          && limit <= chunks + 1
          && each > 0
          && each <= (count - samples.len()) / (limit - first)
          && u32_at(chunk_map, entry + 8)? == 1,
        "invalid OSV chunk run"
      );
      for chunk in first..limit {
        let start = 8 + (chunk - 1) * width;
        let mut at = if width == 8 {
          u64_at(offsets, start)?
        } else {
          u64::from(u32_at(offsets, start)?)
        };
        let m = movie.payloads.partition_point(|r| r.end <= at);
        let payload = movie.payloads.get(m).context("OSV sample outside media")?;
        for _ in 0..each {
          let size = if fixed != 0 {
            fixed
          } else {
            u32_at(sizes, 12 + samples.len() * 4)?
          };
          ensure!(
            (1..=SAMPLE_LIMIT).contains(&size)
              && payload.contains(&at)
              && u64::from(size) <= payload.end - at,
            "invalid OSV telemetry range"
          );
          samples.push((at, size));
          at += u64::from(size);
        }
      }
    }
    ensure!(samples.len() == count, "incomplete OSV metadata index");
    Ok(Self { step, samples })
  }

  pub fn count(&self) -> usize {
    self.samples.len()
  }

  pub fn frame(&self, at: Time) -> Result<usize> {
    let frame = at.units_floor(self.step.scale())? / self.step.ticks();
    ensure!(
      self.step.times(frame)? == at,
      "OSV lens timestamp is off the metadata clock"
    );
    Ok(usize::try_from(frame)?)
  }
  pub fn packet(&self, file: &File, frame: usize) -> Result<Vec<u8>> {
    let &(offset, size) = self
      .samples
      .get(frame)
      .context("OSV attitude missing for video frame")?;
    let mut data = vec![0; size as usize];
    file.read_exact_at(&mut data, offset)?;
    Ok(data)
  }
}
