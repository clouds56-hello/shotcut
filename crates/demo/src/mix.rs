//! Sound design for the cable-car crossing. Use a stereo wind bed and
//! two different trims of the same original wheel pass.
use super::*;
use music::RATE;
use std::f64::consts::TAU;

#[derive(Default)]
struct Air {
  fast: f64,
  slow: f64,
  smooth: f64,
}

impl Air {
  fn filter(&mut self, noise: f64) -> f64 {
    self.fast += 0.105 * (noise - self.fast);
    self.slow += 0.009 * (noise - self.slow);
    self.smooth += 0.13 * (self.fast - self.slow - self.smooth);
    self.smooth
  }
}

fn synthesize(dir: &Path) -> Result<()> {
  let mut seed = 78951u32;
  let mut noise = || {
    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
    (seed as i32) as f64 / f64::from(i32::MAX)
  };
  let mut breeze = [Air::default(), Air::default()];
  let mut shared = Air::default();
  let wind = (0..9 * RATE)
    .map(|i| {
      let t = f64::from(i) / f64::from(RATE);
      let gusts = 0.42 + 0.1 * (2.87 * t).sin() + 0.07 * (1.2 * t).cos();
      let wind = shared.filter(noise());
      std::array::from_fn(|c| (wind * 0.45 + breeze[c].filter(noise())) * gusts)
    })
    .collect::<Vec<_>>();
  music::write(&dir.join("treeline.wav"), &wind, 32000.)?;

  // A rolling bearing, air displaced by the cabin and two pairs of
  // impacts. Each impact excites several resonances of a steel frame.
  let mut air = Air::default();
  let wheels = (0..3 * RATE)
    .map(|i| {
      let t = f64::from(i) / f64::from(RATE);
      let pass = 1. / (1. + (2.8 * (t - 1.52)).powi(2));
      let mut sound = pass
        * (air.filter(noise()) * 0.46
          + 0.068 * (TAU * (137. - 3. * t) * t).sin()
          + 0.095 * (TAU * (81. - 1.7 * t) * t).sin());
      for (hit, level) in [(1.075, 0.6), (1.195, 0.82), (1.63, 0.7), (1.75, 0.94)] {
        let dt = t - hit;
        if dt < 0. {
          continue;
        }
        let strike = (1. - (-1800. * dt).exp()) * level;
        let mut body = 0.18 * noise() * (-95. * dt).exp();
        for (f, g, rate) in [
          (137., 0.21, 11.),
          (302., 0.088, 18.),
          (811., 0.055, 16.),
          (1743., 0.024, 7.),
        ] {
          body += g * (-dt * rate).exp() * (TAU * f * dt).sin();
        }
        sound += strike * body;
      }
      let sweep = 0.55 * (2. * (t - 1.4)).tanh();
      [sound * (1. - sweep), sound * (1. + sweep)]
    })
    .collect::<Vec<_>>();
  music::write(&dir.join("rollers.wav"), &wheels, 7800.)?;
  Ok(())
}

fn span(start: u64, duration: u64) -> Span {
  Span {
    start: Time::millis(start),
    duration: Time::millis(duration),
  }
}

fn volume(clock: VolumeClock, keys: &[(u64, f64)]) -> Envelope {
  Envelope {
    clock,
    keys: keys
      .iter()
      .map(|&(t, value)| Key {
        at: Time::millis(t),
        value,
        easing: Easing::Smooth,
      })
      .collect(),
  }
}

pub(super) fn build(dir: &Path, root: &MediaRoot) -> Result<Vec<Edit>> {
  synthesize(dir)?;
  let music = Sound {
    id: id("music"),
    source: id("bells"),
    span: span(0, 9000),
    gain: 0.8,
    balance: 0.,
    low_cut_hz: 0,
    offset: Time::ZERO,
    envelope: volume(
      VolumeClock::Placement,
      &[
        (0, 0.92),
        (1700, 1.),
        (2450, 0.34),
        (3600, 0.34),
        (4350, 1.),
        (5800, 0.94),
        (6510, 0.55),
        (7170, 0.93),
        (9000, 0.),
      ],
    ),
  };
  let wind = Sound {
    id: id("wind"),
    source: id("air"),
    span: span(0, 9000),
    gain: 0.62,
    balance: -0.15,
    low_cut_hz: 0,
    offset: Time::ZERO,
    envelope: volume(
      VolumeClock::Placement,
      &[
        (0, 0.),
        (520, 0.84),
        (4050, 0.6),
        (5570, 1.),
        (8100, 0.67),
        (9000, 0.),
      ],
    ),
  };
  let pass = Sound {
    id: id("tower"),
    source: id("pass"),
    span: span(2000, 2250),
    offset: Time::millis(250),
    gain: 0.82,
    balance: 0.12,
    low_cut_hz: 0,
    envelope: volume(
      VolumeClock::Recording,
      &[
        (0, 0.),
        (500, 0.),
        (925, 1.),
        (2000, 1.),
        (2470, 0.),
        (3000, 0.),
      ],
    ),
  };
  let distant = Sound {
    id: id("return"),
    span: span(5630, 1820),
    offset: Time::millis(395),
    gain: 0.36,
    balance: -0.42,
    low_cut_hz: 0,
    ..pass.clone()
  };
  Ok(vec![
    media(root, "air", "Wind in the firs", "treeline.wav")?,
    media(root, "rollers", "Lift wheels", "rollers.wav")?,
    object(
      "pass",
      "Crossing the tower",
      Object::Clip(Clip {
        source: id("rollers"),
        span: span(250, 2700),
        description: "A pair of wheels rolls past the cabin.".into(),
        moments: vec![Moment {
          at: Time::millis(825),
          text: "First contact".into(),
        }],
        suggested_camera: None,
        image_quality: None,
      }),
    ),
    Edit::SetAudio {
      id: id("film"),
      audio: vec![music, wind, pass, distant],
    },
  ])
}
