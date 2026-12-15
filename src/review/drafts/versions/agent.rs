use super::*;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::review::drafts) struct Switch {
  side: Option<Side>,
  matching: Option<Mode>,
  layout: Option<Layout>,
  wipe: Option<wipe::Change>,
}

impl Review {
  pub(in crate::review::drafts) fn agent_version_state(&self) -> Option<Value> {
    self
      .versions
      .as_ref()
      .map(|session| json!(session.settings()))
  }

  // Keep the moving clocks out of the edit fingerprint used by watch.
  pub(in crate::review) fn version_view_state(&self) -> Option<Value> {
    let session = self.versions.as_ref()?;
    let position = self.version_position();
    let layout = session.displayed_layout(position);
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
      let visible = match layout {
        Layout::Split => true,
        Layout::Single => active,
        Layout::Wipe => session.wipe.visible(side),
      };
      json!({
        "tape_ms": time,
        "source_ms": time.and_then(|ms| timeline.locate(ms)).map(|(_, source)| source),
        "status": status,
        "visible": visible,
        "ready": visible && time.is_some() && self.snapshot.ready && !self.snapshot.seeking,
      })
    };
    Some(json!({
      "a":pane(Side::A), "b":pane(Side::B),
      "layout":layout,
      "dragging":session.wipe_drag.is_some()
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
    if request.side.is_none()
      && request.matching.is_none()
      && request.layout.is_none()
      && request.wipe.is_none()
    {
      return Err("Choose a comparison side, matching mode or layout.".into());
    }
    let (layout, wipe) = if let Some(change) = request.wipe {
      if request.layout.is_some_and(|layout| layout != Layout::Wipe) {
        return Err("Use the wipe layout when changing the divider.".into());
      }
      (Layout::Wipe, session.wipe.updated(change)?)
    } else {
      (request.layout.unwrap_or(session.layout), session.wipe)
    };
    self
      .configure_versions(
        request.side.unwrap_or(session.active),
        request.matching.unwrap_or(session.mode),
        layout,
        wipe,
        cx,
      )
      .map_err(str::to_owned)
  }
}
