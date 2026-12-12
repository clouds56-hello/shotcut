use super::*;
use serde::Serialize;
use std::{collections::BTreeMap, time::Instant};

// This is the complete set of fields shared with an editor. Local paths,
// descriptions and working marks stay in the viewer.
#[derive(Serialize)]
struct Pick {
  segment_id: String,
  source_file: String,
  start_ms: u64,
  end_ms: u64,
}

#[derive(Serialize)]
struct PickList<'a> {
  schema_version: u32,
  total_duration_ms: u128,
  picks: Vec<&'a Pick>,
}

#[derive(Default)]
pub(super) struct Picks {
  // Library indices are in source order, independent of filters and edit order.
  entries: BTreeMap<usize, Pick>,
  total_ms: u128,
  copied_at: Option<Instant>,
}

impl Picks {
  pub(super) fn insert(&mut self, index: usize, clip: &Clip) {
    self.remove(index);
    self.entries.insert(
      index,
      Pick {
        segment_id: clip.segment_id.clone(),
        source_file: clip.source_file.clone(),
        start_ms: clip.start_ms,
        end_ms: clip.end_ms,
      },
    );
    self.total_ms += u128::from(clip.end_ms - clip.start_ms);
    self.copied_at = None;
  }

  pub(super) fn remove(&mut self, index: usize) {
    if let Some(previous) = self.entries.remove(&index) {
      self.total_ms -= u128::from(previous.end_ms - previous.start_ms);
      self.copied_at = None;
    }
  }

  pub(super) fn json(&self) -> Option<String> {
    if self.entries.is_empty() {
      return None;
    }
    serde_json::to_string_pretty(&PickList {
      schema_version: 1,
      total_duration_ms: self.total_ms,
      picks: self.entries.values().collect(),
    })
    .ok()
  }

  pub(super) fn expire_feedback(&mut self) -> bool {
    self
      .copied_at
      .take_if(|time| time.elapsed() >= Duration::from_secs(2))
      .is_some()
  }
}

impl Review {
  pub(in crate::review) fn picked_indices(&self) -> Vec<usize> {
    self.flags.picks.entries.keys().copied().collect()
  }

  pub(in crate::review) fn can_play_picks(&self) -> bool {
    self.preview.is_none()
      && !self.loading
      && !self.flags.saving()
      && self.source_dir.is_some()
      && self.player.is_ok()
      && !self.flags.picks.entries.is_empty()
  }

  fn picks_ready(&self) -> bool {
    !self.loading
      && !self.flags.saving()
      && self.flags.error().is_none()
      && self.library.errors.is_empty()
      && !self.flags.picks.entries.is_empty()
  }

  fn copy_picks(&mut self, cx: &mut Context<Self>) {
    if self.picks_ready()
      && let Some(json) = self.flags.picks.json()
    {
      cx.write_to_clipboard(ClipboardItem::new_string(json));
      self.flags.picks.copied_at = Some(Instant::now());
      cx.notify();
    }
  }

  pub(in crate::review) fn pick_summary(&self, cx: &mut Context<Self>) -> Div {
    let picks = &self.flags.picks;
    let count = picks.entries.len();
    let label = if count == 1 {
      "1 pick".into()
    } else {
      format!("{count} picks")
    };
    let duration = u64::try_from(picks.total_ms)
      .map(format_time)
      .unwrap_or_else(|_| "—".into());
    let tip = if self.flags.error().is_some() || !self.library.errors.is_empty() {
      "Resolve unreadable clips or flags and refresh before copying"
    } else {
      "Copy all picks in this folder as JSON, including filtered clips"
    };
    let copied = picks.copied_at.is_some();
    div()
      .flex()
      .flex_none()
      .h(px(38.))
      .items_center()
      .gap_1()
      .px_2()
      .border_t_1()
      .border_color(rgb(BASE))
      .bg(rgb(RAISED))
      .child(
        div()
          .truncate()
          .text_color(rgb(if count > 0 {
            Decision::Pick.color()
          } else {
            MUTED
          }))
          .child(label),
      )
      .child(timecode(duration).text_color(rgb(MUTED)))
      .child(div().flex_1())
      .child(
        button("play-picks", "Play picks", self.can_play_picks())
          .h(px(24.))
          .flex_none()
          .tooltip(hint("Play all picks from this folder    P"))
          .when_else(
            self.can_play_picks(),
            |item| {
              item.on_click(cx.listener(|view, _, window, cx| view.start_pick_preview(window, cx)))
            },
            |item| item.opacity(0.45).cursor_default(),
          ),
      )
      .child(
        button("copy-picks", if copied { "Copied" } else { "Copy" }, copied)
          .w(px(60.))
          .h(px(24.))
          .flex_none()
          .when(!copied, |item| item.bg(rgb(BORDER)))
          .tooltip(hint(tip))
          .when_else(
            self.picks_ready(),
            |item| item.on_click(cx.listener(|view, _, _, cx| view.copy_picks(cx))),
            |item| item.opacity(0.45).cursor_default(),
          ),
      )
  }
}
