//! Keyboard routing is separate from GPUI text focus and the active audio
//! track. Agent transport requests always address their explicit player.
use super::*;
use gpui::KeyDownEvent;

#[derive(Clone, Copy, Debug, Default, Deserialize, serde::Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(in crate::review) enum Pane {
  Source,
  #[default]
  Timeline,
}

impl Review {
  pub(in crate::review) fn select_pane(&mut self, pane: Pane, cx: &mut Context<Self>) {
    if self.assets.docked() && self.assets.focus != pane {
      self.assets.focus = pane;
      cx.notify();
    }
    if self.source_viewer_visible()
      && let Some(s) = &mut self.source_viewer
      && s.focus != pane
    {
      s.focus = pane;
      cx.notify();
    }
  }

  pub(in crate::review) fn source_has_keys(&self) -> bool {
    self.source_viewer_visible()
      && self
        .source_viewer
        .as_ref()
        .is_some_and(|s| s.focus == Pane::Source)
  }

  pub(in crate::review) fn select_timeline(&mut self, cx: &mut Context<Self>) {
    self.select_pane(Pane::Timeline, cx);
  }

  /// Use capture so dragging a child control that consumes mouse-down also
  /// assigns subsequent keyboard commands to the correct viewer.
  pub(in crate::review) fn timeline_input<T: InteractiveElement>(
    &self,
    element: T,
    cx: &Context<Self>,
  ) -> T {
    if self.dual_view() {
      element.capture_any_mouse_down(cx.listener(|v, _, _, cx| v.select_timeline(cx)))
    } else {
      element
    }
  }

  pub(super) fn copy_viewer_range(&mut self, cx: &mut Context<Self>) {
    if let Ok(reference) = self.source_viewer_reference()
      && let Some(s) = &mut self.source_viewer
    {
      s.copied.copy(reference.to_string(), cx);
    }
  }

  // Bindings for Space and Command-L are GPUI actions. Don't change the
  // lower-level timeline methods also used by mouse and socket commands.
  pub(in crate::review) fn play_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if self.assets.source_focused() {
      self.toggle_input_audio(window, cx);
    } else if self.source_has_keys() {
      self.clear_skim(cx);
      self.toggle_source_playback(window, cx);
    } else {
      self.toggle_playback(window, cx);
    }
  }

  pub(in crate::review) fn loop_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if self.assets.source_focused() {
      return;
    }
    if self.source_has_keys() {
      self.clear_skim(cx);
      let _ = self.source_viewer_action(Request::Loop {}, window, cx);
    } else {
      self.preview_range(Audition::Loop, window, cx);
    }
  }

  pub(in crate::review) fn dual_viewer_shortcut(
    &mut self,
    event: &KeyDownEvent,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> bool {
    let key = &event.keystroke;
    let m = &key.modifiers;
    if m.control || !self.source_viewer_visible() {
      return false;
    }
    if key.key == "d" && m.alt && !m.platform && !m.shift {
      if !event.is_held {
        self.match_from_source(MatchAction::Reverse, window, cx);
      }
      return true;
    }
    let Some(s) = &self.source_viewer else {
      return false;
    };
    if key.key == "q" && !m.platform && !m.shift && !m.alt {
      if !event.is_held && !self.source_viewer_dragging() && !self.tape.dragging() {
        let other = match s.focus {
          Pane::Source => Pane::Timeline,
          Pane::Timeline => Pane::Source,
        };
        self.select_pane(other, cx);
      }
      return true;
    }
    if s.focus != Pane::Source {
      return false;
    }
    if key.key == "x" && m.shift && !m.alt && !m.platform {
      if !event.is_held {
        self.match_from_source(MatchAction::Mark, window, cx);
      }
      return true;
    }
    if m.platform {
      if key.key != "c" || m.shift || m.alt {
        return false;
      }
      if !event.is_held {
        self.copy_viewer_range(cx);
      }
      return true;
    }
    use Request::*;
    let action = match (key.key.as_str(), m.shift, m.alt) {
      ("left", false, false) => StepBack {},
      ("right", false, false) => StepForward {},
      ("home", false, false) => Request::seek(s.snapshot.start_ms),
      ("end", false, false) => Request::seek(s.snapshot.end_ms),
      ("j", false, false) => Reverse {},
      ("k", false, false) => Pause {},
      ("l", false, false) => Forward {},
      ("i", false, false) => In {},
      ("o", false, false) => Out {},
      ("x", false, false) => MarkAll {},
      ("i", true, false) => GoIn {},
      ("o", true, false) => GoOut {},
      ("i", false, true) => ClearIn {},
      ("o", false, true) => ClearOut {},
      ("x", false, true) => Clear {},
      ("/", false, false) if s.range().is_some() => PlayRange {},
      ("/", false, _) => PlayAround {
        before_ms: None,
        after_ms: None,
      },
      // Do not remove or reorder a timeline shot from the source viewer.
      ("left" | "right", false, true) | ("delete" | "backspace", false, false) => return true,
      _ => return false,
    };
    // A source still loading or lacking a mark must never redirect the
    // keystroke to the timeline or create an edit error.
    if !event.is_held || matches!(action, StepBack {} | StepForward {}) {
      let _ = self.source_viewer_action(action, window, cx);
    }
    true
  }
}
