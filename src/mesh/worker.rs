use super::*;
use crate::render::Frame;
use std::sync::{
  Arc,
  mpsc::{self, Receiver, SyncSender},
};

pub struct Picture {
  pub left: Option<Frame>,
  pub right: Frame,
  pub bounds: Option<[f32; 4]>,
  pub highlight: Option<Highlight>,
  pub reference_error: Option<String>,
}

pub enum Answer {
  Frame(Picture),
  Hits(Vec<Hit>),
  Coverage(Vec<Highlight>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Scan {
  pub slot: usize,
  pub start: usize,
}

#[derive(Clone)]
pub struct Request {
  pub scan: Option<Scan>,
  pub point: Option<[f32; 2]>,
  pub highlight: Option<usize>,
  pub draw: Draw,
  pub timeline: Option<Draw>,
  pub retry_reference: bool,
}

struct Loaded {
  shot: usize,
  device: device::Device,
  reference: Option<Result<Vec<u8>, String>>,
}

impl Loaded {
  fn render(&mut self, shot: &Shot, request: Request) -> Result<Answer> {
    let draw = &request.draw;
    if let Some(point) = request.point {
      return self.device.pick(shot, draw, point).map(Answer::Hits);
    }
    if let Some(scan) = request.scan {
      // Bound each batch to keep seeking and normal playback responsive.
      // Use the preview device so these samples agree with highlighting.
      let begin = std::time::Instant::now();
      let mut pose = request.draw;
      let mut samples = Vec::new();
      for frame in (scan.start..shot.frames).take(16) {
        pose.frame = frame;
        samples.push(self.device.measure(shot, &pose, scan.slot, None)?);
        if begin.elapsed() >= std::time::Duration::from_millis(12) {
          break;
        }
      }
      return Ok(Answer::Coverage(samples));
    }
    let mut reference_error = None;
    let left = match draw.mode {
      Mode::Animated => None,
      Mode::Timeline => {
        let mut placed = request
          .timeline
          .context("The timeline animation is no longer available.")?;
        placed.frame = draw.frame;
        placed.backdrop = draw.backdrop;
        Some(self.device.inspect(shot, &placed, true)?.0)
      }
      Mode::Rigid => Some(self.device.inspect(shot, draw, false)?.0),
      Mode::Source => {
        // Cache failures too. A scrub through a broken comparison must
        // never decode a whole movie again on every frame.
        if request.retry_reference && matches!(self.reference, Some(Err(_))) {
          self.reference = None;
        }
        match self
          .reference
          .get_or_insert_with(|| device::reference(shot).map_err(|e| e.to_string()))
        {
          Ok(movie) => {
            let [width, height] = shot.reference_size;
            let length = width as usize * height as usize * 4;
            let start = draw.frame * length;
            Some(Frame {
              width,
              height,
              bgra: movie[start..start + length].to_vec(),
            })
          }
          Err(error) => {
            reference_error = Some(error.clone());
            None
          }
        }
      }
    };
    let (mut right, bounds) = self.device.inspect(shot, draw, true)?;
    let highlight = request
      .highlight
      .map(|slot| self.device.highlight(shot, draw, slot, &mut right))
      .transpose()?;
    Ok(Answer::Frame(Picture {
      left,
      right,
      bounds,
      highlight,
      reference_error,
    }))
  }
}

// The UI sends a single outstanding request. Scrubs coalesce in the view,
// keeping stale frames out of the queue. The renderer never leaves this thread.
pub struct Worker {
  pub requests: SyncSender<Request>,
  pub answers: Receiver<Result<Answer, String>>,
}

impl Worker {
  pub fn start(book: Arc<Book>) -> Result<Self> {
    let (requests, rx) = mpsc::sync_channel::<Request>(1);
    let (tx, answers) = mpsc::sync_channel(1);
    std::thread::Builder::new()
      .name("mesh-review".into())
      .spawn(move || {
        let mut cache: Option<Loaded> = None;
        while let Ok(request) = rx.recv() {
          let result = (|| -> Result<Answer> {
            let draw = &request.draw;
            let shot = &book.shots[draw.shot];
            if cache.as_ref().is_none_or(|v| v.shot != draw.shot) {
              drop(cache.take());
              cache = Some(Loaded {
                shot: draw.shot,
                device: device::Device::preview(shot)?,
                reference: None,
              });
            }
            cache.as_mut().unwrap().render(shot, request)
          })();
          if tx.send(result.map_err(|e| e.to_string())).is_err() {
            break;
          }
        }
      })?;
    Ok(Self { requests, answers })
  }
}
