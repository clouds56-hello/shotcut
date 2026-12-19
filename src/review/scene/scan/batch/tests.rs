use super::*;

fn complete(checks: &mut Checks, at: &[u64]) {
  let target = checks.target(&Arc::new(())).unwrap();
  let first = target.span.samples.start;
  let report = Report {
    pictures: Vec::new(),
    mean: vec![0.; (target.span.samples.end - first) as usize],
    changes: at
      .iter()
      .map(|&ms| {
        let i = (frame_at(ms) - first) as usize;
        continuity::Change {
          frames: i..i + 1,
          region: [0., 0., 1., 1.],
          peak: 255.,
          transparent: true,
        }
      })
      .collect(),
  };
  let data = Readings::continuity(report, &target.span);
  checks.finish(&target, Ok(data));
}

#[test]
fn split_placement_uses_one_page_and_one_owner_per_change() {
  let mut checks = Checks::default();
  let source = Subject::Placement("layer".into());
  checks.add(2, 3, source.clone(), 100..433, 100..366);
  checks.add(3, 1, source.clone(), 100..433, 366..433);
  assert_eq!(checks.pending.len(), 1);
  assert_eq!(checks.totals().pending, 2);
  complete(&mut checks, &[133, 366]);
  assert_eq!(checks.row(2).unwrap().changes, 1);
  assert_eq!(checks.input(2, 3).unwrap().cues[0].start_ms, 133);
  assert_eq!(checks.input(3, 1).unwrap().cues[0].start_ms, 366);
  assert_eq!(checks.totals().transparent, 2);
  assert_eq!(checks.totals().ready, 2);
  checks.add(3, 1, source, 100..433, 366..433);
  assert!(!checks.busy());
  checks.refresh(3);
  checks.refresh(2);
  assert_eq!(checks.pending.len(), 1);
  assert_eq!(checks.totals().changes, 0);
  assert_eq!(checks.totals().pending, 2);
  complete(&mut checks, &[]);
  assert_eq!(checks.totals().ready, 2);
}

#[test]
fn stop_retains_complete_shots_and_reuses_a_partial_shots_pages() {
  let mut checks = Checks::default();
  let first = Subject::Primary("one".into());
  let next = Subject::Primary("two".into());
  let clip = Subject::Placement("two".into());
  checks.add(0, 0, first, 0..100, 0..100);
  checks.add(1, 0, next.clone(), 100..600, 100..600);
  checks.add(1, 1, clip.clone(), 100..600, 100..600);
  complete(&mut checks, &[]);
  complete(&mut checks, &[133]);
  assert_eq!(checks.row(1).unwrap().ready, 1);
  assert_eq!(checks.row(1).unwrap().pending, 1);
  checks.stop();
  assert!(!checks.busy());
  assert_eq!(checks.count(), 1);
  assert!(checks.row(1).is_none());
  assert_eq!(checks.totals().changes, 0);
  checks.add(1, 0, next, 100..600, 100..600);
  checks.add(1, 1, clip, 100..600, 100..600);
  assert_eq!(checks.pending.len(), 1);
  assert_eq!(checks.totals().changes, 1);
  let pending = checks.target(&Arc::new(())).unwrap();
  checks.finish(&pending, Err("Media offline".into()));
  assert_eq!(checks.totals().unavailable, 1);
  assert_eq!(checks.input(1, 1).unwrap().status(), "unavailable");
  assert_eq!(checks.totals().ready, 2);
}

#[test]
fn long_placement_decodes_only_pages_touching_the_requested_shot() {
  let mut checks = Checks::default();
  let subject = Subject::Placement("overlay".into());
  let full = 100..75000;
  let start = Span::at(full.clone(), 60000, Mode::Continuity)
    .unwrap()
    .next_ms
    .unwrap();
  checks.add(9, 1, subject.clone(), full.clone(), start - 100..start);
  assert_eq!(checks.pending.len(), 1);
  checks.add(10, 1, subject, full, start..start + 100);
  assert_eq!(checks.pending.len(), 2);
  // Padded samples on the first page include the next change but
  // ownership belongs to the next page, and therefore the later shot.
  complete(&mut checks, &[start]);
  assert_eq!(checks.totals().changes, 0);
  complete(&mut checks, &[start]);
  let mark = checks.input(10, 1).unwrap().cues[0];
  assert_eq!(mark.start_ms, start);
  assert!(mark.before_ms < start);
  assert_eq!(checks.row(9).unwrap().changes, 0);
  assert_eq!(checks.totals().changes, 1);
}

#[test]
fn an_input_without_an_output_sample_is_never_reported_as_checked() {
  let mut checks = Checks::default();
  checks.add(0, 1, Subject::Placement("blink".into()), 13..16, 13..16);
  assert_eq!(checks.input(0, 1).unwrap().status(), "unavailable");
  assert_eq!(checks.totals().ready, 0);
  assert!(!checks.busy());
}
