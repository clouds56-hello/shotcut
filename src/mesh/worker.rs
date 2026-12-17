use super::*;
use crate::render::Frame;
use std::sync::{
  Arc,
  mpsc::{self, Receiver, SyncSender},
};

pub struct Picture {
  pub left: Option<Frame>,
  pub right: Frame,
}

struct Loaded {
  shot: usize,
  device: device::Device,
  reference: Option<Vec<u8>>,
}

impl Loaded {
  fn render(&mut self, shot: &Shot, draw: &Draw, timeline: Option<Draw>) -> Result<Picture> {
    let left = match draw.mode {
      Mode::Animated => None,
      Mode::Timeline => {
        let mut placed = timeline.context("The timeline animation is no longer available.")?;
        placed.frame = draw.frame;
        Some(self.device.render(shot, &placed, true)?)
      }
      Mode::Rigid => Some(self.device.render(shot, draw, false)?),
      Mode::Source => {
        if self.reference.is_none() {
          self.reference = Some(device::reference(shot)?);
        }
        let [width, height] = shot.reference_size;
        let length = width as usize * height as usize * 4;
        let start = draw.frame * length;
        let bgra = self.reference.as_ref().unwrap()[start..start + length].to_vec();
        Some(Frame {
          width,
          height,
          bgra,
        })
      }
    };
    Ok(Picture {
      left,
      right: self.device.render(shot, draw, true)?,
    })
  }
}

// The UI sends a single outstanding request. Scrubs coalesce in the view,
// keeping stale frames out of the queue. The renderer never leaves this thread.
pub struct Worker {
  pub requests: SyncSender<(Draw, Option<Draw>)>,
  pub answers: Receiver<Result<Picture, String>>,
}

impl Worker {
  pub fn start(book: Arc<Book>) -> Result<Self> {
    let (requests, rx) = mpsc::sync_channel::<(Draw, Option<Draw>)>(1);
    let (tx, answers) = mpsc::sync_channel(1);
    std::thread::Builder::new()
      .name("mesh-review".into())
      .spawn(move || {
        let mut cache: Option<Loaded> = None;
        while let Ok((draw, timeline)) = rx.recv() {
          let result = (|| -> Result<Picture> {
            let shot = &book.shots[draw.shot];
            if cache.as_ref().is_none_or(|v| v.shot != draw.shot) {
              drop(cache.take());
              cache = Some(Loaded {
                shot: draw.shot,
                device: device::Device::load(shot)?,
                reference: None,
              });
            }
            cache.as_mut().unwrap().render(shot, &draw, timeline)
          })();
          if tx.send(result.map_err(|e| e.to_string())).is_err() {
            break;
          }
        }
      })?;
    Ok(Self { requests, answers })
  }
}
