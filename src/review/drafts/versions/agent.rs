use super::*;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum RequestedSide {
  A,
  B,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Matching {
  Source,
  Time,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::review::drafts) struct Switch {
  side: RequestedSide,
  matching: Option<Matching>,
}

impl Review {
  pub(in crate::review::drafts) fn agent_version_state(&self) -> Option<Value> {
    let session = self.versions.as_ref()?;
    Some(json!({
      "a": session.version(Side::A).number,
      "b": session.version(Side::B).number,
      "side": match session.active { Side::A => "a", Side::B => "b" },
      "matching": match session.mode { Mode::Source => "source", Mode::Time => "time" },
    }))
  }

  pub(in crate::review::drafts) fn agent_switch_version(
    &mut self,
    request: Switch,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    let session = self
      .versions
      .as_ref()
      .ok_or("Compare two saved versions first.")?;
    let side = match request.side {
      RequestedSide::A => Side::A,
      RequestedSide::B => Side::B,
    };
    let mode = match request.matching {
      Some(Matching::Source) => Mode::Source,
      Some(Matching::Time) => Mode::Time,
      None => session.mode,
    };
    // Validate the requested match before changing either the UI mode or
    // the active version. A failed source match leaves both untouched.
    if session.active != side {
      let from = &session.version(session.active).timeline;
      let to = &session.version(side).timeline;
      let mut position = self.tape_position();
      if mode == Mode::Source {
        position = from.held_position(position, self.selected);
      }
      from.target(position, to, mode).map_err(|miss| match miss {
        Miss::Missing => "The other version does not contain this shot.",
        Miss::Trimmed => "The other version trimmed this frame.",
        Miss::Ambiguous => "Several shots contain this frame. Choose time matching.",
      })?;
    }
    self.set_version_mode(mode, cx);
    self.switch_version(side, false, cx);
    Ok(())
  }
}
