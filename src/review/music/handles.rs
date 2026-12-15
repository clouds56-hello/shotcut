//! The two bottom grips edit the retained source. The two top grips set
//! fade lengths from the audible boundaries, including at the end of V1.
use super::*;
use clip::Patch;
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Handle {
  TrimIn,
  TrimOut,
  FadeIn,
  FadeOut,
}

impl Handle {
  pub fn id(self) -> &'static str {
    match self {
      Self::TrimIn => "music-trim-in",
      Self::TrimOut => "music-trim-out",
      Self::FadeIn => "music-fade-in",
      Self::FadeOut => "music-fade-out",
    }
  }

  pub fn label(self) -> &'static str {
    match self {
      Self::TrimIn => "Trim in",
      Self::TrimOut => "Trim out",
      Self::FadeIn => "Fade in",
      Self::FadeOut => "Fade out",
    }
  }

  pub fn time(self, r: Region) -> u64 {
    match self {
      Self::TrimIn => r.tape_in_ms,
      Self::TrimOut => r.tape_out_ms,
      Self::FadeIn => r.tape_in_ms + r.fade_in_ms,
      Self::FadeOut => r.tape_out_ms - r.fade_out_ms,
    }
  }

  pub fn display(self, r: Region) -> String {
    let value = match self {
      Self::TrimIn => format_time(r.source_in_ms),
      Self::TrimOut => format_time(r.source_out_ms),
      Self::FadeIn => format!("{} ms", r.fade_in_ms),
      Self::FadeOut => format!("{} ms", r.fade_out_ms),
    };
    format!("{}  {value}", self.label())
  }

  pub fn limits(self, p: Placement, r: Region, duration: u64) -> (u64, u64) {
    match self {
      Self::TrimIn => (p.start_ms.max(0) as u64, r.tape_out_ms - 1),
      Self::TrimOut => (
        r.tape_in_ms + 1,
        p.duration_ms
          .saturating_add_signed(p.start_ms)
          .min(duration),
      ),
      Self::FadeIn => (r.tape_in_ms, r.tape_out_ms - r.fade_out_ms),
      Self::FadeOut => (r.tape_in_ms + r.fade_in_ms, r.tape_out_ms),
    }
  }

  pub fn patch(self, p: Placement, r: Region, at: Option<u64>) -> Patch {
    let source = |time: u64| time.saturating_add_signed(-p.start_ms);
    match self {
      Self::TrimIn => Patch {
        in_ms: Some(at.map_or(0, source)),
        ..Patch::default()
      },
      Self::TrimOut => Patch {
        out_ms: Some(at.map_or(p.duration_ms, source)),
        ..Patch::default()
      },
      Self::FadeIn => Patch {
        fade_in_ms: Some(at.map_or(0, |ms| ms - r.tape_in_ms)),
        fade_out_ms: Some(r.fade_out_ms),
        ..Patch::default()
      },
      Self::FadeOut => Patch {
        fade_in_ms: Some(r.fade_in_ms),
        fade_out_ms: Some(at.map_or(0, |ms| r.tape_out_ms - ms)),
        ..Patch::default()
      },
    }
  }
}
