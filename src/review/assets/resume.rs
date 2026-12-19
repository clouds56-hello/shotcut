//! Restore an open image or audio viewer over the underlying workspace.
//! Row numbers can change across scans and a filename can be reused.
use super::*;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(in crate::review) struct SavedAssets {
  layout: Layout,
  focus: Pane,
  query: String,
  asset_id: Option<String>,
  position_ms: Option<u64>,
  image_duration_ms: u64,
}

impl Pool {
  pub(in crate::review) fn bookmark(&self) -> Option<SavedAssets> {
    Some(SavedAssets {
      layout: self.layout?,
      focus: self.focus,
      query: self.query.clone(),
      asset_id: self.selected().map(|item| item.asset_id.clone()),
      position_ms: self.audio().map(|a| self.audition.time(a.duration_ms)),
      image_duration_ms: self.duration_ms,
    })
  }
}

impl Review {
  pub(in crate::review) fn restore_assets(&mut self, saved: SavedAssets, cx: &mut Context<Self>) {
    if (saved.layout == Layout::Dock && !self.can_dock_assets())
      || saved.query.contains(['\r', '\n', '\0'])
    {
      return;
    }
    self.assets.layout = Some(saved.layout);
    self.assets.focus = match saved.layout {
      Layout::Dock => saved.focus,
      Layout::Browser => Pane::Source,
    };
    self.assets.duration_ms = saved.image_duration_ms.clamp(500, inputs::HOLD_MS);
    self.assets.filter(&saved.query);
    self
      .asset_search
      .update(cx, |input, cx| input.set_text(saved.query, cx));
    // A replaced or offline file leaves the search open with no selection.
    // Preparing it is asynchronous and must never start audio on launch.
    if let Some(id) = saved.asset_id
      && self.prepare_input(&id, cx).is_ok()
    {
      self.assets.audition.position = saved.position_ms.unwrap_or_default();
    }
    cx.notify();
  }
}
