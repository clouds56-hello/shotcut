//! A discussion follows a placement, even when its absolute time moves.
//! The original sequence time stays addressable in the captured state.
use super::{Occurrence, Trace};
use crate::{Cut, Error, Id, Project, Time, invalid};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShotSide {
  Single,
  Incoming,
  Outgoing,
}

/// The layer IDs from the outside in, excluding the selected layer.
/// An omitted path asks for an unambiguous occurrence at the chosen time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewLayer {
  pub scene: Id,
  pub layer: Id,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub via: Option<Vec<Id>>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub post: Option<Id>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PointRequest {
  pub sequence: Id,
  pub at: Time,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub placement: Option<Id>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub layer: Option<ReviewLayer>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewPoint {
  pub sequence: Id,
  pub at: Time,
  pub placement: Id,
  pub shot: Id,
  pub local: Time,
  pub side: ShotSide,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub layer: Option<ReviewLayer>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub scene_at: Option<Time>,
}

impl ReviewPoint {
  pub fn request(&self) -> PointRequest {
    PointRequest {
      sequence: self.sequence.clone(),
      at: self.at,
      placement: Some(self.placement.clone()),
      layer: self.layer.clone(),
    }
  }

  /// Follow a placement-local moment. Never substitute another use of
  /// the same shot, a replacement shot or a nearby surviving frame.
  pub fn locate(&self, project: &Project) -> Result<Self, Error> {
    let cut = project.placement(&self.sequence, &self.placement)?;
    if self.shot != cut.shot {
      return Err(invalid(
        &self.sequence,
        "the placement now uses another shot",
      ));
    }
    if self.local >= cut.span.duration {
      return Err(invalid(&self.shot, "the shot ends before this picture"));
    }
    project.review_point(&PointRequest {
      at: cut.span.start.sample_plus(self.local)?,
      ..self.request()
    })
  }
}

impl Project {
  /// Resolve against the edit itself, independent of monitor visibility.
  /// A transition defaults to its incoming shot.
  pub fn review_point(&self, target: &PointRequest) -> Result<ReviewPoint, Error> {
    let id = &target.sequence;
    let at = target.at;
    let incoming = self.cut_at(id, at)?;
    let cut = match &target.placement {
      Some(p) => self.placement(id, p)?,
      None => incoming,
    };
    let side = match incoming.transition_at(at) {
      Some((fade, _)) if fade.from == cut.placement => ShotSide::Outgoing,
      Some(_) if incoming.placement == cut.placement => ShotSide::Incoming,
      None if incoming.placement == cut.placement => ShotSide::Single,
      _ => return Err(invalid(id, "placement does not cover this picture")),
    };
    let local = cut
      .span
      .local(at)?
      .ok_or_else(|| invalid(id, "time outside the placement"))?;
    let (layer, scene_at) = if let Some(part) = &target.layer {
      let (resolved, time) = self.review_layer(id, cut, at, part)?;
      (Some(resolved), Some(time))
    } else {
      (None, None)
    };
    Ok(ReviewPoint {
      sequence: id.clone(),
      placement: cut.placement.clone(),
      shot: cut.shot.clone(),
      at,
      local,
      side,
      layer,
      scene_at,
    })
  }

  fn review_layer(
    &self,
    sequence: &Id,
    cut: &Cut,
    at: Time,
    part: &ReviewLayer,
  ) -> Result<(ReviewLayer, Time), Error> {
    let scene = &part.scene;
    let layer = self
      .get(scene)?
      .object
      .stage()
      .and_then(|s| s.layers.iter().find(|l| l.id == part.layer))
      .ok_or_else(|| invalid(scene, format!("unknown scene layer '{}'", part.layer)))?;
    let mut found = None;
    let mut consider = |item: &Occurrence| -> Result<(), Error> {
      let Some(time) = item.input_time(at)? else {
        return Ok(());
      };
      if layer.span.local(time)?.is_none() {
        return Ok(());
      }
      if found.is_some() {
        return Err(invalid(
          scene,
          "layer appears more than once here, select its path",
        ));
      }
      found = Some((
        ReviewLayer {
          via: Some(item.layers.clone()),
          post: item.post.clone(),
          ..part.clone()
        },
        time,
      ));
      Ok(())
    };
    let mut checked = Ok(());
    // Only walk the selected shot. A shared scene can have thousands
    // of other appearances in a long project.
    let mut trace = Trace {
      project: self,
      origin: scene,
      remaining: 65_536,
      visit: &mut |id, item| {
        if at < item.span.start
          || item.span.end().is_ok_and(|end| at >= end)
          || part
            .via
            .as_ref()
            .is_some_and(|path| !path.starts_with(&item.layers))
        {
          return false;
        }
        if id == scene {
          if checked.is_ok()
            && part.via.as_ref().is_none_or(|path| path == &item.layers)
            && (part.via.is_none() && part.post.is_none() || part.post == item.post)
          {
            checked = consider(item);
          }
          return false;
        }
        true
      },
    };
    trace.record(&cut.shot, Occurrence::placed(sequence, cut))?;
    checked?;
    found.ok_or_else(|| {
      invalid(
        scene,
        "layer is absent at this picture in the selected shot",
      )
    })
  }
}
