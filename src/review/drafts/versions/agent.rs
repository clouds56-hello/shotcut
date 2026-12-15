use super::*;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Layout {
  Split,
  Single,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::review::drafts) struct Switch {
  side: Option<Side>,
  matching: Option<Mode>,
  layout: Option<Layout>,
}

impl Review {
  pub(in crate::review::drafts) fn agent_version_state(&self) -> Option<Value> {
    let session = self.versions.as_ref()?;
    Some(json!({
      "a": session.version(Side::A).number,
      "b": session.version(Side::B).number,
      "side": session.active,
      "matching": session.mode,
      "layout": if session.split { "split" } else { "single" },
    }))
  }

  // Keep the moving clocks out of the edit fingerprint used by watch.
  pub(in crate::review) fn version_view_state(&self) -> Option<Value> {
    let session = self.versions.as_ref()?;
    let position = self.version_position();
    let pane = |side| {
      let active = side == session.active;
      let timeline = &session.version(side).timeline;
      let target = if active {
        Ok(position)
      } else {
        session.target(position)
      };
      let status = match target {
        Err(Miss::Missing) => "missing",
        Err(Miss::Trimmed) => "trimmed",
        Err(Miss::Ambiguous) => "ambiguous",
        Ok(t) if t >= timeline.duration() => "end",
        Ok(_) => "matched",
      };
      let time = target.ok();
      json!({
        "tape_ms": time,
        "source_ms": time.and_then(|ms| timeline.locate(ms)).map(|(_, source)| source),
        "status": status,
        "visible": active || session.split,
        "ready": (active || session.split) && time.is_some() && self.snapshot.ready && !self.snapshot.seeking,
      })
    };
    Some(json!({"a":pane(Side::A), "b":pane(Side::B)}))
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
    if request.side.is_none() && request.matching.is_none() && request.layout.is_none() {
      return Err("Choose a comparison side, matching mode or layout.".into());
    }
    self
      .configure_versions(
        request.side.unwrap_or(session.active),
        request.matching.unwrap_or(session.mode),
        request
          .layout
          .map_or(session.split, |layout| matches!(layout, Layout::Split)),
        cx,
      )
      .map_err(str::to_owned)
  }
}
