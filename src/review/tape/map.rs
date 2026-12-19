use super::Placements;
use crate::{effects::Recipe, library::Clip, timing::Timeline};
use std::{collections::HashMap, ops::Range, sync::OnceLock};

pub(super) const CUT_HANDLE_MS: u64 = 1000;

#[derive(Default)]
pub(crate) struct TapeMap {
  timing: Timeline,
  // Every committed picture edit builds a new map, including edits that
  // leave all shot times intact. Keep a cheap, non-serializable identity.
  pub(super) picture: std::sync::Arc<()>,
  pub(super) checks: crate::review::scene::Checks,
  entries: Vec<Entry>,
  pub(super) events: Vec<super::EditEvent>,
  rows: HashMap<usize, usize>,
  pub(super) markers: Vec<ClipMarker>,
  pub(super) reuse: OnceLock<super::reuse::Reuses>,
  pub(super) hidden_ranges: OnceLock<std::sync::Arc<[super::hidden::HiddenRange]>>,
  recording_starts: Vec<usize>,
  pub(super) by_recording: OnceLock<HashMap<String, Vec<usize>>>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct RecordingSection {
  pub number: usize,
  pub count: usize,
  pub first: usize,
  pub previous: Option<usize>,
  pub next: Option<usize>,
}

/// One placement of a metadata time point. Both clocks use exclusive ends.
/// The point number stays local to the clip, even if its start was trimmed.
#[derive(Clone, Copy, Debug, PartialOrd, Ord, PartialEq, Eq)]
pub(in crate::review) struct ClipMarker {
  pub tape_ms: u64,
  pub row: usize,
  pub source_ms: u64,
  pub point: usize,
  pub tape_end_ms: Option<u64>,
  pub source_end_ms: Option<u64>,
}

impl ClipMarker {
  fn retained(
    timing: &Timeline,
    row: usize,
    source: &Range<u64>,
    point: usize,
    item: &crate::library::TimePoint,
  ) -> Option<Self> {
    let source_ms = item.time_ms.max(source.start);
    let source_end_ms = item.end_ms.map(|end| end.min(source.end));
    if source_end_ms.map_or(!source.contains(&item.time_ms), |end| source_ms >= end) {
      return None;
    }
    let tape_ms = timing.position(row, source_ms)?;
    // A fast ramp can round both boundaries to the same millisecond.
    let tape_end_ms = source_end_ms.map(|end| timing.position(row, end).unwrap().max(tape_ms + 1));
    Some(Self {
      tape_ms,
      row,
      source_ms,
      point,
      tape_end_ms,
      source_end_ms,
    })
  }
}

pub(crate) struct Entry {
  timing: Timeline,
  row: usize,
  pub(crate) index: usize,
  pub(crate) start_ms: u64,
  pub(crate) end_ms: u64,
  pub(super) source: Range<u64>,
}

impl Entry {
  pub(super) fn source_at(&self, t: u64) -> u64 {
    self.timing.source_ms(self.row, t)
  }

  fn join_ms(&self) -> u64 {
    self.timing.cut_ms(self.row)
  }

  pub(super) fn visible_source(&self, viewport: Range<u64>) -> Option<Range<u64>> {
    let start = self.start_ms.max(viewport.start);
    let end = self.end_ms.min(viewport.end);
    (start < end).then(|| {
      let from = self.source_at(start);
      // A viewport wholly inside a hold still shows one source image.
      from..self.source_at(end).max(from + 1)
    })
  }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::review) struct Cut {
  pub(in crate::review) incoming: usize,
  pub(in crate::review) start_ms: u64,
  pub(super) join_ms: u64,
  pub(super) end_ms: u64,
}

impl TapeMap {
  pub(crate) fn new(clips: &[Clip], visible: &[usize]) -> Self {
    let mut tape = Self::trimmed(clips, visible, &HashMap::new());
    tape.index_recordings(clips);
    tape
  }

  pub(super) fn relink_sources(&mut self, clips: &[Clip]) {
    self.picture = Default::default();
    self.checks = Default::default();
    self.by_recording.take();
    self.reuse.take();
    if !self.recording_starts.is_empty() {
      self.index_recordings(clips);
    }
  }

  fn index_recordings(&mut self, clips: &[Clip]) {
    self.recording_starts.clear();
    // New clips append in save order. The same recording can therefore
    // appear again later on the tape, separated by another file.
    let mut last = None;
    for (row, entry) in self.entries.iter().enumerate() {
      let name = clips[entry.index].recording_name();
      if last != Some(name) {
        self.recording_starts.push(row);
        last = Some(name);
      }
    }
  }

  pub(super) fn recording_boundary(&self, row: usize) -> bool {
    row > 0 && self.recording_starts.binary_search(&row).is_ok()
  }

  pub(super) fn recording_section(&self, row: usize) -> Option<RecordingSection> {
    self.entries.get(row)?;
    self.recording(self.recording_starts.partition_point(|&first| first <= row))
  }

  pub(super) fn recording_count(&self) -> usize {
    self.recording_starts.len()
  }

  pub(super) fn recording(&self, number: usize) -> Option<RecordingSection> {
    let starts = &self.recording_starts;
    let first = *starts.get(number.checked_sub(1)?)?;
    Some(RecordingSection {
      number,
      count: starts.len(),
      first,
      previous: number.checked_sub(2).map(|i| starts[i]),
      next: starts.get(number).copied(),
    })
  }

  pub(super) fn recording_range(&self, section: &RecordingSection) -> Range<u64> {
    let start = self.entries[section.first].start_ms;
    let end = section
      .next
      .map_or_else(|| self.duration_ms(), |row| self.entries[row].start_ms);
    start..end
  }

  pub(super) fn trimmed(
    clips: &[Clip],
    visible: &[usize],
    trims: &HashMap<usize, Range<u64>>,
  ) -> Self {
    Self::placed(clips, visible, trims, &Placements::default())
  }

  pub(super) fn placed(
    clips: &[Clip],
    visible: &[usize],
    trims: &HashMap<usize, Range<u64>>,
    placements: &Placements,
  ) -> Self {
    Self::from_shots(
      clips,
      placements,
      visible.iter().map(|&index| {
        let clip = &clips[placements.source(index)];
        let source = trims
          .get(&index)
          .cloned()
          .unwrap_or(clip.start_ms..clip.end_ms);
        (index, source)
      }),
    )
  }

  pub(super) fn from_shots(
    clips: &[Clip],
    placements: &Placements,
    shots: impl ExactSizeIterator<Item = (usize, Range<u64>)>,
  ) -> Self {
    let shots = shots.collect::<Vec<_>>();
    let timing = Timeline::identity(shots.iter().map(|(_, source)| source.clone()));
    Self::build(clips, placements, shots, timing)
  }

  pub(super) fn from_timed_shots(
    clips: &[Clip],
    placements: &Placements,
    shots: impl ExactSizeIterator<Item = (usize, Range<u64>)>,
    recipe: &Recipe,
  ) -> Result<Self, String> {
    let shots = shots.collect::<Vec<_>>();
    let timing = recipe.timeline_with_media(shots.iter().map(|(index, source)| {
      let clip = &clips[placements.source(*index)];
      let id = placements.shot_id(*index).unwrap_or(&clip.segment_id);
      (id, source.clone(), clip.into())
    }))?;
    Ok(Self::build(clips, placements, shots, timing))
  }

  fn build(
    clips: &[Clip],
    placements: &Placements,
    shots: Vec<(usize, Range<u64>)>,
    timing: Timeline,
  ) -> Self {
    let mut entries = Vec::with_capacity(shots.len());
    let mut events = Vec::with_capacity(shots.len());
    let mut markers = Vec::new();
    for (row, (index, source)) in shots.into_iter().enumerate() {
      let clip = &clips[placements.source(index)];
      markers.extend(
        clip
          .time_points
          .iter()
          .enumerate()
          .filter_map(|(point, item)| ClipMarker::retained(&timing, row, &source, point, item)),
      );
      if row > 0 {
        let transition = timing.outgoing(row - 1);
        if transition.duration_ms > 0 {
          events.push(super::EditEvent {
            row: row - 1,
            first_ms: timing.start_ms(row),
            transition: Some(transition.kind),
          });
        }
      }
      events.push(super::EditEvent {
        row,
        first_ms: row
          .checked_sub(1)
          .map_or(0, |previous| timing.end_ms(previous)),
        transition: None,
      });
      entries.push(Entry {
        timing: timing.clone(),
        row,
        index,
        start_ms: timing.start_ms(row),
        end_ms: timing.end_ms(row),
        source,
      });
    }
    // During an overlap the incoming shot may have an earlier marker than
    // the outgoing one. Keep the original point indices for the inspector.
    markers.sort_unstable();
    let rows = entries
      .iter()
      .enumerate()
      .map(|(row, entry)| (entry.index, row))
      .collect();
    Self {
      timing,
      picture: std::sync::Arc::default(),
      checks: Default::default(),
      entries,
      events,
      markers,
      rows,
      recording_starts: Vec::new(),
      by_recording: OnceLock::new(),
      reuse: OnceLock::new(),
      hidden_ranges: OnceLock::new(),
    }
  }

  pub(crate) fn timing(&self) -> &Timeline {
    &self.timing
  }

  pub(super) fn row(&self, index: usize) -> Option<usize> {
    self.rows.get(&index).copied()
  }

  pub(super) fn has_markers(&self) -> bool {
    !self.markers.is_empty()
  }

  pub(super) fn adjacent_marker(
    &self,
    row: usize,
    source_ms: u64,
    selected: Option<usize>,
    forward: bool,
  ) -> Option<(usize, usize)> {
    let anchor = (
      self.position(row, source_ms)?,
      row,
      source_ms,
      selected.unwrap_or(if forward { usize::MAX } else { 0 }),
    );
    let key = |m: &ClipMarker| (m.tape_ms, m.row, m.source_ms, m.point);
    let index = if forward {
      self.markers.partition_point(|marker| key(marker) <= anchor)
    } else {
      self
        .markers
        .partition_point(|marker| key(marker) < anchor)
        .checked_sub(1)?
    };
    self
      .markers
      .get(index)
      .map(|marker| (marker.row, marker.point))
  }

  pub(crate) fn duration_ms(&self) -> u64 {
    self.timing.duration_ms()
  }

  pub(crate) fn entries(&self) -> &[Entry] {
    &self.entries
  }

  // Only interior edges are cuts. A short shot never borrows time from a
  // third shot, and a tie between the two edges favors the next cut.
  pub(super) fn nearest_cut(&self, position: u64) -> Option<Cut> {
    if self.entries.len() < 2 {
      return None;
    }
    let mut incoming = self
      .entries
      .partition_point(|e| e.join_ms() < position)
      .clamp(1, self.entries.len() - 1);
    if incoming > 1
      && position.abs_diff(self.entries[incoming - 1].join_ms())
        < position.abs_diff(self.entries[incoming].join_ms())
    {
      incoming -= 1;
    }
    self.cut_at(incoming)
  }

  pub(super) fn adjacent_cut(&self, position: u64, forward: bool) -> Option<Cut> {
    let at = self.timing.boundaries(position).adjacent(forward)?;
    self.cut_at(at.incoming)
  }

  pub(super) fn cut_at(&self, incoming: usize) -> Option<Cut> {
    let left = self.entries.get(incoming.checked_sub(1)?)?;
    let right = self.entries.get(incoming)?;
    let join_ms = right.join_ms();
    Some(Cut {
      incoming,
      start_ms: left.join_ms().max(join_ms.saturating_sub(CUT_HANDLE_MS)),
      join_ms,
      end_ms: self
        .entries
        .get(incoming + 1)
        .map_or(right.end_ms, Entry::join_ms)
        .min(join_ms.saturating_add(CUT_HANDLE_MS)),
    })
  }

  pub(super) fn visible_entries(&self, start_ms: u64, end_ms: u64) -> Range<usize> {
    if start_ms >= end_ms {
      return 0..0;
    }
    let first = self
      .entries
      .partition_point(|entry| entry.end_ms <= start_ms);
    let past_last = self
      .entries
      .partition_point(|entry| entry.start_ms < end_ms);
    first..past_last
  }

  pub(crate) fn entry(&self, row: usize) -> Option<&Entry> {
    self.entries.get(row)
  }

  // The V1 block under the playhead can differ from the dominant picture
  // when the transition starts or ends on the cut.
  pub(super) fn placement_at(&self, ms: u64) -> Option<usize> {
    self
      .entries
      .partition_point(|e| e.join_ms() <= ms)
      .checked_sub(1)
  }

  // At the midpoint of a transition, the incoming picture becomes dominant.
  pub(crate) fn at(&self, ms: u64) -> Option<(usize, u64)> {
    self.timing.at(ms)
  }

  pub(crate) fn position(&self, row: usize, source_ms: u64) -> Option<u64> {
    self.timing.position(row, source_ms)
  }

  // A proposed out point can extend past the saved edge. The rest of the
  // tape keeps its saved duration until the user saves the new cut.
  pub(super) fn outgoing_position(&self, row: usize, source_ms: u64) -> Option<u64> {
    self.timing.outgoing_position(row, source_ms)
  }

  pub(super) fn proposed_join(&self, incoming: usize, source_end: u64) -> Option<u64> {
    let outgoing = incoming.checked_sub(1)?;
    let left = self.entry(outgoing)?;
    let tail = self.timing.body(outgoing).end - self.entry(incoming)?.join_ms();
    let end = self.outgoing_position(outgoing, source_end)?;
    Some(end.saturating_sub(tail).max(left.start_ms))
  }

  // Reverse playback starts immediately before a cut. Starting at the incoming
  // clip's first instant would wrap a negative shuttle to that clip's end.
  pub(super) fn playback_at(&self, ms: u64, rate: f32) -> Option<(usize, u64)> {
    let (row, source) = self.at(ms)?;
    if rate < 0. && row > 0 && ms == self.timing.join_ms(row) {
      return Some((row - 1, self.entries[row - 1].source_at(ms)));
    }
    Some((row, source))
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn dense_overviews_sample_disjoint_sources_on_the_filtered_clock() {
    use super::super::{
      Viewport,
      density::{Detail, Lane, Overview},
    };
    let mut clips: Vec<_> = (0..205u64)
      .map(|i| {
        let mut c = clip(i * 750, i * 750 + 250);
        c.source_file = format!("take-{}.mp4", i / 15);
        c
      })
      .collect();
    let rows: Vec<_> = (0..clips.len()).rev().collect();
    let map = TapeMap::new(&clips, &rows);
    let mut view = Viewport::fit(map.duration_ms());
    let full = Overview::new(&map, view, 440., true, true);
    assert_eq!(full.detail, Detail::Recordings);
    assert_eq!(full.lane, Lane::Recordings);
    let bands = full.bands(&map);
    assert_eq!(bands.len(), 14);
    assert!(
      bands
        .windows(2)
        .all(|p| p[0].left + p[0].width == p[1].left)
    );
    assert_eq!(
      bands.last().unwrap().left + bands.last().unwrap().width,
      440.
    );
    for band in bands {
      assert!(!band.tiles.is_empty());
      for tile in band.tiles {
        let (row, source_ms) = map.at(tile.source_ms).unwrap();
        assert!(band.rows.contains(&row));
        assert_eq!(source_ms, clips[rows[row]].start_ms + tile.source_ms % 250);
      }
    }
    view.window_from(4010, 12000);
    let pan = Overview::new(&map, view, 440., true, true);
    assert_eq!(pan.detail, Detail::Recordings);
    assert_eq!(pan.lane, Lane::Waveforms);
    assert_eq!(pan.bands(&map)[0].left, 0.);
    assert_eq!(
      Overview::new(&map, view, 900., false, true).detail,
      Detail::Clips
    );
    view.window_from(8250, 1500);
    let zoom = Overview::new(&map, view, 440., true, false);
    assert_eq!(zoom.detail, Detail::Clips);
    assert_eq!(zoom.lane, Lane::None);
    assert!(zoom.bands(&map).is_empty());

    let assert_stable_height = |map: &TapeMap| {
      for (width, compact) in [(440., true), (1200., false)] {
        for audio in [false, true] {
          let mut view = Viewport::fit(map.duration_ms());
          let overview = Overview::new(map, view, width, compact, audio);
          let total = overview.height + overview.lane_height;
          for span in [30_000, 18_000, 9_000, 1_000] {
            view.window_from(4010, span);
            let detail = Overview::new(map, view, width, compact, audio);
            assert_eq!(detail.height + detail.lane_height, total);
            assert!(detail.height >= 21.);
          }
        }
      }
    };
    assert_stable_height(&map);
    for (i, clip) in clips.iter_mut().enumerate() {
      clip.source_file = format!("take-{i}.mp4");
    }
    let map = TapeMap::new(&clips, &rows);
    assert_stable_height(&map);
    let full = Overview::new(&map, Viewport::fit(map.duration_ms()), 1200., false, true);
    assert_eq!(full.detail, Detail::Samples);
    assert_eq!(full.lane, Lane::Ruler);
    let bands = full.bands(&map);
    assert_eq!(bands.len(), 1);
    let tiles = &bands[0].tiles;
    assert!((3..=crate::thumbnails::CLIP_THUMBNAILS).contains(&tiles.len()));
    assert!(tiles.windows(2).all(|t| t[0].source_ms < t[1].source_ms));
  }

  #[test]
  fn recording_sections_follow_resolved_names_and_filtered_order() {
    let mut clips = [clip(0, 100), clip(100, 200), clip(200, 300), clip(300, 400)];
    clips[1].source_file = "before.mov".into();
    clips[1].linked_source = Some("source.mp4".into());
    clips[2].source_file = "another.mov".into();
    let all = TapeMap::new(&clips, &[0, 1, 2, 3]);
    assert!(!all.recording_boundary(0));
    assert!(!all.recording_boundary(1));
    assert!(all.recording_boundary(2));
    assert!(all.recording_boundary(3));
    assert_eq!(
      all.recording_section(1),
      Some(RecordingSection {
        number: 1,
        count: 3,
        first: 0,
        previous: None,
        next: Some(2),
      })
    );
    assert_eq!(all.recording_section(2).unwrap().previous, Some(0));
    assert_eq!(all.recording_section(3).unwrap().next, None);
    assert_eq!(
      all.recording_range(&all.recording_section(1).unwrap()),
      0..200
    );
    assert_eq!(
      all.recording_range(&all.recording_section(3).unwrap()),
      300..400
    );
    assert!(all.recording_section(4).is_none());
    assert_eq!(all.recording_count(), 3);
    assert_eq!(all.recording(2), all.recording_section(2));
    assert!(all.recording(0).is_none());
    assert!(all.recording(4).is_none());
    assert!(all.recording(usize::MAX).is_none());
    let filtered = TapeMap::new(&clips, &[0, 1, 3]);
    assert_eq!(filtered.recording_section(2).unwrap().count, 1);
    assert!(TapeMap::new(&clips, &[]).recording_section(0).is_none());
  }

  #[test]
  fn each_version_uses_its_own_trimmed_cut_handles() {
    let clips = [clip(0, 3000), clip(5000, 5600), clip(8000, 9400)];
    let a = TapeMap::new(&clips, &[0, 1, 2]);
    let b = TapeMap::trimmed(&clips, &[0, 2], &HashMap::from([(2, 8300..8800)]));
    let cut = b.cut_at(1).unwrap();
    assert_eq!((cut.start_ms, cut.join_ms, cut.end_ms), (2000, 3000, 3500));
    let paired = a.cut_at(2).unwrap();
    assert_eq!(
      (paired.start_ms, paired.join_ms, paired.end_ms),
      (3000, 3600, 4600)
    );
    assert_eq!(a.cut_at(0), None);
    assert_eq!(b.cut_at(2), None);
  }

  fn clip(start_ms: u64, end_ms: u64) -> Clip {
    Clip {
      metadata_path: Default::default(),
      linked_source: None,
      image_sha256: None,
      schema_version: 1,
      source_collection: "sample".into(),
      segment_id: start_ms.to_string(),
      source_file: "source.mp4".into(),
      start_ms,
      end_ms,
      description: "Walk".into(),
      time_points: vec![],
      image_quality: Some(crate::library::ImageQuality {
        score: 4,
        reason: "Clear".into(),
      }),
      used_in: vec![],
      editorial_note: None,
      framing: None,
      recommended_camera_path: None,
    }
  }

  #[test]
  fn only_matching_recordings_contribute_to_reused_video_ranges() {
    let mut clips = [
      clip(10, 610),
      clip(50, 600),
      clip(100, 500),
      clip(120, 540),
      clip(200, 400),
      clip(280, 350),
      clip(300, 450),
      clip(360, 430),
    ];
    clips[1].source_collection = "another camera".into();
    clips[2].linked_source = Some("one/source.mp4".into());
    clips[3].linked_source = Some("two/source.mp4".into());
    clips[4].image_sha256 = Some("a".repeat(64));
    clips[5].image_sha256 = clips[4].image_sha256.clone();
    clips[6].linked_source = clips[2].linked_source.clone();
    clips[6].source_file = "previous-name.mp4".into();
    let tape = super::super::SourceTape {
      map: TapeMap::new(&clips, &[0, 1, 2, 3, 4, 5, 6, 7]),
      ..Default::default()
    };
    let reuse = tape.reuses(&clips);
    assert_eq!(reuse.group_count(), 2);
    let uses: Vec<_> = reuse
      .items
      .iter()
      .map(|r| (r.row, r.group, r.source_ms, r.source_end_ms))
      .collect();
    assert_eq!(
      uses,
      [
        (0, 0, 360, 430),
        (2, 1, 300, 450),
        (6, 1, 300, 450),
        (7, 0, 360, 430)
      ]
    );
  }

  #[test]
  fn repeated_shots_resolve_their_own_rates_and_overlapping_markers_in_tape_order() {
    let mut clips = [clip(1000, 3000)];
    clips[0].time_points = [1050, 2900]
      .map(|time_ms| crate::library::TimePoint {
        time_ms,
        end_ms: None,
        description: String::new(),
      })
      .to_vec();
    let mut placements = Placements::default();
    let first = placements.push(0, Some("fast".into()));
    let second = placements.push(0, Some("slow".into()));
    let effects: Recipe = serde_json::from_value(serde_json::json!({
      "shots": {
        "fast": { "speed": { "rate": 2.0 } },
        "slow": { "speed": { "rate": 0.5 } }
      },
      "transitions": [{"from":"fast", "to":"slow", "kind":"dissolve", "duration_ms":400}]
    }))
    .unwrap();
    let tape = TapeMap::from_timed_shots(
      &clips,
      &placements,
      [(first, 1000..3000), (second, 1000..3000)].into_iter(),
      &effects,
    )
    .unwrap();
    assert_eq!(tape.duration_ms(), 4600);
    assert_eq!(tape.visible_entries(650, 900), 0..2);
    assert_eq!(tape.position(0, 2900), Some(950));
    assert_eq!(tape.position(1, 1050), Some(700));
    assert_eq!(tape.adjacent_marker(0, 1050, Some(0), true), Some((1, 0)));
    assert_eq!(tape.adjacent_marker(1, 1050, Some(0), true), Some((0, 1)));
    assert_eq!(tape.adjacent_marker(0, 2900, Some(1), false), Some((1, 0)));
    assert_eq!(tape.adjacent_cut(700, true).unwrap().join_ms, 800);
    assert_eq!(tape.proposed_join(1, 2800), Some(700));
    assert_eq!(tape.playback_at(800, 1.), Some((1, 1100)));
    assert_eq!(tape.playback_at(800, -1.), Some((0, 2600)));
    let tape = super::super::SourceTape {
      map: tape,
      ..Default::default()
    };
    for (ms, event) in [(0, 0), (599, 0), (600, 1), (999, 1), (1000, 2), (4600, 2)] {
      assert_eq!(tape.event_at(ms), Some(event));
    }
    let recorded: Vec<_> = tape
      .events()
      .iter()
      .enumerate()
      .map(|(n, event)| {
        assert_eq!(tape.event_at(event.seek_ms(tape.timing())), Some(n));
        event.record(tape.timing())
      })
      .collect();
    assert_eq!(recorded, [0..1000, 600..1000, 600..4600]);
  }

  #[test]
  fn edited_order_uses_retained_source_time_and_can_preview_a_longer_out_point() {
    let mut clips = [clip(120, 900), clip(300, 1800)];
    clips[1].time_points = [449, 450, 1250]
      .map(|time_ms| crate::library::TimePoint {
        time_ms,
        end_ms: None,
        description: String::new(),
      })
      .to_vec();
    let trims = HashMap::from([(1, 450..1250), (0, 270..820)]);
    let map = TapeMap::trimmed(&clips, &[1, 0], &trims);
    assert_eq!(map.duration_ms(), 1350);
    assert_eq!(map.row(1), Some(0));
    assert_eq!(map.adjacent_marker(0, 400, None, true), Some((0, 1)));
    assert_eq!(map.adjacent_marker(0, 451, None, true), None);
    assert_eq!(map.at(799), Some((0, 1249)));
    assert_eq!(map.at(800), Some((1, 270)));
    assert_eq!(map.playback_at(800, -1.), Some((0, 1250)));
    assert_eq!(map.position(0, 1500), Some(800));
    assert_eq!(map.outgoing_position(0, 1500), Some(1050));
    assert_eq!(
      map.entry(1).unwrap().visible_source(800..1350),
      Some(270..820)
    );
  }

  #[test]
  fn a_zoomed_tape_preserves_source_times_across_a_filtered_cut() {
    let clips = [clip(1000, 5000), clip(0, 2000), clip(7000, 10_000)];
    let map = TapeMap::new(&clips, &[0, 2]);
    let entries = map.entries();
    assert_eq!(entries[0].visible_source(3500..4500), Some(4500..5000));
    assert_eq!(entries[1].visible_source(3500..4500), Some(7000..7500));
    assert_eq!(entries[1].visible_source(2000..4000), None);
    assert_eq!(entries[1].visible_source(4500..5000), Some(7500..8000));
  }

  #[test]
  fn cut_playback_is_bounded_by_the_two_visible_neighbors() {
    let clips = [
      clip(500, 1000),
      clip(0, 600),
      clip(3520, 5720),
      clip(6000, 6180),
    ];
    assert!(TapeMap::new(&clips, &[]).nearest_cut(0).is_none());
    assert!(TapeMap::new(&clips, &[1]).nearest_cut(20).is_none());
    let map = TapeMap::new(&clips, &[0, 2, 3]);
    let first = Cut {
      incoming: 1,
      start_ms: 0,
      join_ms: 500,
      end_ms: 1500,
    };
    let second = Cut {
      incoming: 2,
      start_ms: 1700,
      join_ms: 2700,
      end_ms: 2880,
    };
    for time in [0, 500, 1599] {
      assert_eq!(map.nearest_cut(time), Some(first));
    }
    for time in [1600, 2700, 2880] {
      assert_eq!(map.nearest_cut(time), Some(second));
    }
    assert_eq!(map.at(second.start_ms), Some((1, 4720)));
    assert_eq!(map.at(second.join_ms), Some((2, 6000)));
  }

  #[test]
  fn cut_navigation_skips_the_current_join_and_never_wraps() {
    let clips = [clip(500, 1000), clip(8000, 8370), clip(1200, 5200)];
    let map = TapeMap::new(&clips, &[0, 1, 2]);
    let prev = |time| map.adjacent_cut(time, false).map(|cut| cut.join_ms);
    let next = |time| map.adjacent_cut(time, true).map(|cut| cut.join_ms);
    assert_eq!(prev(0), None);
    assert_eq!(next(0), Some(500));
    assert_eq!(prev(500), None);
    assert_eq!(next(500), Some(870));
    assert_eq!(prev(510), Some(500));
    assert_eq!(next(510), Some(870));
    assert_eq!(prev(870), Some(500));
    assert_eq!(next(870), None);
    assert_eq!(prev(map.duration_ms()), Some(870));
    assert_eq!(next(map.duration_ms()), None);
  }

  #[test]
  fn markers_follow_visible_rows_then_source_time_and_preserve_equal_time_notes() {
    let mut clips = [
      clip(100, 200),
      clip(300, 400),
      clip(500, 600),
      clip(600, 700),
    ];
    let marker = |time_ms| crate::library::TimePoint {
      time_ms,
      end_ms: None,
      description: String::new(),
    };
    clips[0].time_points = vec![marker(150), marker(100), marker(150)];
    clips[1].time_points = vec![marker(320)];
    clips[3].time_points = vec![marker(600)];
    let tape = TapeMap::new(&clips, &[0, 2, 3]);
    assert_eq!(tape.adjacent_marker(0, 100, None, false), None);
    assert_eq!(tape.adjacent_marker(0, 100, None, true), Some((0, 0)));
    assert_eq!(tape.adjacent_marker(0, 150, Some(0), true), Some((0, 2)));
    assert_eq!(tape.adjacent_marker(0, 150, Some(2), false), Some((0, 0)));
    assert_eq!(tape.adjacent_marker(0, 150, None, false), Some((0, 1)));
    assert_eq!(tape.adjacent_marker(0, 200, None, true), Some((2, 0)));
    assert_eq!(tape.adjacent_marker(1, 550, None, false), Some((0, 2)));
    assert_eq!(tape.adjacent_marker(2, 600, None, true), None);
  }

  #[test]
  fn marker_intersections_keep_source_point_identity_and_only_visible_ranges() {
    let mut source = clip(100, 1000);
    source.time_points = [
      (200, Some(300)), // touches the in point
      (300, None),
      (250, Some(600)),
      (780, Some(900)),
      (800, None), // on the exclusive out point
      (500, Some(700)),
    ]
    .map(|(time_ms, end_ms)| crate::library::TimePoint {
      time_ms,
      end_ms,
      description: String::new(),
    })
    .to_vec();
    let tape = super::super::SourceTape {
      map: TapeMap::from_shots(
        &[source],
        &Placements::default(),
        [(0, 300..800)].into_iter(),
      ),
      ..Default::default()
    };
    let spans = tape
      .clip_markers()
      .iter()
      .map(|m| {
        (
          m.point,
          m.source_ms,
          m.source_end_ms,
          m.tape_ms,
          m.tape_end_ms,
        )
      })
      .collect::<Vec<_>>();
    assert_eq!(
      spans,
      [
        (1, 300, None, 0, None),
        (2, 300, Some(600), 0, Some(300)),
        (5, 500, Some(700), 200, Some(400)),
        (3, 780, Some(800), 480, Some(500)),
      ]
    );
    assert_eq!(tape.marker_at(0, Some(0), None), Some(0));
    assert_eq!(tape.marker_at(0, Some(0), Some(2)), Some(1));
    assert_eq!(tape.marker_at(50, Some(0), None), Some(1));
    assert_eq!(tape.marker_at(250, Some(0), None), Some(2));
    assert_eq!(tape.marker_at(400, Some(0), None), None);
    assert_eq!(tape.marker_at(500, Some(0), None), None);
  }

  #[test]
  fn a_point_marker_stays_selected_on_its_output_frame_without_extending_a_range() {
    let mut source = clip(100, 1000);
    source.time_points = [(167, None), (180, None), (265, Some(270))]
      .map(|(time_ms, end_ms)| crate::library::TimePoint {
        time_ms,
        end_ms,
        description: String::new(),
      })
      .to_vec();
    let tape = super::super::SourceTape {
      map: TapeMap::new(&[source], &[0]),
      ..Default::default()
    };
    assert_eq!(tape.marker_at(65, Some(0), None), None);
    assert_eq!(tape.marker_at(66, Some(0), None), Some(0));
    assert_eq!(tape.marker_at(99, Some(0), None), Some(1));
    assert_eq!(tape.marker_at(100, Some(0), None), None);
    assert_eq!(tape.marker_at(164, Some(0), None), None);
    assert_eq!(tape.marker_at(169, Some(0), None), Some(2));
    assert_eq!(tape.marker_at(170, Some(0), None), None);
  }

  #[test]
  fn empty_filter_has_no_seek_target() {
    let tape = TapeMap::new(&[clip(10, 20)], &[]);
    assert_eq!(tape.duration_ms(), 0);
    assert_eq!(tape.at(0), None);
    assert_eq!(tape.position(0, 10), None);
    assert_eq!(tape.visible_entries(0, 100), 0..0);
  }

  #[test]
  fn viewport_includes_partial_clips_and_excludes_adjacent_cuts() {
    let clips = [clip(10, 60), clip(130, 230), clip(300, 325)];
    let tape = TapeMap::new(&clips, &[0, 1, 2]);
    assert_eq!(tape.visible_entries(50, 150), 1..2);
    assert_eq!(tape.visible_entries(49, 151), 0..3);
    assert_eq!(tape.visible_entries(51, 52), 1..2);
    assert_eq!(tape.visible_entries(150, 200), 2..3);
    assert_eq!(tape.visible_entries(175, 200), 3..3);
    assert_eq!(tape.visible_entries(300, 400), 3..3);
    assert!(tape.visible_entries(75, 75).is_empty());
    assert!(tape.visible_entries(80, 70).is_empty());
  }

  #[test]
  fn filtered_order_preserves_source_offsets_and_exact_cuts() {
    let clips = [clip(300, 500), clip(500, 700), clip(900, 950)];
    let tape = TapeMap::new(&clips, &[2, 0]);
    assert_eq!(tape.duration_ms(), 250);
    assert_eq!(tape.entries()[0].index, 2);
    assert_eq!(tape.at(0), Some((0, 900)));
    assert_eq!(tape.at(49), Some((0, 949)));
    assert_eq!(tape.at(50), Some((1, 300)));
    assert_eq!(tape.playback_at(0, -1.), Some((0, 900)));
    assert_eq!(tape.playback_at(50, -2.), Some((0, 950)));
    assert_eq!(tape.playback_at(50, 1.), Some((1, 300)));
    assert_eq!(tape.playback_at(51, -1.), Some((1, 301)));
    assert_eq!(tape.at(250), Some((1, 500)));
    assert_eq!(tape.at(251), Some((1, 500)));
    assert_eq!(tape.position(1, 0), Some(50));
    assert_eq!(tape.position(1, 600), Some(250));
    for ms in 0..=tape.duration_ms() {
      let (row, source) = tape.at(ms).unwrap();
      assert_eq!(tape.position(row, source), Some(ms));
    }
  }

  #[test]
  fn oversized_totals_never_wrap_back_to_the_start() {
    let clips = [clip(0, u64::MAX - 2), clip(100, 200), clip(400, 500)];
    let tape = TapeMap::new(&clips, &[0, 1, 2]);
    assert_eq!(tape.duration_ms(), u64::MAX);
    assert_eq!(tape.at(u64::MAX - 1), Some((1, 101)));
    assert_eq!(tape.at(u64::MAX), Some((2, 500)));
    assert_eq!(tape.position(1, 150), Some(u64::MAX));
    assert_eq!(tape.visible_entries(0, u64::MAX), 0..2);
    assert_eq!(tape.visible_entries(u64::MAX - 2, u64::MAX), 1..2);
  }
}
