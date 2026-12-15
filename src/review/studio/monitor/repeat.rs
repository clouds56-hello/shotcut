use super::*;

// Store only short, complete passes. At 30 fps this is at most 46 pictures,
// under 96 MiB at 960 x 540 or two 640 x 360 images per picture. A longer
// pass streams again through the bounded queue while the previous one ends.
const REPLAY_MS: u64 = 1500;

pub(super) enum Repeat {
  Once,
  Stream,
  Buffered {
    frames: Vec<Picture>,
    cursor: Option<usize>,
  },
}

impl Repeat {
  pub(super) fn new(playback: &Playback) -> Self {
    let span = &playback.bounds;
    if !playback.looping || playback.rate != 1. {
      return Self::Once;
    }
    if playback.time != span.start || span.end - span.start > REPLAY_MS {
      return Self::Stream;
    }
    Self::Buffered {
      frames: Vec::new(),
      cursor: None,
    }
  }

  pub(super) fn rewind(&mut self) -> bool {
    match self {
      Self::Once => false,
      Self::Stream => true,
      Self::Buffered { frames, cursor } => {
        *cursor = Some(0);
        !frames.is_empty()
      }
    }
  }

  pub(super) fn receive(&mut self, rx: &Receiver<Event>) -> Result<Event, TryRecvError> {
    let Self::Buffered { frames, cursor } = self else {
      return rx.try_recv();
    };
    if let Some(index) = cursor {
      let Some(picture) = frames.get(*index) else {
        return Ok(Event::Complete);
      };
      *index += 1;
      return Ok(Event::Picture(picture.clone()));
    }
    // Save frames before presentation can drop any. A short loop fits in
    // one audio block, so the same player seeks back with the first picture.
    let event = rx.try_recv()?;
    if let Event::Picture(picture) = &event {
      frames.push(picture.clone());
    }
    Ok(event)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn only_complete_short_forward_loops_can_reuse_all_frames() {
    let mut p = Playback {
      time: 313,
      rate: 1.,
      bounds: 313..1813,
      looping: true,
    };
    assert!(matches!(Repeat::new(&p), Repeat::Buffered { .. }));
    p.time += 1;
    assert!(matches!(Repeat::new(&p), Repeat::Stream));
    p.time = 313;
    p.bounds.end += 1;
    assert!(matches!(Repeat::new(&p), Repeat::Stream));
    p.looping = false;
    assert!(matches!(Repeat::new(&p), Repeat::Once));
    p.looping = true;
    p.rate = -1.;
    assert!(matches!(Repeat::new(&p), Repeat::Once));
  }

  #[test]
  fn a_short_loop_replays_all_frames_after_the_decoder_has_gone() {
    let (tx, rx) = mpsc::channel();
    let mut repeat = Repeat::new(&Playback {
      time: 24,
      rate: 1.,
      bounds: 24..66,
      looping: true,
    });
    let image = display_image(render::Frame {
      width: 1,
      height: 1,
      bgra: vec![0; 4],
    })
    .unwrap();
    for at in [24, 33] {
      tx.send(Event::Picture(Picture {
        at,
        active: image.clone(),
        other: Some(image.clone()),
      }))
      .unwrap();
    }
    tx.send(Event::Complete).unwrap();
    drop(tx);
    for _ in 0..3 {
      for expected in [24, 33] {
        let Event::Picture(pair) = repeat.receive(&rx).unwrap() else {
          panic!()
        };
        assert_eq!(pair.at, expected);
        assert!(Arc::ptr_eq(&pair.active, &image));
        assert!(Arc::ptr_eq(pair.other.as_ref().unwrap(), &image));
      }
      assert!(matches!(repeat.receive(&rx), Ok(Event::Complete)));
      assert!(repeat.rewind());
    }
  }
}
