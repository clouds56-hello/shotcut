//! Match one source frame to an identified placement in the working cut.
//! A shot ID is local to its sequence. Never seek by a cached row number.
use super::*;
use crate::{render::View, timing::Timeline};

mod view;

impl Placement {
  fn action(&self, clip_id: &str) -> Action {
    Action::MatchFrame {
      sequence_id: self.sequence_id.clone(),
      shot_id: self.shot_id.clone(),
      clip_id: clip_id.to_owned(),
      source_ms: None,
    }
  }

  fn destination(&self, current: u64, explicit: Option<u64>) -> Result<u64, String> {
    if let Some(time) = explicit {
      return self
        .retained
        .contains(&time)
        .then_some(time)
        .ok_or_else(|| "Source time is outside this shot's retained interval.".into());
    }
    Ok(if self.retained.contains(&current) {
      current
    } else {
      self.retained.start
    })
  }
}

fn single_use(uses: &[Placement], source_ms: u64) -> Option<&Placement> {
  if let [only] = uses {
    return Some(only);
  }
  let mut matches = uses.iter().filter(|p| p.retained.contains(&source_ms));
  let first = matches.next()?;
  matches.next().is_none().then_some(first)
}

// Preserve the exact playhead when returning from a hold or from a rounded
// source timestamp. Otherwise use the inverse of the actual playback curve.
fn match_position(timing: &Timeline, row: usize, source_ms: u64, parked: u64) -> (u64, View) {
  let in_shot = timing.start_ms(row)..timing.end_ms(row);
  let time = if in_shot.contains(&parked) && timing.source_ms(row, parked) == source_ms {
    parked
  } else {
    timing.position(row, source_ms).expect("resolved placement")
  };
  // In the other half of a dissolve Program selects the adjacent shot.
  // Show the requested input at the same output time instead of moving the cut.
  let view = if timing.dominant_range(row).contains(&time) {
    View::Program
  } else if time < timing.join_ms(row) {
    View::SourceIncoming
  } else {
    View::Source
  };
  (time, view)
}

impl Review {
  pub(super) fn match_frame(
    &mut self,
    id: &str,
    shot_id: &str,
    clip_id: &str,
    source_ms: Option<u64>,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.can_navigate_project()?;
    if self.preview.is_some() {
      return Err("Match a frame from Files or Clips.".into());
    }
    let (placement, current) = if self.files.active() {
      if !self.snapshot.ready || self.snapshot.seeking {
        return Err("Wait for a playable source frame.".into());
      }
      let linked = self.files.shots().iter().find(|s| {
        s.clip_id == clip_id && s.placement.sequence_id == id && s.placement.shot_id == shot_id
      });
      (linked.map(|s| &s.placement), self.file_time())
    } else {
      let clip = self
        .current()
        .filter(|c| c.segment_id == clip_id)
        .ok_or("The selected source clip changed. Read the current clip again.")?;
      let linked = self
        .library_uses
        .placements(clip)
        .unwrap_or_default()
        .iter()
        .find(|p| p.sequence_id == id && p.shot_id == shot_id);
      (linked, self.source_position(clip))
    };
    let at = placement
      .ok_or("This clip is no longer used by the requested shot.")?
      .destination(current, source_ms)?;

    // Prepare off screen so an unresolved source or an invalid target
    // leaves the selected clip, filters and temporary marks intact.
    self.prepare_sequence(id, false, true, cx)?;
    if self.tabs[id].tape.historical.is_some() {
      self.resume_history(id, cx)?;
    }
    let tab = &self.tabs[id];
    if tab.comparison.adjusted() {
      return Err("Finish the proposed cut in this sequence before matching a frame.".into());
    }
    let tape = &tab.tape;
    let row = tape.placements.locate(
      &self.library.clips,
      tape.keys(),
      Some(clip_id),
      Some(shot_id),
    )?;
    if !tape
      .shot_range(row)
      .is_some_and(|range| range.contains(&at))
    {
      return Err("The shot was trimmed. Read its retained interval again.".into());
    }
    let (time, view) = match_position(tape.timing(), row, at, tab.position);
    let mut tab = self.tabs.remove(id).expect("prepared target");
    tab.position = time;
    tab.tape.resume_follow();
    self.prepare_monitor_view(view);
    self.show_tab(tab, cx);
    self.follow_tape_view();
    Ok(())
  }

  pub(in crate::review) fn match_shortcut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if self.preview.is_some() {
      self.navigate_project(
        Action::Source {
          shot_id: None,
          segment_id: None,
        },
        window,
        cx,
      );
      return;
    }
    if self.files.active() {
      if self.files.shots().is_empty()
        || !self.snapshot.ready
        || self.snapshot.seeking
        || self.files.has_form()
      {
        return;
      }
      let target = {
        let mut matches = self.file_matches();
        match (matches.next(), matches.next()) {
          (Some(shot), None) => Some(shot.placement.action(&shot.clip_id)),
          _ => None,
        }
      };
      if let Some(action) = target {
        self.navigate_project(action, window, cx);
      } else {
        self.set_panels(None, Some(true));
        self.select_file_inspector(files::Inspector::Shots, cx);
        self.focus_player(window, cx);
      }
      return;
    }
    let Some(clip) = self.current() else { return };
    let uses = self.library_uses.placements(clip).unwrap_or_default();
    if let Some(target) = single_use(uses, self.source_position(clip)) {
      self.navigate_project(target.action(&clip.segment_id), window, cx);
    } else if !uses.is_empty() {
      self.set_panels(None, Some(true));
      self
        .inspector_scroll
        .set_offset(gpui::point(px(0.), px(0.)));
      self.focus_player(window, cx);
      cx.notify();
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::timing::{Speed, SpeedKey, Transition};

  #[test]
  fn only_an_unambiguous_placement_can_skip_the_chooser() {
    let placement = |shot: usize, retained| Placement {
      sequence_id: "cut".into(),
      shot_id: shot.to_string(),
      shot,
      retained,
    };
    let rows = [placement(1, 100..300), placement(2, 250..400)];
    assert!(single_use(&rows, 0).is_none());
    assert_eq!(single_use(&rows, 100), Some(&rows[0]));
    assert!(single_use(&rows, 250).is_none());
    assert_eq!(single_use(&rows, 300), Some(&rows[1]));
    assert!(single_use(&rows, 400).is_none());
    let only = single_use(&rows[..1], 400).unwrap();
    assert_eq!(only.destination(400, None), Ok(100));
    assert!(only.destination(150, Some(300)).is_err());
  }

  #[test]
  fn return_to_the_exact_millisecond_of_a_hold_or_speed_ramp() {
    let key = |source_ms, rate, hold_ms| SpeedKey {
      source_ms,
      rate,
      hold_ms,
    };
    let speed = Speed {
      rate: 1.,
      keyframes: vec![key(1000, 1., 0), key(2000, 2., 500), key(3000, 0.5, 0)],
    };
    let timing = Timeline::new([(1000..3000, speed, Transition::default())]).unwrap();
    // The hold starts at 693.147… ms. The first whole ms inside it is 694.
    assert_eq!(match_position(&timing, 0, 2000, 0), (694, View::Program));
    assert_eq!(match_position(&timing, 0, 2000, 916), (916, View::Program));
    for time in 0..timing.duration_ms() {
      let source = timing.source_ms(0, time);
      assert_eq!(
        match_position(&timing, 0, source, time),
        (time, View::Program)
      );
    }
  }
}
