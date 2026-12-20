//! Find where a selected part is actually exposed. Keep the full motion
//! measurement across seeks, but choose a peak within the current edit.
use super::*;
use crate::mesh::{Answer, Highlight, Scan};

pub(super) struct Exposure {
  pose: Draw,
  slot: usize,
  pub(super) samples: Vec<Highlight>,
}

impl Exposure {
  pub(super) fn status(&self, frames: usize, peak: Option<usize>) -> (&'static str, &'static str) {
    if self.samples.len() < frames {
      ("measuring", "Measuring")
    } else if peak.is_some() {
      ("visible", "Visible")
    } else if self.samples.iter().any(|s| s.exposed > 0) {
      ("outside_cut", "Outside cut")
    } else if self.samples.iter().any(|s| s.total > 0) {
      ("covered", "Fully covered")
    } else {
      ("empty", "No coverage")
    }
  }

  fn matches(&self, d: &Draw, slot: Option<usize>) -> bool {
    Some(self.slot) == slot
      && self.pose.shot == d.shot
      && self.pose.strengths == d.strengths
      && self.pose.visible == d.visible
      && self.pose.solo == d.solo
  }

  // Prefer a nearby frame on a plateau. If both distances agree, keep the
  // earlier one. Never land on a covered mark or an unplaced source frame.
  fn best(&self, at: usize, positions: Option<&[Option<u64>]>) -> Option<usize> {
    self
      .samples
      .iter()
      .enumerate()
      .filter(|(frame, h)| h.exposed > 0 && positions.is_none_or(|times| times[*frame].is_some()))
      .max_by_key(|(frame, h)| (h.exposed, std::cmp::Reverse((at.abs_diff(*frame), *frame))))
      .map(|(frame, _)| frame)
  }
}

impl Panel {
  pub(super) fn exposure_allowed(&self) -> Result<usize, &'static str> {
    let slot = self.parts.slot().ok_or("Select a part first.")?;
    if !self
      .draw
      .solo
      .map_or(self.draw.visible[slot], |i| i == slot)
    {
      return Err("Show this part or exit solo to measure its visible area.");
    }
    if self.parts.point().is_some() {
      return Err("Wait for the point selection.");
    }
    Ok(slot)
  }

  pub(super) fn in_placement(&self, frame: usize) -> bool {
    self
      .origin
      .as_ref()
      .is_none_or(|o| o.positions.nearest[frame].is_some())
  }

  pub(super) fn exposure_peak(&self) -> Option<usize> {
    let e = self.exposure.as_ref()?;
    if e.samples.len() != self.shot().frames {
      return None;
    }
    e.best(
      self.current_frame(),
      self.origin.as_ref().map(|o| o.positions.nearest.as_slice()),
    )
  }

  pub(super) fn find_part(&mut self) -> Result<(), String> {
    let slot = self.exposure_allowed()?;
    self.draw.frame = self.current_frame();
    self.start = None;
    self.error = None;
    self.notice = None;
    if self
      .exposure
      .as_ref()
      .is_none_or(|e| !e.matches(&self.draw, Some(slot)))
    {
      self.exposure = Some(Exposure {
        slot,
        pose: self.draw.clone(),
        samples: Vec::with_capacity(self.shot().frames),
      });
    } else if let Some(frame) = self.exposure_peak() {
      self.draw.frame = frame;
    }
    Ok(())
  }

  pub(super) fn retain_exposure(&mut self) {
    if let Some(e) = &self.exposure
      && (!e.matches(&self.draw, self.parts.slot())
        || (e.samples.len() < self.shot().frames
          && (self.playing() || e.pose.frame != self.draw.frame || self.parts.point().is_some())))
    {
      self.exposure = None;
    }
  }

  pub(super) fn exposure_request(&self) -> Option<Scan> {
    let e = self.exposure.as_ref()?;
    let start = e.samples.len();
    (start < self.shot().frames).then_some(Scan {
      slot: e.slot,
      start,
    })
  }

  pub(super) fn accept_exposure(
    &mut self,
    query: Scan,
    draw: &Draw,
    result: Result<Answer, String>,
  ) {
    if self.exposure_request() != Some(query)
      || self
        .exposure
        .as_ref()
        .is_none_or(|e| !e.matches(draw, Some(query.slot)))
    {
      return;
    }
    match result {
      Ok(Answer::Coverage(samples)) => {
        self.exposure.as_mut().unwrap().samples.extend(samples);
        if let Some(frame) = self.exposure_peak() {
          self.draw.frame = frame;
        }
      }
      Err(e) => {
        self.exposure = None;
        self.notice = Some(e);
      }
      _ => unreachable!("expected a part coverage measurement"),
    }
  }

  pub(super) fn exposure_state(&self, details: bool) -> Option<Value> {
    let e = self.exposure.as_ref()?;
    let peak = self.exposure_peak();
    let status = e.status(self.shot().frames, peak).0;
    let mut state = json!({"layer_id":self.shot().layers[e.slot].id,"status":status,
      "measured":e.samples.len(),"best_frame":peak,
      "best_exposed_px":peak.map(|i|e.samples[i].exposed as f64/255.)});
    if details {
      state["samples"] = Value::Array(
        e.samples
          .iter()
          .enumerate()
          .map(|(i, h)| {
            json!({
              "frame":i,"area_px":h.total as f64/255.,"exposed_px":h.exposed as f64/255.,
              "in_edit":self.origin.as_ref().map(|_|self.in_placement(i))
            })
          })
          .collect(),
      );
    }
    Some(state)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  #[test]
  fn find_part_uses_visible_area_near_the_playhead_and_respects_the_edit() {
    let e = Exposure {
      slot: 0,
      pose: Draw {
        shot: 0,
        frame: 0,
        mode: Mode::Source,
        wire: false,
        backdrop: Backdrop::Dark,
        strengths: vec![1.],
        visible: vec![true],
        solo: None,
      },
      samples: [2, 0, 1, 9, 3, 9]
        .into_iter()
        .map(|exposed| Highlight {
          slot: 0,
          total: 20,
          exposed,
        })
        .collect(),
    };
    assert_eq!(e.best(4, None), Some(3));
    assert_eq!(e.best(5, None), Some(5));
    let mut used = [None; 6];
    used[1] = Some(0);
    assert_eq!(e.best(5, Some(&used)), None);
    used[0] = Some(33);
    used[2] = Some(66);
    assert_eq!(e.best(2, Some(&used)), Some(0));
    let mut d = e.pose.clone();
    d.frame = 2;
    d.mode = Mode::Animated;
    assert!(e.matches(&d, Some(0)));
    d.strengths[0] = 1.5;
    assert!(!e.matches(&d, Some(0)));
  }
}
