use super::{Playback, media_time};
use crate::media::PreparedMedia;
use objc2::rc::Retained;
use objc2_av_foundation::{AVAssetTrack, AVSampleCursor};
use objc2_core_media::{CMTime, CMTimeMapping, CMTimeRoundingMethod};
use std::ops::Range;

impl Playback {
  pub(super) fn frame_bounds(&self, previous: bool) -> Range<u64> {
    self.frame_bounds_at(self.source_time(), previous)
  }

  pub(super) fn frame_bounds_at(&self, time: CMTime, previous: bool) -> Range<u64> {
    let frames = TrackFrames {
      track: &self.track,
      mappings: &self.asset.time_mappings,
    };
    resolve_frame(time, previous, self.start_ms..self.end_ms, |at| {
      frames.at(at)
    })
  }

  pub(super) fn jog_target(&self, at: u64, steps: i16) -> u64 {
    let clip = self.start_ms..self.end_ms;
    let frames = TrackFrames {
      track: &self.track,
      mappings: &self.asset.time_mappings,
    };
    if steps == 0 || (steps > 0 && at == clip.end) || (steps < 0 && at == clip.start) {
      return at;
    }
    // The end timestamp sits one step beyond the last sample.
    let offset = i64::from(steps) + i64::from(at == clip.end && steps < 0);
    let time = media_time(at.min(clip.end - 1));
    if let Some(target) = frames.offset(time, offset) {
      return target.clamp(clip.start, clip.end);
    }
    // A single cursor cannot follow a movie edit into a different
    // time mapping. In that case use the same boundaries as arrow keys.
    walk_frames(at, steps, clip, |time| frames.at(time))
  }
}

fn walk_frames(
  mut at: u64,
  steps: i16,
  clip: Range<u64>,
  lookup: impl Fn(CMTime) -> Range<u64>,
) -> u64 {
  for _ in 0..steps.unsigned_abs() {
    if (steps < 0 && at <= clip.start) || (steps > 0 && at >= clip.end) {
      break;
    }
    let frame = resolve_frame(media_time(at), steps < 0, clip.clone(), &lookup);
    at = if steps < 0 { frame.start } else { frame.end };
  }
  at
}

impl PreparedMedia {
  pub(crate) fn comparison_bounds(
    &self,
    outgoing: bool,
    probe_ms: Option<u64>,
  ) -> Option<Range<u64>> {
    let track = self.video_track()?;
    let frames = TrackFrames {
      track: &track,
      mappings: &self.time_mappings,
    };
    comparison_sample(self.start_ms..self.end_ms, outgoing, probe_ms, |at| {
      frames.at(at)
    })
  }
}

struct TrackFrames<'a> {
  track: &'a AVAssetTrack,
  mappings: &'a [CMTimeMapping],
}

impl TrackFrames<'_> {
  // AVPlayer uses track time. The sample cursor uses media time, which may
  // include a decoding offset or a different playback rate for each edit.
  fn cursor(&self, at: CMTime) -> Option<(&CMTimeMapping, Retained<AVSampleCursor>)> {
    // SAFETY: The track is retained and the cursor stays on this thread.
    unsafe {
      let mapping = self.mappings.iter().find(|m| m.target.contains_time(at))?;
      if !self.track.canProvideSampleCursors() {
        return None;
      }
      let time = at.map_time_from_range_to_range(mapping.target, mapping.source);
      if !time.seconds().is_finite() {
        return None;
      }
      let cursor = self.track.makeSampleCursorWithPresentationTimeStamp(time)?;
      Some((mapping, cursor))
    }
  }

  fn offset(&self, at: CMTime, steps: i64) -> Option<u64> {
    let (mapping, cursor) = self.cursor(at)?;
    // SAFETY: Only use a direct jump on the retained cursor if both
    // samples share a track mapping.
    unsafe {
      if steps != 0 && cursor.stepInPresentationOrderByCount(steps) != steps {
        return (self.mappings.len() == 1).then_some(if steps < 0 { 0 } else { u64::MAX });
      }
      let target = cursor.presentationTimeStamp();
      if !mapping.source.contains_time(target) {
        return None;
      }
      track_ms(mapping, target)
    }
  }

  fn at(&self, time: CMTime) -> Range<u64> {
    self.sample_frame(time).unwrap_or_else(|| {
      // SAFETY: The loaded video track is retained on this thread.
      estimated_frame(time, unsafe { self.track.nominalFrameRate() })
    })
  }

  fn sample_frame(&self, at: CMTime) -> Option<Range<u64>> {
    let (mapping, cursor) = self.cursor(at)?;
    // SAFETY: The retained cursor stays on the calling thread.
    unsafe {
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

fn comparison_sample(
  clip: Range<u64>,
  outgoing: bool,
  probe_ms: Option<u64>,
  lookup: impl Fn(CMTime) -> Range<u64>,
) -> Option<Range<u64>> {
  // A step probes just outside the previous interval. Reject an out-of-bounds
  // probe before playback's normal clamping can repeat the same edge frame.
  let at = match probe_ms {
    Some(ms) => ms,
    None if outgoing => clip.end.checked_sub(1)?,
    None => clip.start,
  };
  if !clip.contains(&at) {
    return None;
  }
  let frame = resolve_frame(media_time(at), false, clip, lookup);
  frame.contains(&at).then_some(frame)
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
  fn jog_uses_sample_edges_through_nonuniform_frames_and_partial_trims() {
    let samples = [0, 41, 69, 98, 153, 250];
    let lookup = |time| {
      let at = sample_ms(time).unwrap();
      let i = samples.partition_point(|start| *start <= at) - 1;
      samples[i]..samples[i + 1]
    };
    let jog = |at, n| walk_frames(at, n, 12..166, lookup);
    assert_eq!(jog(42, 0), 42);
    assert_eq!(jog(42, 2), 98);
    assert_eq!(jog(112, -2), 41);
    assert_eq!(jog(166, -1), 153);
    assert_eq!(jog(166, -2), 98);
    assert_eq!(jog(12, i16::MAX), 166);
    assert_eq!(jog(166, i16::MIN), 12);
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
  fn comparison_probes_variable_duration_samples_directly() {
    let samples = [100, 180, 210, 275, 300];
    let lookup = |time| {
      let at = sample_ms(time).unwrap();
      let index = samples.partition_point(|&start| start <= at) - 1;
      samples[index]..samples[index + 1]
    };
    let frame = |outgoing, ms| comparison_sample(110..250, outgoing, ms, lookup);
    let last = frame(true, None).unwrap();
    let first = frame(false, None).unwrap();
    assert_eq!(last, 210..250);
    assert_eq!(first, 110..180);
    assert_eq!(frame(true, Some(last.start - 1)), Some(180..210));
    assert_eq!(frame(false, Some(first.end)), Some(180..210));
    assert_eq!(frame(true, Some(179)), Some(first));
    assert_eq!(frame(false, Some(210)), Some(last));
    assert_eq!(frame(true, Some(109)), None);
    assert_eq!(frame(false, Some(250)), None);
    assert_eq!(
      comparison_sample(110..210, true, None, lookup),
      Some(180..210)
    );
    assert_eq!(
      comparison_sample(210..250, false, None, lookup),
      Some(210..250)
    );
  }

  #[test]
  fn a_one_millisecond_clip_has_one_frame_on_either_side() {
    for outgoing in [false, true] {
      let frame = |clip, ms| comparison_sample(clip, outgoing, ms, |_| 0..34);
      assert_eq!(frame(0..1, None), Some(0..1));
      assert_eq!(frame(0..1, Some(1)), None);
      assert_eq!(frame(10..11, None), Some(10..11));
      assert_eq!(frame(10..11, Some(10)), Some(10..11));
      assert_eq!(frame(10..11, Some(9)), None);
      assert_eq!(frame(10..11, Some(11)), None);
    }
  }

  #[test]
  fn a_distant_probe_needs_just_one_lookup_and_an_invalid_one_needs_none() {
    let calls = std::cell::Cell::new(0);
    let lookup = |time| {
      calls.set(calls.get() + 1);
      assert_eq!(sample_ms(time), Some(12_345));
      12_337..12_384
    };
    assert_eq!(
      comparison_sample(0..96_000, true, Some(12_345), lookup),
      Some(12_337..12_384)
    );
    assert_eq!(
      comparison_sample(0..96_000, false, Some(96_000), lookup),
      None
    );
    assert_eq!(calls.get(), 1);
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
