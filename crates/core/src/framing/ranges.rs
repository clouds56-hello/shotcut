//! Contiguous output samples where a recorded subject guide extends
//! beyond the shot. No detection, decoding or image rendering is needed.
use super::*;
use crate::evaluate::contributing;

impl FrameMargins {
  pub fn nearest(self) -> (&'static str, f64) {
    [
      ("left", self.left),
      ("top", self.top),
      ("right", self.right),
      ("bottom", self.bottom),
    ]
    .into_iter()
    .min_by(|a, b| a.1.total_cmp(&b.1))
    .unwrap()
  }
}

/// Times are on the requested clock, except for the explicit shot and
/// clip readings at the peak. End is exclusive, including at a short tail.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FramingRange {
  pub placement: Option<Id>,
  pub shot: Id,
  pub start: Time,
  pub end: Time,
  pub peak_at: Time,
  pub shot_at: Time,
  pub clip_at: Time,
  pub edge: &'static str,
  pub pixels: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FramingRanges {
  pub id: Id,
  pub frame_duration: Time,
  pub total_frames: u64,
  pub first_frame: u64,
  pub frames: u64,
  pub next_frame: Option<u64>,
  /// A dissolve can have two pictures at the same frame.
  pub pictures: u64,
  pub measured: u64,
  pub ranges: Vec<FramingRange>,
}

#[derive(Clone, Copy)]
struct Input<'a> {
  placement: Option<&'a Id>,
  shot: &'a Id,
  local: Time,
  end: Time,
}

impl FramingRanges {
  fn inspect(
    &mut self,
    p: &Project,
    at: Time,
    input: Input<'_>,
    previous: &[Option<usize>; 2],
  ) -> Result<Option<usize>, Error> {
    self.pictures += 1;
    let Some(pair) = p.shot_framing_at(input.shot, input.local)? else {
      return Ok(None);
    };
    let Some(margins) = pair.authored_guide_margins_px else {
      return Ok(None);
    };
    self.measured += 1;
    let (edge, margin) = margins.nearest();
    if margin >= 0. {
      return Ok(None);
    }
    let pixels = -margin;
    let prior = previous.iter().flatten().copied().find(|i| {
      let r = &self.ranges[*i];
      r.placement.as_ref() == input.placement && r.end == at
    });
    if let Some(index) = prior {
      let r = &mut self.ranges[index];
      r.end = input.end;
      if pixels > r.pixels {
        r.pixels = pixels;
        r.edge = edge;
        r.peak_at = at;
        r.shot_at = input.local;
        r.clip_at = pair.suggested.at;
      }
      return Ok(Some(index));
    }
    self.ranges.push(FramingRange {
      placement: input.placement.cloned(),
      shot: input.shot.clone(),
      start: at,
      end: input.end,
      peak_at: at,
      shot_at: input.local,
      clip_at: pair.suggested.at,
      edge,
      pixels,
    });
    Ok(Some(self.ranges.len() - 1))
  }
}

impl Project {
  /// Bounded query. An event touching a page boundary is clipped to
  /// the page. Adjacent fragments of the same placement can be joined.
  pub fn framing_ranges(
    &self,
    id: &Id,
    first_frame: u64,
    frames: u16,
  ) -> Result<FramingRanges, Error> {
    if !(1..=4096).contains(&frames) {
      return Err(invalid(id, "choose between 1 and 4096 output frames"));
    }
    self.framing_ranges_while(id, first_frame, |r| r.frames < u64::from(frames))
  }

  /// A background reviewer can cancel at any sample. Keep at most two
  /// active indices so a long hold costs one range, even across a join.
  pub fn framing_ranges_while(
    &self,
    id: &Id,
    first_frame: u64,
    mut more: impl FnMut(&FramingRanges) -> bool,
  ) -> Result<FramingRanges, Error> {
    let (duration, step, sequence) = match &self.get(id)?.object {
      Object::Sequence(s) => (self.schedule(id)?.end, s.frame_duration, true),
      Object::Shot(s) => (s.duration, Time::new(1, 30)?, false),
      _ => return Err(invalid(id, "expected a shot or sequence")),
    };
    let whole = duration.index_of(step)?;
    let total_frames = whole
      .checked_add(u64::from(step.times(whole)? < duration))
      .ok_or(crate::TimeError::Overflow)?;
    if first_frame > total_frames {
      return Err(invalid(id, "first frame is past the end"));
    }
    let mut report = FramingRanges {
      id: id.clone(),
      frame_duration: step,
      total_frames,
      first_frame,
      frames: 0,
      next_frame: (first_frame < total_frames).then_some(first_frame),
      pictures: 0,
      measured: 0,
      ranges: Vec::new(),
    };
    let mut previous = [None; 2];
    while let Some(i) = report.next_frame
      && more(&report)
    {
      let at = step.times(i)?;
      let end = if i + 1 == total_frames {
        duration
      } else {
        step.times(i + 1)?
      };
      let mut active = [None; 2];
      if sequence {
        let current = self.cut_at(id, at)?;
        let prior = if let Some((join, progress)) = current.transition_at(at) {
          Some((progress, self.placement(id, &join.from)?))
        } else {
          None
        };
        for (slot, cut) in contributing(prior, current).enumerate() {
          let input = Input {
            placement: Some(&cut.placement),
            shot: &cut.shot,
            local: at.sample_since(cut.span.start)?,
            end: end.min(cut.span.end()?),
          };
          active[slot] = report.inspect(self, at, input, &previous)?;
        }
      } else {
        let input = Input {
          placement: None,
          shot: id,
          local: at,
          end,
        };
        active[0] = report.inspect(self, at, input, &previous)?;
      }
      previous = active;
      report.frames += 1;
      report.next_frame = (i + 1 < total_frames).then_some(i + 1);
    }
    // A stable sort retains compositing order for two simultaneous peaks.
    report.ranges.sort_by_key(|r| r.peak_at);
    Ok(report)
  }
}
