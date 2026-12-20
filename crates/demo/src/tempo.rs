//! Time the entrance to the first chime. Inside the grid, hold the close-up
//! only after focus has reached the passengers. The taking camera continues
//! its own movement when the wide shot pauses.
use super::*;

fn retime(owner: &str, layer: Option<&str>, beats: &[(u64, u64, f64)]) -> Edit {
  Edit::SetTimeMap {
    id: id(owner),
    layer: layer.map(id),
    time_map: TimeMap(
      beats
        .iter()
        .map(|&(at, input, speed)| TimeKey {
          at: Time::millis(at),
          input: Time::millis(input),
          speed: Some(speed),
        })
        .collect(),
    ),
  }
}

pub(super) fn timing() -> Vec<Edit> {
  vec![
    retime("opening", None, &[(0, 0, 0.25), (2500, 2500, 1.75)]),
    retime(
      "split",
      None,
      &[(0, 0, 1.4), (1000, 1250, 1.), (2500, 2500, 0.78)],
    ),
    retime(
      "windows",
      Some("ne"),
      &[
        (0, 0, 1.7),
        (1000, 1780, 0.),
        (1625, 1780, 0.),
        (2500, 2500, 1.),
      ],
    ),
    retime(
      "wide",
      None,
      &[
        (0, 0, 0.65),
        (1250, 2000, 0.),
        (1750, 2000, 0.),
        (3500, 3500, 1.),
      ],
    ),
  ]
}
