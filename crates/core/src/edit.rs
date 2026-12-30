use crate::{Camera, Effect, Entry, Error, Id, Object, Project, Transform, invalid};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, strum::VariantNames)]
#[strum(serialize_all = "snake_case")]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Edit {
  Create {
    id: Id,
    name: String,
    object: Object,
  },
  Replace {
    id: Id,
    object: Object,
  },
  Rename {
    id: Id,
    name: String,
  },
  Remove {
    id: Id,
  },
  SetMorphControl {
    id: Id,
    morph: Id,
    #[serde(deserialize_with = "Option::deserialize")]
    range: Option<crate::ControlRange>,
  },
  SetLayerControl {
    id: Id,
    layer: Id,
    scene: Id,
    control: Id,
    #[serde(deserialize_with = "Option::deserialize")]
    value: Option<crate::Scalar>,
  },
  SetMorphStrength {
    id: Id,
    morph: Id,
    strength: f64,
  },
  SetRig {
    id: Id,
    rig: crate::Rig,
  },
  SetTimeMap {
    id: Id,
    #[serde(default)]
    layer: Option<Id>,
    time_map: crate::TimeMap,
  },
  SetMotion {
    id: Id,
    #[serde(default)]
    layer: Option<Id>,
    motion: Option<crate::Motion>,
  },
  SetLens {
    id: Id,
    lens: Option<crate::Lens>,
    #[serde(default)]
    target: Option<crate::Anchor>,
  },
  SetTracking {
    id: Id,
    tracking: Option<crate::Tracking>,
  },
  SetText {
    id: Id,
    text: String,
  },
  SetMaterial {
    id: Id,
    layer: Id,
    material: Option<crate::Material>,
  },
  SetLighting {
    id: Id,
    lighting: crate::Lighting,
  },
  SetClipQuality {
    id: Id,
    #[serde(deserialize_with = "Option::deserialize")]
    image_quality: Option<u8>,
  },
  SetClipNotes {
    id: Id,
    description: String,
    moments: Vec<crate::Moment>,
  },
  SetSuggestedCamera {
    id: Id,
    #[serde(deserialize_with = "Option::deserialize")]
    suggestion: Option<crate::CameraSuggestion>,
  },
  ApplySuggestedCamera {
    id: Id,
    clip: Id,
    #[serde(default)]
    replace: bool,
  },
  SetPanoramaReadout {
    id: Id,
    #[serde(deserialize_with = "Option::deserialize")]
    readout: Option<crate::PanoramaReadout>,
  },
  SetPanoramaTracking {
    id: Id,
    #[serde(deserialize_with = "Option::deserialize")]
    tracking: Option<crate::PanoramaTracking>,
  },
  SetPanoramaCalibration {
    id: Id,
    #[serde(deserialize_with = "Option::deserialize")]
    water: Option<crate::WaterCalibration>,
  },
  SetPanoramaCorrection {
    id: Id,
    correction: crate::PanoramaCorrection,
  },
  SetCamera {
    id: Id,
    camera: Camera,
  },
  SetGrade {
    id: Id,
    pass: Id,
    grade: Box<crate::Grade>,
  },
  SetGradeValue {
    id: Id,
    pass: Id,
    property: crate::GradeProperty,
    value: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    at: Option<crate::Time>,
  },
  InsertPost {
    id: Id,
    index: usize,
    effect: Box<Effect>,
  },
  RemovePost {
    id: Id,
    index: usize,
  },
  MovePost {
    id: Id,
    from: usize,
    to: usize,
  },
  SetPost {
    id: Id,
    post: Vec<Effect>,
  },
  SetTransform {
    id: Id,
    layer: Id,
    transform: Transform,
  },
  SetLayerName {
    id: Id,
    layer: Id,
    name: Option<String>,
  },
  SetBlend {
    id: Id,
    layer: Id,
    blend: crate::BlendMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    blend_space: Option<crate::BlendSpace>,
  },
  SetOpacity {
    id: Id,
    layer: Id,
    opacity: f64,
  },
  SetMesh {
    id: Id,
    layer: Id,
    #[serde(deserialize_with = "Option::deserialize")]
    mesh: Option<crate::Mesh>,
  },
  SetVisibility {
    id: Id,
    layer: Id,
    visible: bool,
  },
  SetTransition {
    id: Id,
    placement: Id,
    transition: Option<crate::Transition>,
  },
  SetMix {
    id: Id,
    placement: Id,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    gain: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    balance: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    low_cut_hz: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    envelope: Option<crate::Envelope>,
  },
  SetSoundInput {
    id: Id,
    placement: Id,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source: Option<Id>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    span: Option<crate::Span>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    offset: Option<crate::Time>,
  },
  SetAudio {
    id: Id,
    audio: Vec<crate::Sound>,
  },
  Reorder {
    id: Id,
    order: Vec<Id>,
  },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
  pub id: Id,
  pub before: Option<Entry>,
  pub after: Option<Entry>,
}

impl Object {
  /// Reuse the same check for an in-memory edit and an overlay applied to
  /// an earlier revision, even if an intervening edit removed the object.
  pub fn check_replacement(&self, id: &Id, replacement: &Object) -> Result<(), Error> {
    if std::mem::discriminant(self) != std::mem::discriminant(replacement) {
      return Err(invalid(id, "replacement must preserve the object kind"));
    }
    Ok(())
  }
}

impl Project {
  pub fn get(&self, id: &Id) -> Result<&Entry, Error> {
    self
      .objects
      .get(id)
      .map(Arc::as_ref)
      .ok_or_else(|| Error::Missing(id.clone()))
  }

  pub fn entries(&self) -> impl Iterator<Item = (&Id, &Entry)> {
    self.objects.iter().map(|(id, e)| (id, e.as_ref()))
  }

  /// The final graph is validated once, so forward references and coordinated
  /// replacement of several dependencies are possible in a single operation.
  pub fn edit(&self, edits: &[Edit]) -> Result<Self, Error> {
    self.transaction(edits, true)
  }

  /// Restoring a snapshot must not expand an older implicit lens with
  /// today's defaults. Restore operations already contain recorded values.
  pub fn replay(&self, edits: &[Edit]) -> Result<Self, Error> {
    self.transaction(edits, false)
  }

  fn transaction(&self, edits: &[Edit], authoring: bool) -> Result<Self, Error> {
    if edits.is_empty() {
      return Err(Error::Empty);
    }
    let mut next = self.clone();
    for edit in edits {
      if let Edit::Create { id, .. } = edit
        && self.objects.contains_key(id)
      {
        return Err(invalid(id, "use replace to preserve an existing identity"));
      }
      next.apply(edit)?;
    }
    if authoring {
      // Resolve the input after the whole batch, including forward
      // references and trims. Unrelated edits leave old shots alone.
      for edit in edits {
        if let Edit::Create {
          id,
          object: Object::Shot(_),
          ..
        }
        | Edit::Replace {
          id,
          object: Object::Shot(_),
        }
        | Edit::SetCamera { id, .. } = edit
          && let Ok(shot) = next.shot(id)
          && let Some(media) = next.panorama_media(&shot.source)
        {
          let camera = shot
            .camera
            .for_panorama(media.water_calibration().is_some());
          if camera != shot.camera
            && let Object::Shot(s) = &mut next.mutable(id)?.object
          {
            s.camera = camera;
          }
        }
      }
    }
    if self == &next {
      return Err(Error::Unchanged);
    }
    next.validate()?;
    Ok(next)
  }

  pub fn diff(&self, other: &Self) -> Vec<Change> {
    self
      .objects
      .keys()
      .chain(other.objects.keys())
      .collect::<BTreeSet<_>>()
      .into_iter()
      .filter_map(|id| {
        let before = self.objects.get(id).map(Arc::as_ref);
        let after = other.objects.get(id).map(Arc::as_ref);
        (before != after).then(|| Change {
          id: id.clone(),
          before: before.cloned(),
          after: after.cloned(),
        })
      })
      .collect()
  }

  /// Generate a normal, validated edit for each difference. The same path
  /// handles selective restores, undo and replay from a stored base revision.
  pub fn restore(&self, id: &Id, target: Option<&Entry>) -> Vec<Edit> {
    let id = id.clone();
    match (self.objects.get(&id), target) {
      (Some(_), None) => vec![Edit::Remove { id }],
      (None, Some(e)) => vec![Edit::Create {
        id,
        name: e.name.clone(),
        object: e.object.clone(),
      }],
      (Some(old), Some(e)) => {
        let mut edits = Vec::new();
        if old.name != e.name {
          edits.push(Edit::Rename {
            id: id.clone(),
            name: e.name.clone(),
          })
        }
        if old.object != e.object {
          edits.push(Edit::Replace {
            id,
            object: e.object.clone(),
          })
        }
        edits
      }
      (None, None) => vec![],
    }
  }

  fn sound_mut(&mut self, id: &Id, placement: &Id) -> Result<&mut crate::Sound, Error> {
    let Object::Sequence(seq) = &mut self.mutable(id)?.object else {
      return Err(invalid(id, "expected a sequence"));
    };
    seq
      .audio
      .iter_mut()
      .find(|s| &s.id == placement)
      .ok_or_else(|| invalid(id, format!("unknown sound placement '{placement}'")))
  }

  fn post_mut(&mut self, id: &Id) -> Result<&mut Vec<Effect>, Error> {
    match &mut self.mutable(id)?.object {
      Object::Shot(shot) => Ok(&mut shot.post),
      Object::Sequence(s) => Ok(&mut s.post),
      _ => Err(invalid(id, "post-processing requires a shot or sequence")),
    }
  }

  fn grade_mut(&mut self, owner: &Id, pass: &Id) -> Result<&mut crate::Grade, Error> {
    self
      .post_mut(owner)?
      .iter_mut()
      .find_map(|effect| match effect {
        Effect::Grade { id, grade } if id == pass => Some(grade.as_mut()),
        _ => None,
      })
      .ok_or_else(|| invalid(owner, format!("unknown grade '{pass}'")))
  }

  fn mutable(&mut self, id: &Id) -> Result<&mut Entry, Error> {
    self
      .objects
      .get_mut(id)
      .map(Arc::make_mut)
      .ok_or_else(|| Error::Missing(id.clone()))
  }

  fn apply(&mut self, edit: &Edit) -> Result<(), Error> {
    match edit {
      Edit::Create { id, name, object } => {
        if self.objects.contains_key(id) {
          return Err(invalid(id, "ID already exists"));
        }
        self.objects.insert(
          id.clone(),
          Arc::new(Entry {
            name: name.clone(),
            object: object.clone(),
          }),
        );
      }
      Edit::Replace { id, object } => {
        let dst = &mut self.mutable(id)?.object;
        dst.check_replacement(id, object)?;
        dst.clone_from(object);
      }
      Edit::Rename { id, name } => self.mutable(id)?.name.clone_from(name),
      Edit::Remove { id } => {
        self
          .objects
          .remove(id)
          .ok_or_else(|| Error::Missing(id.clone()))?;
      }
      Edit::SetMorphStrength { id, morph, .. } | Edit::SetMorphControl { id, morph, .. } => {
        let Some(scene) = self.mutable(id)?.object.stage_mut() else {
          return Err(invalid(id, "a morph requires a scene"));
        };
        let control = scene
          .rig
          .morphs
          .iter_mut()
          .find(|m| m.id == *morph)
          .ok_or_else(|| invalid(id, format!("unknown morph '{morph}'")))?;
        match edit {
          Edit::SetMorphStrength { strength, .. } => control.strength = *strength,
          Edit::SetMorphControl { range, .. } => control.control = *range,
          _ => unreachable!(),
        }
      }
      Edit::SetRig { id, rig } => {
        let Some(scene) = self.mutable(id)?.object.stage_mut() else {
          return Err(invalid(id, "a rig requires a scene"));
        };
        scene.rig.clone_from(rig);
      }
      Edit::SetLens { id, lens, target } => {
        let Object::Shot(s) = &mut self.mutable(id)?.object else {
          return Err(invalid(id, "a lens belongs to a shot"));
        };
        s.camera.lens = *lens;
        s.focus_target.clone_from(target);
      }
      Edit::SetTracking { id, tracking } => {
        let Object::Shot(shot) = &mut self.mutable(id)?.object else {
          return Err(invalid(id, "tracking requires a shot"));
        };
        shot.tracking.clone_from(tracking);
      }
      Edit::SetTimeMap {
        id,
        layer,
        time_map,
      } => {
        let object = &mut self.mutable(id)?.object;
        if let Some(layer) = layer {
          let target = object
            .layer_mut(layer)
            .ok_or_else(|| invalid(id, format!("unknown layer '{layer}'")))?;
          target.time_map.clone_from(time_map);
        } else if let Object::Shot(shot) = object {
          shot.time_map.clone_from(time_map);
        } else {
          return Err(invalid(id, "specify a shot or layer to retime"));
        }
      }
      Edit::SetMotion { id, layer, motion } => {
        let object = &mut self.mutable(id)?.object;
        if let Some(layer) = layer {
          let target = object
            .layer_mut(layer)
            .ok_or_else(|| invalid(id, format!("unknown layer '{layer}'")))?;
          target.motion.clone_from(motion);
        } else if let Object::Shot(shot) = object {
          shot.motion.clone_from(motion);
        } else {
          return Err(invalid(id, "specify a layer or a shot camera"));
        }
      }
      Edit::SetText { id, text } => {
        let Object::Title(title) = &mut self.mutable(id)?.object else {
          return Err(invalid(id, "expected a title"));
        };
        title.text.clone_from(text);
      }
      Edit::SetMaterial {
        id,
        layer,
        material,
      } => {
        let target = self
          .mutable(id)?
          .object
          .layer_mut(layer)
          .ok_or_else(|| invalid(id, format!("unknown layer '{layer}'")))?;
        target.material.clone_from(material);
      }
      Edit::SetLighting { id, lighting } => {
        let Object::Scene3D(scene) = &mut self.mutable(id)?.object else {
          return Err(invalid(id, "lighting requires a 3D scene"));
        };
        scene.lighting.clone_from(lighting);
      }
      Edit::SetClipQuality { id, image_quality } => {
        let Object::Clip(clip) = &mut self.mutable(id)?.object else {
          return Err(invalid(id, "expected a clip"));
        };
        clip.image_quality = *image_quality;
      }
      Edit::SetClipNotes {
        id,
        description,
        moments,
      } => {
        let Object::Clip(clip) = &mut self.mutable(id)?.object else {
          return Err(invalid(id, "expected a clip"));
        };
        clip.description.clone_from(description);
        clip.moments.clone_from(moments);
      }
      Edit::SetSuggestedCamera { id, suggestion } => {
        let Object::Clip(clip) = &mut self.mutable(id)?.object else {
          return Err(invalid(id, "a suggested camera belongs to a clip"));
        };
        clip.suggested_camera.clone_from(suggestion);
      }
      Edit::ApplySuggestedCamera { id, clip, replace } => {
        let motion = self.copy_camera(id, clip, *replace)?;
        let Object::Shot(shot) = &mut self.mutable(id)?.object else {
          return Err(invalid(id, "expected a shot"));
        };
        shot.motion = Some(motion);
      }
      Edit::SetPanoramaReadout { id, readout } => {
        let Object::Media(crate::Media {
          media: crate::MediaKind::Panorama {
            readout: current, ..
          },
          ..
        }) = &mut self.mutable(id)?.object
        else {
          return Err(invalid(
            id,
            "sensor readout belongs to a panorama recording",
          ));
        };
        *current = *readout;
      }
      Edit::SetPanoramaTracking { id, tracking } => {
        let Object::Media(crate::Media {
          media: crate::MediaKind::Panorama {
            tracking: current, ..
          },
          ..
        }) = &mut self.mutable(id)?.object
        else {
          return Err(invalid(
            id,
            "panorama tracking belongs to the original recording",
          ));
        };
        current.clone_from(tracking);
      }
      Edit::SetPanoramaCalibration { id, water } => {
        let Object::Media(crate::Media {
          media: crate::MediaKind::Panorama { water: current, .. },
          ..
        }) = &mut self.mutable(id)?.object
        else {
          return Err(invalid(
            id,
            "an underwater calibration belongs to a panorama recording",
          ));
        };
        *current = *water;
      }
      Edit::SetPanoramaCorrection { id, correction } => {
        let shot = self.shot(id)?;
        let media = self
          .panorama_media(&shot.source)
          .ok_or_else(|| invalid(id, "correction needs a panorama shot"))?;
        let camera = shot
          .camera
          .for_panorama(media.water_calibration().is_some())
          .with_correction(*correction);
        if let Object::Shot(s) = &mut self.mutable(id)?.object {
          s.camera = camera;
        }
      }
      Edit::SetCamera { id, camera } => {
        let Object::Shot(shot) = &mut self.mutable(id)?.object else {
          return Err(invalid(id, "expected a shot"));
        };
        shot.camera = *camera;
      }
      Edit::SetPost { id, post } => self.post_mut(id)?.clone_from(post),
      Edit::InsertPost { id, index, effect } => {
        let post = self.post_mut(id)?;
        if *index > post.len() {
          return Err(invalid(id, "post insertion index past the end"));
        }
        post.insert(*index, (**effect).clone());
      }
      Edit::RemovePost { id, index } => {
        let post = self.post_mut(id)?;
        if *index >= post.len() {
          return Err(invalid(id, "unknown post index"));
        }
        post.remove(*index);
      }
      Edit::MovePost { id, from, to } => {
        let post = self.post_mut(id)?;
        if (*from).max(*to) >= post.len() {
          return Err(invalid(id, "unknown post index"));
        }
        let pass = post.remove(*from);
        post.insert(*to, pass);
      }
      Edit::SetGrade { id, pass, grade } => {
        self.grade_mut(id, pass)?.clone_from(grade);
      }
      Edit::SetGradeValue {
        id,
        pass,
        property,
        value,
        at,
      } => {
        self
          .grade_mut(id, pass)?
          .adjust(id, *property, *value, *at)?;
      }
      Edit::SetTransform { id, layer, .. }
      | Edit::SetLayerControl { id, layer, .. }
      | Edit::SetLayerName { id, layer, .. }
      | Edit::SetBlend { id, layer, .. }
      | Edit::SetOpacity { id, layer, .. }
      | Edit::SetMesh { id, layer, .. }
      | Edit::SetVisibility { id, layer, .. } => {
        let item = self
          .mutable(id)?
          .object
          .layer_mut(layer)
          .ok_or_else(|| invalid(id, format!("unknown layer '{layer}'")))?;
        match edit {
          Edit::SetTransform { transform, .. } => item.transform = *transform,
          Edit::SetLayerControl {
            scene,
            control,
            value,
            ..
          } => {
            item.set_control(id, scene, control, value.as_ref())?;
          }
          Edit::SetLayerName { name, .. } => item.name.clone_from(name),
          Edit::SetBlend {
            blend, blend_space, ..
          } => {
            item.blend = *blend;
            if let Some(space) = blend_space {
              item.blend_space = *space;
            }
          }
          Edit::SetOpacity { opacity, .. } => item.opacity = *opacity,
          Edit::SetMesh { mesh, .. } => item.mesh.clone_from(mesh),
          Edit::SetVisibility { visible, .. } => item.visible = *visible,
          _ => unreachable!(),
        }
      }
      Edit::SetTransition {
        id,
        placement,
        transition,
      } => {
        let Object::Sequence(seq) = &mut self.mutable(id)?.object else {
          return Err(invalid(id, "expected a sequence"));
        };
        let p = seq
          .shots
          .iter_mut()
          .find(|p| p.id == *placement)
          .ok_or_else(|| invalid(id, format!("unknown placement '{placement}'")))?;
        p.transition.clone_from(transition);
      }
      Edit::SetMix {
        id,
        placement,
        gain,
        balance,
        low_cut_hz,
        envelope,
      } => {
        let sound = self.sound_mut(id, placement)?;
        if gain.is_none() && balance.is_none() && low_cut_hz.is_none() && envelope.is_none() {
          return Err(invalid(
            id,
            "set_mix requires gain, balance, low_cut_hz or envelope",
          ));
        }
        if let Some(gain) = gain {
          sound.gain = *gain;
        }
        if let Some(balance) = balance {
          sound.balance = *balance;
        }
        if let Some(hz) = low_cut_hz {
          sound.low_cut_hz = *hz;
        }
        if let Some(curve) = envelope {
          sound.envelope.clone_from(curve);
        }
      }
      Edit::SetSoundInput {
        id,
        placement,
        source,
        span,
        offset,
      } => {
        let sound = self.sound_mut(id, placement)?;
        if source.is_none() && span.is_none() && offset.is_none() {
          return Err(invalid(
            id,
            "set_sound_input requires source, span or offset",
          ));
        }
        if let Some(source) = source {
          sound.source.clone_from(source);
        }
        if let Some(span) = span {
          sound.span = *span;
        }
        if let Some(offset) = offset {
          sound.offset = *offset;
        }
      }
      Edit::SetAudio { id, audio } => {
        let Object::Sequence(seq) = &mut self.mutable(id)?.object else {
          return Err(invalid(id, "expected a sequence"));
        };
        seq.audio.clone_from(audio);
      }
      Edit::Reorder { id, order } => {
        let Object::Sequence(seq) = &mut self.mutable(id)?.object else {
          return Err(invalid(id, "expected a sequence"));
        };
        let mut items = seq
          .shots
          .drain(..)
          .map(|p| (p.id.clone(), p))
          .collect::<BTreeMap<_, _>>();
        for item in order {
          seq.shots.push(
            items
              .remove(item)
              .ok_or_else(|| invalid(id, format!("unknown or repeated placement '{item}'")))?,
          );
        }
        if !items.is_empty() {
          return Err(invalid(id, "include every placement in the new order"));
        }
      }
    }
    Ok(())
  }
}
