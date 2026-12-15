//! One source selection and two independent fades on A2. Editing a
//! boundary leaves the source-to-timeline mapping of all retained hits alone.
use super::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Patch {
  pub in_ms: Option<u64>,
  pub out_ms: Option<u64>,
  pub tape_ms: Option<u64>,
  pub fade_in_ms: Option<u64>,
  pub fade_out_ms: Option<u64>,
  pub fade_in_midpoint_pct: Option<FadeCurve>,
  pub fade_out_midpoint_pct: Option<FadeCurve>,
  #[serde(default)]
  pub reset: bool,
  #[serde(default)]
  pub dry_run: bool,
}

#[derive(Clone, Copy, Serialize)]
pub(super) struct Plan {
  pub start_ms: i64,
  pub clip: AudioClip,
  pub region: Option<Region>,
}

impl Placement {
  pub fn cleared(mut self) -> Self {
    self.clip = AudioClip::default();
    self
  }
}

impl Patch {
  pub fn plan(self, current: Placement, duration: u64) -> Result<Plan, String> {
    let changes = self.in_ms.is_some()
      || self.out_ms.is_some()
      || self.tape_ms.is_some()
      || self.fade_in_ms.is_some()
      || self.fade_out_ms.is_some()
      || self.fade_in_midpoint_pct.is_some()
      || self.fade_out_midpoint_pct.is_some();
    if self.reset == changes {
      return Err("Supply clip settings or reset the selection and fades.".into());
    }
    if self.reset {
      // V1 may have been shortened past A2. Clearing the edit must still
      // work without moving a cue back onto the picture.
      let next = current.cleared();
      return Ok(Plan {
        start_ms: next.start_ms,
        clip: next.clip,
        region: next.region(duration),
      });
    }
    let mut next = current;
    if let Some(in_ms) = self.in_ms {
      next.clip.in_ms = in_ms;
    }
    if let Some(out_ms) = self.out_ms {
      next.clip.out_ms = (out_ms != current.duration_ms).then_some(out_ms);
    }
    if let Some(tape_ms) = self.tape_ms {
      next.start_ms = aligned_start(next.clip.in_ms, tape_ms)?;
    }
    // Check bounds before doing any subtractions. Shortening the selection
    // automatically shortens existing fades if they no longer fit.
    let selection = next.clip.selection(current.duration_ms)?;
    let mut clip = next.clip.fit_fades(selection.end - selection.start);
    let span = next
      .slice(0..duration)
      .ok_or("Keep some of the selected music on the timeline.")?;
    if self.fade_in_ms.is_some() || self.fade_out_ms.is_some() {
      clip.fade_in_ms = self.fade_in_ms.unwrap_or(clip.fade_in_ms);
      clip.fade_out_ms = self.fade_out_ms.unwrap_or(clip.fade_out_ms);
      if clip
        .fade_in_ms
        .checked_add(clip.fade_out_ms)
        .is_none_or(|n| n > span.tape.end - span.tape.start)
      {
        return Err("Keep both fades inside the audible part of the clip.".into());
      }
    }
    clip.fade_in_midpoint_pct = self
      .fade_in_midpoint_pct
      .unwrap_or(clip.fade_in_midpoint_pct.for_duration(clip.fade_in_ms));
    clip.fade_out_midpoint_pct = self
      .fade_out_midpoint_pct
      .unwrap_or(clip.fade_out_midpoint_pct.for_duration(clip.fade_out_ms));
    clip.validate(Some(current.duration_ms))?;
    let region = Region::new(span.source, span.tape.start, clip);
    Ok(Plan {
      start_ms: next.start_ms,
      clip,
      region: Some(region),
    })
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn trims_preserve_hit_positions_and_explicit_placement_moves_the_retained_head() {
    let song = Placement {
      start_ms: -300,
      duration_ms: 4000,
      clip: AudioClip::default(),
    };
    let edit = Patch {
      in_ms: Some(700),
      out_ms: Some(2700),
      fade_in_ms: Some(250),
      fade_out_ms: Some(500),
      ..Patch::default()
    };
    let plan = edit.plan(song, 2000).unwrap();
    assert_eq!(plan.start_ms, -300);
    let region = plan.region.unwrap();
    assert_eq!(region.source_at(1450), Some(1750));
    assert_eq!(region.gain(1750.), 0.5);
    assert_eq!(region.source_at(399), None);
    let anchored = Patch {
      tape_ms: Some(80),
      ..edit
    }
    .plan(song, 3000)
    .unwrap();
    assert_eq!(anchored.start_ms, -620);
    assert_eq!(anchored.region.unwrap().source_at(80), Some(700));
    let selected = Placement {
      clip: plan.clip,
      ..song
    };
    let outside = Patch {
      reset: true,
      ..Patch::default()
    }
    .plan(
      Placement {
        start_ms: 3000,
        ..selected
      },
      2000,
    )
    .unwrap();
    assert_eq!(outside.start_ms, 3000);
    assert!(outside.region.is_none() && outside.clip.is_default());
    let narrow = Patch {
      out_ms: Some(1000),
      ..Patch::default()
    }
    .plan(selected, 2000)
    .unwrap();
    assert_eq!(
      (narrow.clip.fade_in_ms, narrow.clip.fade_out_ms),
      (100, 200)
    );
    assert!(
      Patch {
        reset: true,
        ..Patch::default()
      }
      .plan(selected, 2000)
      .unwrap()
      .clip
      .is_default()
    );
    for invalid in [
      Patch::default(),
      Patch {
        in_ms: Some(2900),
        ..edit
      },
      Patch {
        out_ms: Some(4001),
        ..edit
      },
      Patch {
        fade_out_ms: Some(u64::MAX),
        ..edit
      },
      Patch {
        fade_out_ms: Some(1600),
        ..edit
      },
      Patch {
        tape_ms: Some(2000),
        ..edit
      },
      Patch {
        reset: true,
        ..edit
      },
    ] {
      assert!(invalid.plan(song, 2000).is_err());
    }
  }
}
