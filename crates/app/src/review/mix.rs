//! Listening choices are ephemeral. Scope them to a single sequence and
//! comparison side so equal placement IDs cannot leak across views.
use super::*;
use crate::model::Audition;
use review_core::{Id, Project, Sound};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Panel {
  Picture,
  History,
  Mixer,
}

#[derive(Default)]
pub struct MixSelection {
  sequence: Option<Id>,
  side: Audition,
  selected: Option<Id>,
  solo: Option<Id>,
  pub scroll: gpui::UniformListScrollHandle,
}

pub struct MixView<'a> {
  pub sequence: &'a Id,
  pub project: &'a Project,
  pub tracks: &'a [Sound],
  pub wave: &'a Waveform,
  pub side: Audition,
}

impl MixView<'_> {
  fn has(&self, id: &Id) -> bool {
    self.project.sound_position(self.sequence, id).is_some()
  }
  pub fn position(&self, id: &Id) -> Option<usize> {
    self.project.sound_position(self.sequence, id)
  }
  pub fn sound(&self, id: &Id) -> Option<&Sound> {
    self.tracks.get(self.position(id)?)
  }
}

impl Review {
  pub fn history_open(&self) -> bool {
    self.panel == Panel::History
  }

  /// Keep a selection parked while the reviewer follows a clip to its
  /// recording. The input gets the picture inspector, never a solo filter.
  pub fn active_panel(&self) -> Panel {
    if self.panel == Panel::Mixer && self.model.source.is_some() {
      return Panel::Picture;
    }
    self.panel
  }

  pub fn mixing(&self) -> bool {
    self.panel == Panel::Mixer && self.show_inspector && self.model.source.is_none()
  }

  pub fn mix_view(&self) -> Option<MixView<'_>> {
    let m = &self.model;
    if m.source.is_some() {
      return None;
    }
    let id = m.sequence.as_ref()?;
    let side = if m.time_compare() {
      self.audition
    } else {
      Audition::B
    };
    let (project, wave) = if side == Audition::A {
      (&m.reference.as_ref()?.project, &self.reference_wave)
    } else {
      (&m.project, &self.waveform)
    };
    let sequence = project.sequence(id).ok()?;
    Some(MixView {
      sequence: id,
      project,
      tracks: &sequence.audio,
      wave,
      side,
    })
  }

  pub fn selected_sound(&self) -> Option<&Id> {
    self
      .mixing()
      .then_some(self.sound.selected.as_ref())
      .flatten()
  }

  pub fn solo_sound(&self) -> Option<&Id> {
    let id = self.sound.solo.as_ref()?;
    let view = self.mix_view()?;
    (self.mixing()
      && self.sound.sequence.as_ref() == Some(view.sequence)
      && self.sound.side == view.side
      && view.has(id))
    .then_some(id)
  }

  pub(super) fn open_mix(&mut self, open: bool, placement: Option<Id>) -> Result<()> {
    if open {
      let view = self
        .mix_view()
        .context("Return to a sequence to inspect its mix")?;
      if let Some(key) = &placement {
        ensure!(view.has(key), "Unknown sound placement '{key}'");
      }
      self.show_inspector = true;
      self.panel = Panel::Mixer;
      self.sync_sounds();
      if let Some(id) = placement {
        self.sound.selected = Some(id);
      }
      if let Some(i) = self
        .selected_sound()
        .and_then(|id| self.mix_view()?.position(id))
      {
        self
          .sound
          .scroll
          .scroll_to_item(i, gpui::ScrollStrategy::Nearest);
      }
    } else if self.panel == Panel::Mixer {
      self.panel = Panel::Picture;
    }
    Ok(())
  }

  pub(super) fn change_solo(&mut self, placement: Option<Id>) -> Result<()> {
    if let Some(id) = &placement {
      self.open_mix(true, Some(id.clone()))?;
    }
    self.sound.solo = placement;
    Ok(())
  }

  /// Return whether the actual playback filter changed.
  pub(super) fn sync_sounds(&mut self) -> bool {
    if self.panel == Panel::Mixer
      && self.model.source.is_some()
      && self.sound.sequence == self.model.sequence
    {
      self.sound.solo = None;
      return self.transport.solo.is_some();
    }
    if !self.mixing() && self.sound.sequence.is_none() {
      return self.transport.solo.is_some();
    }
    let next = if let Some(view) = self.mix_view().filter(|_| self.mixing()) {
      let same =
        self.sound.sequence.as_ref() == Some(view.sequence) && self.sound.side == view.side;
      let keep = |id: &Option<Id>| id.as_ref().filter(|id| same && view.has(id)).cloned();
      if same
        && self.sound.selected.as_ref().is_none_or(|id| view.has(id))
        && self.sound.solo.as_ref().is_none_or(|id| view.has(id))
        && (self.sound.selected.is_some() || view.tracks.is_empty())
      {
        return self.transport.solo.as_ref() != self.sound.solo.as_ref();
      }
      let selected = keep(&self.sound.selected).or_else(|| {
        let at = self.model.at;
        let first = view
          .project
          .sound_index(view.sequence)
          .ok()?
          .at(at)
          .into_iter()
          .next()
          .unwrap_or_default();
        view.tracks.get(first).map(|s| s.id.clone())
      });
      MixSelection {
        sequence: Some(view.sequence.clone()),
        side: view.side,
        selected,
        scroll: if same {
          self.sound.scroll.clone()
        } else {
          Default::default()
        },
        solo: keep(&self.sound.solo),
      }
    } else {
      MixSelection::default()
    };
    self.sound = next;
    self.transport.solo.as_ref() != self.solo_sound()
  }

  pub(super) fn mix_status(&self) -> Value {
    let t = &self.transport;
    let mut data = json!({
      "open":self.mixing(),"selection":self.selected_sound(),"solo":self.solo_sound(),
      "before_clamp":t.levels,"levels":t.levels.map(|x|x.min(1.))
    });
    if let Some(view) = self.mix_view() {
      data["side"] = json!(view.side);
      data["peak"] = json!(view.wave.peak);
      data["tracks"] = json!(view.tracks.len());
      data["lanes"] = json!(view.wave.lanes.rows.len());
      data["analyzed"] = json!(view.wave.tracks.len());
      if self.mixing() {
        data["active"] = json!(view.project.audio(view.sequence, self.model.at).ok());
        if let Some(id) = self.selected_sound().and_then(|i| view.wave.tracks.get(i)) {
          data["selected_peak"] = json!(id.peak);
        }
      }
    }
    data
  }
}
