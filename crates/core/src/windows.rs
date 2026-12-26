//! Map a selected clip or shot to its camera-original intervals. This
//! deliberately walks production clocks, independent of the playhead,
//! output frame rate, preview visibility and the state of other edits.
use crate::{
  Error, Id, Layer, MediaKind, Object, Project, SourceType, Span, Time, TimeMap, invalid,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Most source intervals are half-open. A speed curve that ends by
/// holding a frame also reaches the right limit. A fully held interval
/// can be a single instant.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SampleWindow {
  pub start: Time,
  pub end: Time,
  pub includes_end: bool,
}

impl SampleWindow {
  pub fn contains(self, at: Time) -> bool {
    self.start <= at && (at < self.end || self.includes_end && at == self.end)
  }

  pub fn covers(self, other: Self) -> bool {
    self.start <= other.start
      && (other.end < self.end
        || other.end == self.end && (self.includes_end || !other.includes_end))
  }

  fn local(self, span: Span) -> Result<Option<Self>, Error> {
    let start = self.start.max(span.start);
    let until = span.end()?;
    let end = self.end.min(until);
    let includes_end = self.includes_end && self.end < until;
    if start > end || start == end && !includes_end {
      return Ok(None);
    }
    Ok(Some(Self {
      start: start.sample_since(span.start)?,
      end: end.sample_since(span.start)?,
      includes_end,
    }))
  }

  fn map(self, offset: Time, clock: &TimeMap) -> Result<Self, Error> {
    let start = clock.with_offset(self.start, offset)?.input;
    let end = clock.with_offset(self.end, offset)?.input;
    // Inspect the interval on the left of an exact key. The speed at
    // the key itself may describe the next interval instead.
    let keys = &clock.0;
    let i = keys.partition_point(|k| k.at < self.end);
    let held = i > 0 && i < keys.len() && keys[i - 1].input == keys[i].input;
    Ok(Self {
      start,
      end,
      includes_end: self.includes_end || held || start == end,
    })
  }

  /// Coalesce adjacent trims without filling gaps between selections.
  pub fn merge(windows: &mut Vec<Self>) {
    windows.sort_unstable();
    windows.dedup_by(|next, previous| {
      if next.start > previous.end {
        return false;
      }
      if next.end > previous.end {
        previous.end = next.end;
        previous.includes_end = next.includes_end;
      } else if next.end == previous.end {
        previous.includes_end |= next.includes_end;
      }
      true
    });
  }
}

/// One route to a selected input. The placement span is in sequence
/// time. The window is on the input clock and is absent for stills.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct InputOccurrence {
  #[serde(flatten)]
  pub route: crate::Occurrence,
  pub input_window: Option<SampleWindow>,
  /// For still drawings with opacity animation or a permanently transparent ancestor.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub opacity: Option<crate::UseOpacity>,
}

impl crate::Occurrence {
  fn input_window(&self) -> Result<SampleWindow, Error> {
    if self.clocks.is_empty() {
      return Ok(SampleWindow {
        start: self.offset,
        end: self.offset.sample_plus(self.span.duration)?,
        includes_end: false,
      });
    }
    let mut window = SampleWindow {
      start: self.span.start,
      end: self.span.end()?,
      includes_end: false,
    };
    for step in &self.clocks {
      window.start = window.start.sample_since(step.start)?;
      window.end = window.end.sample_since(step.start)?;
      window = window.map(step.offset, &step.time_map)?;
    }
    Ok(window)
  }
}

impl Project {
  /// Keep separate windows even when one selection is used repeatedly.
  /// Callers can merge them for drawing after choosing the desired routes.
  pub fn input_occurrences(&self, id: &Id) -> Result<Vec<InputOccurrence>, Error> {
    let extent = self.duration(id)?.map(|duration| Span {
      start: Time::ZERO,
      duration,
    });
    let mut budget = 262_144;
    self
      .occurrences(id)?
      .into_iter()
      .map(|route| {
        // Animation drivers may keep their last pose past the end of
        // the asset. Only instants on the input rail are seekable.
        let input_window = match extent {
          Some(span) => route.input_window()?.local(span)?,
          None => None,
        };
        let opacity = if extent.is_none() {
          self.still_opacity(&route, &mut budget)?
        } else {
          None
        };
        Ok(InputOccurrence {
          route,
          input_window,
          opacity,
        })
      })
      .collect()
  }
}

struct Walk<'a, F> {
  project: &'a Project,
  remaining: usize,
  expanded: BTreeSet<(Id, SampleWindow)>,
  visit: F,
}

impl Project {
  /// Resolve intervals for local preparation, including virtual clips
  /// and moving video textures. An untrimmed recording or whole
  /// sequence is not a selection.
  pub fn video_windows(&self, selection: &Id) -> Result<BTreeMap<Id, Vec<SampleWindow>>, Error> {
    let mut inputs = BTreeMap::<Id, Vec<SampleWindow>>::new();
    self.walk_inputs(selection, |id, object, window| {
      if let Object::Media(m) = object
        && matches!(m.media, MediaKind::Video { .. })
      {
        inputs.entry(id.clone()).or_default().push(window);
      }
    })?;
    for windows in inputs.values_mut() {
      SampleWindow::merge(windows);
    }
    Ok(inputs)
  }

  /// Distinct picture inputs anywhere in the selected time range. A video
  /// held on one frame still depends on the original recording.
  pub fn picture_inputs(&self, selection: &Id) -> Result<BTreeMap<Id, SourceType>, Error> {
    let mut inputs = BTreeMap::new();
    self.walk_inputs(selection, |id, object, _| {
      if matches!(
        object,
        Object::Media(_) | Object::Geometry(_) | Object::Title(_)
      ) {
        inputs
          .entry(id.clone())
          .or_insert_with(|| SourceType::of(object));
      }
    })?;
    Ok(inputs)
  }

  fn walk_inputs(
    &self,
    selection: &Id,
    visit: impl FnMut(&Id, &Object, SampleWindow),
  ) -> Result<(), Error> {
    let end = match &self.get(selection)?.object {
      Object::Clip(c) => c.span.duration,
      Object::Shot(s) => s.duration,
      _ => return Err(invalid(selection, "select a clip or shot")),
    };
    let mut walk = Walk {
      project: self,
      remaining: 65_536,
      expanded: BTreeSet::new(),
      visit,
    };
    walk.trace(
      selection,
      SampleWindow {
        start: Time::ZERO,
        end,
        includes_end: false,
      },
    )
  }
}

impl<F: FnMut(&Id, &Object, SampleWindow)> Walk<'_, F> {
  fn layer(&mut self, layer: &Layer, window: SampleWindow) -> Result<(), Error> {
    if layer.visible
      && let Some(local) = window.local(layer.span)?
    {
      let input = local.map(layer.offset, &layer.time_map)?;
      if let Some(texture) = layer.material.as_ref().and_then(|m| m.texture.as_ref()) {
        self.trace(texture, input)?;
      }
      self.trace(&layer.source, input)?;
    }
    Ok(())
  }

  fn trace(&mut self, id: &Id, window: SampleWindow) -> Result<(), Error> {
    self.remaining = self
      .remaining
      .checked_sub(1)
      .ok_or_else(|| invalid(id, "too many inputs in this selection"))?;
    let object = &self.project.get(id)?.object;
    // Both clients collect unions. Repeating a whole subtree at the same
    // source time adds nothing, but a second trim may reach new layers.
    if object.stage().is_some() && !self.expanded.insert((id.clone(), window)) {
      return Ok(());
    }
    match object {
      Object::Clip(c) => self.trace(&c.source, window.map(c.span.start, &TimeMap::default())?)?,
      Object::Shot(shot) => {
        // Screen overlays use the shot clock before the camera retime.
        for layer in shot.post.iter().filter_map(crate::Effect::overlay) {
          self.layer(layer, window)?;
        }
        self.trace(&shot.source, window.map(shot.offset, &shot.time_map)?)?;
      }
      Object::Scene2D(scene) | Object::Scene3D(crate::Scene3D { stage: scene, .. }) => {
        for layer in &scene.layers {
          self.layer(layer, window)?;
        }
      }
      input => (self.visit)(id, input, window),
    }
    Ok(())
  }
}
