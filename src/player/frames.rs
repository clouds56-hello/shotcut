use super::{Playback, media_time};
use objc2_core_media::{CMTime, CMTimeMapping, CMTimeRoundingMethod};
use std::ops::Range;

impl Playback {
  pub(super) fn frame_bounds(&self, previous: bool) -> Range<u64> {
    resolve_frame(
      self.source_time(),
      previous,
      self.start_ms..self.end_ms,
      |at| {
        self.sample_frame(at).unwrap_or_else(|| {
          // SAFETY: The loaded video track is retained on this thread.
          estimated_frame(at, unsafe { self.track.nominalFrameRate() })
        })
      },
    )
  }

  fn sample_frame(&self, at: CMTime) -> Option<Range<u64>> {
    // AVPlayer uses track time. The sample cursor uses media time, which may
    // include a decoding offset or a different playback rate for each edit.
    // SAFETY: The track is retained and the cursor stays on the main thread.
    unsafe {
      if !self.track.canProvideSampleCursors() {
        return None;
      }
      let mapping = self
        .time_mappings
        .iter()
        .find(|map| map.target.contains_time(at))?;
      let time = at.map_time_from_range_to_range(mapping.target, mapping.source);
      if !time.seconds().is_finite() {
        return None;
      }
      let cursor = self.track.makeSampleCursorWithPresentationTimeStamp(time)?;
      let start =
        track_ms(mapping, cursor.presentationTimeStamp())?.max(sample_ms(mapping.target.start)?);
      let limit = sample_ms(mapping.target.end())?;
      while cursor.stepInPresentationOrderByCount(1) != 0 {
        let end = track_ms(mapping, cursor.presentationTimeStamp())?;
        if end > start {
          return Some(start..end.min(limit));
        }
      }
      Some(start..limit)
    }
  }
}

fn track_ms(mapping: &CMTimeMapping, sample: CMTime) -> Option<u64> {
  // SAFETY: Both ranges come from a nonempty track segment.
  sample_ms(unsafe { sample.map_time_from_range_to_range(mapping.source, mapping.target) })
}

fn resolve_frame(
  time: CMTime,
  previous: bool,
  clip: Range<u64>,
  lookup: impl Fn(CMTime) -> Range<u64>,
) -> Range<u64> {
  // The out point is exclusive. A step back from there lands on the last frame.
  let (at, previous) = unsafe {
    if !time.seconds().is_finite() || time.compare(media_time(clip.start)) <= 0 {
      (media_time(clip.start), false)
    } else if time.compare(media_time(clip.end)) >= 0 {
      (media_time(clip.end - 1), false)
    } else {
      (time, previous)
    }
  };
  let mut frame = lookup(at);
  if previous && frame.start > clip.start {
    // Resolve the preceding instant in track time so stepping across an edit
    // uses its own mapping, even if the media samples are not contiguous.
    frame = lookup(media_time(frame.start - 1));
  }
  let start = frame.start.clamp(clip.start, clip.end - 1);
  start..frame.end.clamp(start + 1, clip.end)
}

fn sample_ms(timestamp: CMTime) -> Option<u64> {
  // The first representable millisecond inside the sample stays on the same
  // frame when a seek is followed by another cursor lookup.
  unsafe {
    timestamp.seconds().is_finite().then(|| {
      timestamp
        .convert_scale(1000, CMTimeRoundingMethod::RoundTowardPositiveInfinity)
        .value
        .max(0) as u64
    })
  }
}

fn estimated_frame(time: CMTime, fps: f32) -> Range<u64> {
  let fps = if fps.is_finite() && fps > 0. {
    f64::from(fps.min(1000.))
  } else {
    30.
  };
  // Compute absolute sample boundaries so rounded frame durations never accumulate.
  let index = (time.value as f64 * fps / f64::from(time.timescale)).floor() as u64;
  let boundary = |n: u64| (n as f64 * 1000. / fps).ceil() as u64;
  boundary(index)..boundary(index + 1)
}

#[cfg(test)]
mod tests {
  use super::*;
  use objc2_core_media::CMTimeRange;

  #[test]
  fn media_timestamps_are_mapped_back_to_track_time_before_rounding() {
    unsafe {
      let mapping = CMTimeMapping {
        source: CMTimeRange::new(media_time(120), media_time(8000)),
        target: CMTimeRange::new(media_time(0), media_time(8000)),
      };
      assert_eq!(track_ms(&mapping, media_time(6760)), Some(6640));
      let fractional = CMTime::new(1, 30).add(media_time(120));
      assert_eq!(track_ms(&mapping, fractional), Some(34));
      let stretched = CMTimeMapping {
        target: CMTimeRange::new(media_time(500), media_time(16000)),
        ..mapping
      };
      assert_eq!(track_ms(&stretched, media_time(620)), Some(1500));
    }
  }

  #[test]
  fn a_marker_inside_a_variable_length_frame_selects_the_whole_sample() {
    let samples = [6560, 6640, 6680, 6760];
    let lookup = |time| {
      let ms = sample_ms(time).unwrap();
      let index = samples.partition_point(|&start| start <= ms) - 1;
      samples[index]..samples[index + 1]
    };
    let clip = 6600..6730;
    let frame = |ms, back| resolve_frame(media_time(ms), back, clip.clone(), lookup);
    assert_eq!(frame(6660, false), 6640..6680);
    assert_eq!(frame(6660, true), 6600..6640);
    assert_eq!(frame(6680, false), 6680..6730);
    assert_eq!(frame(6680, true), 6640..6680);
    assert_eq!(frame(clip.start, true), 6600..6640);
    assert_eq!(frame(clip.end, true), 6680..6730);
    assert_eq!(frame(clip.end, false), 6680..6730);
  }

  #[test]
  fn fractional_sample_times_round_into_the_same_frame() {
    for rate in [24, 30, 60] {
      for frame in 0..100 {
        let time = unsafe { CMTime::new(frame, rate) };
        let next = unsafe { CMTime::new(frame + 1, rate) };
        let target = media_time(sample_ms(time).unwrap());
        assert!(unsafe { target.compare(time) } >= 0);
        assert!(unsafe { target.compare(next) } < 0);
      }
    }
  }

  #[test]
  fn nominal_fallback_steps_in_both_directions_without_accumulating_drift() {
    for fps in [24., 29.97, 30., 50., 59.94, 60.] {
      let mut frame = estimated_frame(media_time(0), fps);
      for _ in 0..1000 {
        let next = estimated_frame(media_time(frame.end), fps);
        assert_eq!(frame.end, next.start);
        assert_eq!(estimated_frame(media_time(next.start - 1), fps), frame);
        frame = next;
      }
    }
  }
}
