use super::*;

#[test]
fn sample_only_output_frames_inside_the_placement() {
  let span = Span::at(14..244, 20, Mode::Alpha).unwrap();
  assert_eq!(span.frames, 1..8);
  assert_eq!(span.end_ms, 244);
  assert_eq!(span.index(20), None);
  assert_eq!(span.index(33), Some(0));
  assert_eq!(span.index(243), Some(6));
  assert!(Span::at(14..33, 22, Mode::Alpha).is_none());
  assert!(Span::at(66..83, 83, Mode::Alpha).is_none());
  assert_eq!(Span::at(66..83, 67, Mode::Alpha).unwrap().frames, 2..3);
}

#[test]
fn neighboring_frames_bracket_dropouts_even_across_scan_boundaries() {
  for total in [
    2,
    MAX_FRAMES - 1,
    MAX_FRAMES,
    MAX_FRAMES + 1,
    MAX_FRAMES * 2,
    MAX_FRAMES * 10 + 17,
  ] {
    let start = frame_start(7);
    let end = frame_start(7 + total);
    for n in 7..7 + total {
      let s = Span::at(start..end, frame_start(n), Mode::Alpha).unwrap();
      assert_eq!(s.clipped, total > MAX_FRAMES);
      assert!(s.frames.end - s.frames.start <= MAX_FRAMES);
      assert!(s.frames.start >= 7 && s.frames.end <= 7 + total);
      assert!(s.frames.contains(&n));
      if n > 7 {
        assert!(s.frames.contains(&(n - 1)))
      }
      if n + 1 < 7 + total {
        assert!(s.frames.contains(&(n + 1)))
      }
    }
  }
}

#[test]
fn isolated_holes_are_distinct_from_fades_empty_inputs_and_faint_ink() {
  let a = Readings::alpha(vec![0.0, 0.0, 0.001, 0.1, 0.0, 0.7, 0.0, 0.0, 1.0, 0.0]);
  assert_eq!(a.markers, [4..5, 6..8]);
  assert_eq!(a.marker(7, true), Some(4));
  assert_eq!(a.marker(7, false), Some(4));
  assert_eq!(a.marker(3, false), Some(6));
  assert_eq!(Readings::alpha(vec![0.; 15]).marker(0, true), None);
  assert_eq!(
    Readings::alpha(vec![0., 0.1, 0.5, 1., 0.005, 0.]).marker(2, false),
    None
  );
}

#[test]
fn each_continuity_page_owns_its_marks_and_reads_both_sides_of_the_seam() {
  for count in [
    1,
    MAX_FRAMES - 1,
    MAX_FRAMES,
    MAX_FRAMES + 1,
    MAX_FRAMES * 8 + 1,
  ] {
    let start = frame_start(7);
    let end = frame_start(7 + count);
    let mut at = Some(start);
    let mut first = 7;
    while let Some(time) = at {
      let page = Span::at(start..end, time, Mode::Continuity).unwrap();
      assert_eq!(page.frames.start, first);
      assert!(page.samples.end - page.samples.start <= MAX_FRAMES);
      assert!(page.samples.start <= page.frames.start && page.samples.end >= page.frames.end);
      if page.frames.start > 7 {
        assert!(page.samples.contains(&(page.frames.start - 2)))
      }
      if page.next_ms.is_some() {
        assert!(page.samples.contains(&(page.frames.end + 2)))
      }
      for n in page.frames.clone() {
        let spot = Span::at(start..end, frame_start(n), Mode::Continuity).unwrap();
        assert_eq!(spot, page);
      }
      assert_eq!(page.sample_time(page.visible().start), time);
      first = page.frames.end;
      at = page.next_ms;
    }
    assert_eq!(first, 7 + count);
  }
}
