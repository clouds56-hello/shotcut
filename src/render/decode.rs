use super::process::{Process, ffmpeg, local};
use super::{Frame, Image, Picture, Plan, check};
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{ChildStderr, ChildStdout, Stdio};
use std::sync::atomic::AtomicBool;

const DECODE_ERROR: &str = "Cannot decode a source frame.";

pub(super) struct Sources {
  first: Option<Decoder>,
  second: Option<Decoder>,
  width: u32,
  hardware: bool,
}

impl Sources {
  pub(super) fn new(width: u32, hardware: bool) -> Self {
    Self {
      first: None,
      second: None,
      width,
      hardware: hardware && cfg!(target_os = "macos"),
    }
  }

  pub(super) fn read(
    &mut self,
    plan: &Plan,
    picture: &Picture,
    cancel: &AtomicBool,
  ) -> Result<(&Frame, Option<&Frame>), String> {
    // Promote the incoming stream at the end of a transition. A cut opens
    // one replacement decoder. A hold just returns the previous buffer.
    if self
      .second
      .as_ref()
      .is_some_and(|d| d.row == picture.first.row)
    {
      std::mem::swap(&mut self.first, &mut self.second);
    }
    if picture.second.is_none() {
      self.second = None;
    }
    let mut read = |slot: &mut Option<Decoder>, image: &Image| -> Result<(), String> {
      let shot = plan.shot(image.row)?;
      let path = &shot.path;
      // Keep one decoded frame throughout a still. Camera motion, grade
      // and transition progress continue to use the real timeline clock.
      let ms = if shot.still { 0. } else { image.source_ms };
      let mut attempt = |hardware: bool| {
        if slot
          .as_ref()
          .is_none_or(|d| d.row != image.row || d.needs_seek(ms))
        {
          *slot = Some(Decoder::open(path, image.row, ms, self.width, hardware)?);
        }
        slot.as_mut().unwrap().advance(ms, cancel)
      };
      match attempt(self.hardware) {
        Err(_) if self.hardware => {
          check(cancel)?;
          self.hardware = false;
          *slot = None;
          let mut software = Decoder::open(path, image.row, ms, self.width, false)?;
          software.advance(ms, cancel)?;
          *slot = Some(software);
          Ok(())
        }
        result => result,
      }
    };
    read(&mut self.first, &picture.first)?;
    if let Some(image) = &picture.second {
      read(&mut self.second, image)?;
    }
    Ok((
      &self.first.as_ref().unwrap().frame,
      self.second.as_ref().map(|d| &d.frame),
    ))
  }
}

struct Decoder {
  row: usize,
  process: Process,
  pixels: ChildStdout,
  info: BufReader<ChildStderr>,
  next: Option<Stamp>,
  last_ms: Option<f64>,
  frame: Frame,
}

struct Stamp {
  ms: f64,
  width: u32,
  height: u32,
}

fn stamp(line: &str) -> Option<Stamp> {
  if !line.starts_with("[Parsed_showinfo_") {
    return None;
  }
  let field = |name: &str| line.split_once(name)?.1.split_whitespace().next();
  let ms = field(" pts_time:")?.parse::<f64>().ok()? * 1000.0;
  let (w, h) = field(" s:")?.split_once('x')?;
  Some(Stamp {
    ms,
    width: w.parse().ok()?,
    height: h.parse().ok()?,
  })
}

impl Decoder {
  fn open(path: &Path, row: usize, ms: f64, width: u32, hardware: bool) -> Result<Self, String> {
    let mut command = ffmpeg();
    if hardware {
      command.args(["-hwaccel", "videotoolbox"]);
    }
    // Keep enough headroom for camera moves. At delivery resolutions allow
    // the compositor to sample a full 4K source even for 1080p output.
    let bound = if width <= 960 {
      width * 5 / 4
    } else {
      (width * 2).min(4096)
    };
    let flags = if width <= 960 {
      "fast_bilinear"
    } else {
      "bicubic"
    };
    let filter = format!(
      "scale=w=min(iw\\,{bound}):h=min(ih\\,{bound}):force_original_aspect_ratio=decrease:force_divisible_by=2:flags={flags},format=bgra,showinfo=checksum=0"
    );
    // Preserve presentation timestamps including VFR. Read a short preroll
    // so a seek between two frames selects the one on screen at that instant.
    let seek = ((ms - 100.0).max(0.0) / 1000.0).to_string();
    command
      .args(["-loglevel", "info", "-filter_threads", "1", "-threads", "4"])
      .args([
        "-copyts",
        "-start_at_zero",
        "-ss",
        &seek,
        "-protocol_whitelist",
        "file",
        "-i",
      ])
      .arg(local(path)?)
      .args(["-map", "0:v:0", "-an", "-sn", "-vf", &filter])
      .args([
        "-fps_mode",
        "passthrough",
        "-c:v",
        "rawvideo",
        "-threads:v",
        "1",
      ])
      .args(["-flush_packets", "1", "-f", "rawvideo", "pipe:1"])
      .stdout(Stdio::piped())
      .stderr(Stdio::piped());
    let mut process = Process::start(&mut command)?;
    let pixels = process.0.stdout.take().unwrap();
    let info = BufReader::new(process.0.stderr.take().unwrap());
    Ok(Self {
      row,
      process,
      pixels,
      info,
      next: None,
      last_ms: None,
      frame: Frame {
        width: 0,
        height: 0,
        bgra: Vec::new(),
      },
    })
  }

  fn needs_seek(&self, ms: f64) -> bool {
    self
      .last_ms
      .is_some_and(|last| ms < last || ms - last > 1000.0)
  }

  fn read_stamp(&mut self, cancel: &AtomicBool) -> Result<Option<Stamp>, String> {
    let mut bytes = Vec::new();
    loop {
      check(cancel)?;
      bytes.clear();
      if self
        .info
        .read_until(b'\n', &mut bytes)
        .map_err(|_| DECODE_ERROR)?
        == 0
      {
        self.process.finish(cancel, DECODE_ERROR)?;
        return Ok(None);
      }
      let line = String::from_utf8_lossy(&bytes);
      if line.starts_with("[Parsed_showinfo_") && line.contains(" n:") {
        let header = stamp(&line).ok_or(DECODE_ERROR)?;
        if !(1..=4096).contains(&header.width) || !(1..=4096).contains(&header.height) {
          return Err("Invalid decoded frame dimensions.".into());
        }
        return Ok(Some(header));
      }
    }
  }

  fn advance(&mut self, ms: f64, cancel: &AtomicBool) -> Result<(), String> {
    if self.last_ms.is_none() {
      self.next = self.read_stamp(cancel)?;
    }
    // Timeline timestamps are integer milliseconds. Include a sub-ms PTS
    // remainder (for instance frame 1 at 33.333 ms on the 30 fps grid).
    while self
      .next
      .as_ref()
      .is_some_and(|s| self.last_ms.is_none() || s.ms < ms.floor() + 1.0)
    {
      check(cancel)?;
      let header = self.next.take().unwrap();
      self.frame.width = header.width;
      self.frame.height = header.height;
      self
        .frame
        .bgra
        .resize((header.width * header.height * 4) as usize, 0);
      self
        .pixels
        .read_exact(&mut self.frame.bgra)
        .map_err(|_| DECODE_ERROR)?;
      self.next = self.read_stamp(cancel)?;
      self.last_ms = Some(ms);
    }
    if self.last_ms.is_none() {
      return Err(DECODE_ERROR.into());
    }
    self.last_ms = Some(ms);
    Ok(())
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn reads_presentation_time_and_post_rotation_size() {
    let header = stamp(
      "[Parsed_showinfo_2 @ x] n:   0 pts:  1090 pts_time:0.55 fmt:bgra sar:1/1 s:720x1280 i:P",
    )
    .unwrap();
    assert_eq!((header.ms, header.width, header.height), (550., 720, 1280));
    assert!(stamp("[Parsed_showinfo_2 @ x] config in time_base: 1/60").is_none());
  }
}
