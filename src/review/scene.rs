//! The inspector and socket both commit a whole batch through the existing
//! edit recipe. A layer selection or a source preview never creates a revision.
mod scan;
pub(super) use scan::{Checks, Inspections, Totals};
mod annotation;
mod background;
mod compare;
mod filter;
pub(super) use filter::{LayerFilter, PreviewVisibility};
mod hold;
pub(super) use hold::planned_holds;
mod inputs;
pub(super) use inputs::InputKind;
mod keys;
mod lanes;
mod layers;
mod navigation;
mod pick;
mod solo;
pub(super) mod values;
pub(super) use values::{Entry, Slide, Trial, adjust_fields};
mod view;
mod visibility;
use super::*;
use crate::scene::{Camera, CameraKey, Placement, Source, Stage, Track};
pub(super) use annotation::{NotePoint, PointLoss, ProjectedPoint};
pub(super) use layers::{LayerBookmark, Selection};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::collections::HashMap;
pub(super) use view::{layer_color, source_label};

const MAX_SCENE_EDITS: usize = 512;

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
  List,
  Visibility,
  Continuity {
    placement_id: Option<String>,
    shot_id: Option<String>,
    time_ms: Option<u64>,
    #[serde(default)]
    refresh: bool,
  },
  Placements {
    #[serde(default)]
    pool: bool,
    track: Option<String>,
    same_input_as: Option<String>,
    query: Option<String>,
    #[serde(default)]
    offset: usize,
    limit: Option<usize>,
  },
  Sample {
    time_ms: Option<u64>,
    point: Option<[f32; 2]>,
  },
  Assets,
  Pin {
    sequence_id: Option<String>,
    revision: Option<u64>,
    motion_id: Option<String>,
    #[serde(default)]
    use_preview: bool,
  },
  ExportPng {
    placement_id: String,
    time_ms: Option<u64>,
  },
  Apply {
    edits: Vec<Change>,
    #[serde(default)]
    dry_run: bool,
    if_effects: Option<String>,
  },
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Change {
  ReplaceShot(crate::project::Shot),
  Replace {
    scene: Box<Stage>,
  },
  Clear,
  MovePoint {
    id: String,
    time_ms: u64,
    from: [f32; 2],
    to: [f32; 2],
    #[serde(default)]
    key: bool,
  },
  Adjust {
    id: String,
    time_ms: u64,
    values: values::Fields,
    #[serde(default)]
    key: bool,
  },
  Key {
    id: String,
    time_ms: u64,
    enabled: bool,
  },
  Camera {
    camera: Camera,
    keys: Option<Vec<CameraKey>>,
  },
  Primary {
    patch: Value,
  },
  Track {
    id: String,
    name: Option<String>,
    hidden: Option<bool>,
  },
  Insert {
    track: String,
    placement: Box<Placement>,
  },
  Patch {
    id: String,
    patch: Value,
  },
  Remove {
    id: String,
  },
  RemoveTrack {
    id: String,
  },
  Reorder {
    track: String,
    index: usize,
  },
  Move {
    id: String,
    track: String,
    start_ms: u64,
  },
}

fn patch<T: Serialize + DeserializeOwned>(target: &mut T, mut patch: Value) -> Result<(), String> {
  let mut value = json!(&target);
  // Replace a typed source as a whole. Preserve nulls such as a pinned
  // grade's empty LUT so recursive merging cannot turn them into deletions.
  if patch.get("source").is_some_and(|s| s.get("kind").is_some())
    && let Some(source) = patch.as_object_mut().and_then(|p| p.remove("source"))
  {
    value["source"] = source;
  }
  studio::merge(&mut value, patch)?;
  *target = serde_json::from_value(value).map_err(|e| format!("Invalid scene patch. {e}"))?;
  Ok(())
}

fn take_item(stage: &mut Stage, id: &str) -> Result<Placement, String> {
  for track in &mut stage.tracks {
    if let Some(i) = track.placements.iter().position(|p| p.id == id) {
      return Ok(track.placements.remove(i));
    }
  }
  Err("Unknown placement.".into())
}

impl Change {
  fn apply(
    self,
    scene: &mut Stage,
    duration: u64,
    inputs: &mut Vec<crate::project::Shot>,
  ) -> Result<(), String> {
    match self {
      Self::ReplaceShot(shot) => inputs.push(shot),
      Self::Replace { scene: s } => *scene = *s,
      Self::Clear => *scene = Stage::default(),
      Self::MovePoint {
        id,
        time_ms,
        from,
        to,
        key,
      } => {
        let plane = values::Plane::at(scene, &id, time_ms, duration, key)?;
        let values = plane.moved(from, to)?.fields();
        values::Edit::Adjust { values, key }.apply(scene, &id, time_ms, duration)?;
      }
      Self::Adjust {
        id,
        time_ms,
        values,
        key,
      } => {
        if values.is_empty() {
          return Err("Supply at least one camera or pose field.".into());
        }
        values::Edit::Adjust { values, key }.apply(scene, &id, time_ms, duration)?;
      }
      Self::Key {
        id,
        time_ms,
        enabled,
      } => values::Edit::Key(enabled).apply(scene, &id, time_ms, duration)?,
      Self::Camera { camera, keys } => {
        scene.camera = camera;
        if let Some(keys) = keys {
          scene.camera_keys = keys;
        }
      }
      Self::Primary { patch: p } => patch(&mut scene.primary, p)?,
      Self::Track { id, name, hidden } => {
        if let Some(t) = scene.tracks.iter_mut().find(|t| t.id == id) {
          if let Some(name) = name {
            t.name = name;
          }
          if let Some(hidden) = hidden {
            t.hidden = hidden;
          }
        } else {
          scene.tracks.push(Track {
            id,
            name: name.unwrap_or_default(),
            hidden: hidden.unwrap_or(false),
            placements: vec![],
          });
        }
      }
      Self::Insert { track, placement } => {
        let t = scene
          .tracks
          .iter_mut()
          .find(|t| t.id == track)
          .ok_or("Unknown track.")?;
        t.placements.push(*placement);
      }
      Self::Patch { id, patch: p } => {
        let item = scene.placement_mut(&id)?;
        patch(item, p)?;
        if item.id != id {
          return Err("Placement IDs are immutable.".into());
        }
      }
      Self::Remove { id } => {
        take_item(scene, &id)?;
      }
      Self::RemoveTrack { id } => {
        let i = scene
          .tracks
          .iter()
          .position(|t| t.id == id)
          .ok_or("Unknown track.")?;
        scene.tracks.remove(i);
      }
      Self::Reorder { track, index } => {
        let i = scene
          .tracks
          .iter()
          .position(|t| t.id == track)
          .ok_or("Unknown track.")?;
        if index >= scene.tracks.len() {
          return Err("Track index is outside the stack.".into());
        }
        let t = scene.tracks.remove(i);
        scene.tracks.insert(index, t);
      }
      Self::Move {
        id,
        track,
        start_ms,
      } => {
        let mut item = take_item(scene, &id)?;
        let duration = item
          .end_ms
          .checked_sub(item.start_ms)
          .ok_or("Invalid placement duration.")?;
        item.start_ms = start_ms;
        item.end_ms = start_ms
          .checked_add(duration)
          .ok_or("Invalid placement end.")?;
        Self::Insert {
          track,
          placement: Box::new(item),
        }
        .apply(scene, duration, inputs)?;
      }
    }
    Ok(())
  }
}

impl Review {
  pub(super) fn agent_scene(
    &mut self,
    parked: Option<&str>,
    mut command: Value,
    cx: &mut Context<Self>,
  ) -> Result<Value, String> {
    command
      .as_object_mut()
      .ok_or("Invalid command.")?
      .remove("op");
    let request: Request =
      serde_json::from_value(command).map_err(|e| format!("Invalid scene request. {e}"))?;
    let view = self.edit_view(parked);
    let current = &view.tape.recipe;
    let at = view.position.min(view.tape.duration().saturating_sub(1));
    match request {
      Request::List => Ok(json!({
        "sequence_id":view.tape.sequence_id,"duration_ms":view.tape.duration(),
        "timeline_id":view.timeline_id(),"effects_id":control::fingerprint(current),
        "scene":current.scene.as_deref().cloned().unwrap_or_default()
      })),
      Request::Continuity {
        placement_id,
        shot_id,
        time_ms,
        refresh,
      } => self.inspect_continuity(parked, placement_id, shot_id, time_ms, refresh, cx),
      Request::Visibility => {
        let ranges = view.tape.hidden_ranges();
        Ok(
          json!({"sequence_id":view.tape.sequence_id,"duration_ms":view.tape.duration(),
          "timeline_id":view.timeline_id(),"effects_id":control::fingerprint(current),
          "fps":crate::render::FPS,
          "primary_hidden":current.scene.as_ref().is_some_and(|s|s.primary.hidden),
          "ranges":ranges.as_ref(),"hidden_frames":ranges.iter().map(|s|s.frames).sum::<u64>()}),
        )
      }
      Request::Placements {
        pool,
        track,
        same_input_as,
        query,
        offset,
        limit,
      } => {
        let limit = limit.unwrap_or(100);
        if !(1..=500).contains(&limit) {
          return Err("Use a page size between 1 and 500.".into());
        }
        if pool
          && (parked.is_some()
            || self.preview.is_none()
            || self.studio.scope != studio::Scope::Layers)
        {
          return Err("Select Layers in the current sequence's Media Pool first.".into());
        }
        let default = Stage::default();
        let stage = current.scene.as_deref().unwrap_or(&default);
        let rows = if pool {
          if track.is_some() || query.is_some() || same_input_as.is_some() {
            return Err("Use pool or a separate placement search.".into());
          }
          self.pool_rows(cx)
        } else {
          if track
            .as_ref()
            .is_some_and(|id| !stage.tracks.iter().any(|t| t.id == *id))
          {
            return Err("Unknown layer track.".into());
          }
          let asset = same_input_as
            .as_deref()
            .map(|id| stage.placed_asset(id))
            .transpose()?;
          self.layer_rows(
            Some(stage),
            track.as_deref(),
            asset,
            &query.unwrap_or_default().to_lowercase(),
          )
        };
        let entries = Self::layer_entries(stage).collect::<Vec<_>>();
        let clips = view
          .clips
          .iter()
          .map(|c| (c.segment_id.as_str(), c))
          .collect();
        let mut items = vec![];
        for i in (offset..rows.len()).take(limit) {
          let (number, track, p) = entries[rows.get(i).unwrap()];
          let local = p.local(at).unwrap_or(0);
          let (ms, held) = hold::clock(p, local, view.tape.duration(), &clips)?;
          items.push(
            json!({"id":p.id,"number":number,"track":track.id,"track_name":track.name,
            "start_ms":p.start_ms,"end_ms":p.end_ms,"active":p.local(at).is_some(), "auto_hold":held,
            "track_hidden":track.hidden,"placement_hidden":p.surface.hidden,
            "hidden":track.hidden||p.surface.hidden,"source":self.source_identity(&p.source,ms,&clips)}),
          )
        }
        Ok(
          json!({"sequence_id":view.tape.sequence_id,"time_ms":at,"offset":offset,"total":rows.len(),"placements":items}),
        )
      }
      Request::Assets => {
        let motion = if let Some(path) = &self.mesh_path {
          crate::mesh::Book::load(path).map_err(|e|e.to_string())?.shots.into_iter().map(|s|json!({
            "id":s.id,"label":s.label,"frames":s.frames,"fps":s.rate,"source_frame":s.start_frame,
            "parameters":s.parameters.iter().map(|p| &p.id).collect::<Vec<_>>(),
            "layers":s.layers.iter().map(|l| &l.id).collect::<Vec<_>>()
          })).collect::<Vec<_>>()
        } else {
          vec![]
        };
        let sequences = self
          .project
          .iter()
          .flat_map(|p| &p.sequences)
          .map(|s| {
            json!({
              "id":s.sequence_id,"name":s.name,"head":self.drafts.book.head_revision(&s.sequence_id), "dirty":self.drafts.book.dirty(&s.sequence_id)
            })
          })
          .collect::<Vec<_>>();
        Ok(json!({"animations":motion,"sequences":sequences}))
      }
      Request::Pin {
        sequence_id,
        revision,
        motion_id,
        use_preview,
      } => {
        let source = match (sequence_id, motion_id) {
          (Some(id), None) if !use_preview => {
            let snapshot = self.drafts.book.pinned(&self.clips_dir, &id, revision)?;
            Source::Sequence {
              snapshot: Box::new(snapshot),
            }
          }
          (None, Some(id)) if revision.is_none() => {
            let animation = self.pin_motion(&id, use_preview)?;
            Source::Animation { animation }
          }
          _ => return Err("Choose one motion_id or one sequence_id and revision.".into()),
        };
        let clips = view
          .clips
          .iter()
          .map(|c| (c.segment_id.as_str(), c))
          .collect();
        Ok(json!({"duration_ms":source.duration(&clips)?,"source":source}))
      }
      Request::ExportPng {
        placement_id,
        time_ms,
      } => {
        let time_ms = time_ms.unwrap_or(at);
        let p = current
          .scene
          .as_ref()
          .and_then(|stage| stage.entries().find(|p| p.id == placement_id))
          .ok_or("Unknown layer placement.")?;
        let local = p
          .local(time_ms)
          .filter(|_| time_ms < view.tape.duration())
          .ok_or("Choose a time inside this layer.")?;
        if !matches!(p.source, Source::Frames { .. }) {
          return Err("Choose a PNG layer.".into());
        }
        let ms = p.time.source_ms(local, p.source.duration(&HashMap::new())?);
        let (index, digest) = inputs::png(&p.source, ms).ok_or("Choose a PNG layer.")?;
        let file = crate::scene::assets::export_png(&self.clips_dir, digest, &p.id, index)
          .map_err(|e| format!("Cannot export the input PNG. {e}"))?;
        Ok(
          json!({"sequence_id":view.tape.sequence_id, "placement_id":placement_id, "time_ms":time_ms,
          "frame_index":index,"sha256":digest,"directory":crate::scene::assets::COPIES,"file_name":file.file_name().and_then(|f|f.to_str())}),
        )
      }
      Request::Sample { time_ms, point } => {
        let at = time_ms.unwrap_or(at);
        if at >= view.tape.duration() {
          return Err("Choose a time inside the sequence.".into());
        }
        let default = Stage::default();
        let stage = current.scene.as_deref().unwrap_or(&default);
        let camera = stage.camera_at(at);
        let clips = view
          .clips
          .iter()
          .map(|c| (c.segment_id.as_str(), c))
          .collect();
        let mut layers = vec![];
        let primary = stage.primary.pose_at(at);
        let mut order = vec![];
        let projection = primary.project(camera, stage.primary.world, 16. / 9.);
        let sample = view.tape.timing().sample(at as f64);
        let input = |point: crate::timing::Point| {
          let key = view.tape.keys().nth(point.row)?;
          Some(
            json!({"shot_id":view.shot_id(key),"clip_id":view.clip_at(key).segment_id,"source_ms":point.source_ms}),
          )
        };
        if !stage.primary.hidden && primary.opacity > 0. && !projection.behind_camera() {
          order.push(("primary", stage.primary.sort_depth(&primary, camera, true)))
        }
        for (i, track) in stage.tracks.iter().enumerate() {
          if let Some(p) = track.at(at) {
            let local = at - p.start_ms;
            let pose = p.surface.pose_at(local);
            let layer_projection = pose.project(camera, p.surface.world, 16. / 9.);
            if !track.hidden
              && !p.surface.hidden
              && pose.opacity > 0.
              && !layer_projection.behind_camera()
            {
              order.push((p.id.as_str(), p.surface.sort_depth(&pose, camera, false)))
            }
            let (ms, held) = hold::clock(p, local, view.tape.duration(), &clips)?;
            layers.push(json!({
                "id":p.id,"track":track.id,"hidden":track.hidden||p.surface.hidden,
                "track_hidden":track.hidden,"placement_hidden":p.surface.hidden,
                "time_ms":local,"source_ms":ms,"pose":pose,"auto_hold":held,
                "number":i+2,"track_name":track.name,"source":self.source_identity(&p.source,ms,&clips),
                "start_ms":p.start_ms,"end_ms":p.end_ms,"behind_camera":layer_projection.behind_camera(),
                "projection":layer_projection
              }));
          }
        }
        order.sort_by(|a, b| b.1.total_cmp(&a.1));
        let mut result = json!({"time_ms":at,"camera":camera,"layers":layers,
           "all_hidden":stage.all_hidden_at(at),
           "composite_order":order.into_iter().map(|x|x.0).collect::<Vec<_>>(),
           "primary":{"pose":primary,"projection":projection,"hidden":stage.primary.hidden,"behind_camera":projection.behind_camera(),
             "inputs":([Some(sample.first),sample.second].into_iter().flatten().filter_map(input).collect::<Vec<_>>())}});
        if let Some(point) = point {
          if !point.iter().all(|v| (0. ..=1.).contains(v)) {
            return Err("Use normalized Program coordinates between 0 and 1.".into());
          }
          let coverage = parked.is_none().then(|| self.pick_coverage(at)).flatten();
          result["point"] = json!(point);
          result["coverage"] = json!(if coverage.is_some() {
            "texture"
          } else {
            "surface"
          });
          let filter = if parked.is_none() {
            self.layer_filter()
          } else {
            &filter::UNFILTERED
          };
          result["solo_tracks"] = json!(filter.solo_tracks);
          result["hits"] = json!(pick::hits(stage, at, point, coverage, view.clips, filter));
        }
        Ok(result)
      }
      Request::Apply {
        edits,
        dry_run,
        if_effects,
      } => {
        if if_effects.is_some_and(|v| v != control::fingerprint(current)) {
          return Err("Effects have changed. Read the latest scene first.".into());
        }
        self.edit_scene(parked, edits, dry_run, cx)
      }
    }
  }

  pub(in crate::review) fn replace_motion(
    &mut self,
    id: &str,
    animation: crate::scene::Animation,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    let edit = Change::Patch {
      id: id.into(),
      patch: json!({"source":Source::Animation{animation}}),
    };
    self.edit_scene(None, vec![edit], false, cx)?;
    Ok(())
  }

  pub(super) fn edit_scene(
    &mut self,
    parked: Option<&str>,
    edits: Vec<Change>,
    dry_run: bool,
    cx: &mut Context<Self>,
  ) -> Result<Value, String> {
    if edits.is_empty() || edits.len() > MAX_SCENE_EDITS {
      return Err(format!("Use 1 to {MAX_SCENE_EDITS} scene edits."));
    }
    let view = self.edit_view(parked);
    if parked.is_none() && self.preview.is_none() {
      return Err("Open a sequence to edit its scene.".into());
    }
    let mut stage = view
      .tape
      .recipe
      .scene
      .as_deref()
      .cloned()
      .unwrap_or_default();
    let mut inputs = Vec::new();
    for edit in edits {
      edit.apply(&mut stage, view.tape.duration(), &mut inputs)?;
    }
    for track in &mut stage.tracks {
      track.placements.sort_by_key(|p| p.start_ms);
    }
    stage.check_inputs(view.tape.sequence_id.as_deref(), view.clips)?;
    stage
      .check_assets(&self.clips_dir)
      .map_err(|e| e.to_string())?;
    let mut next = view.tape.recipe.clone();
    let count = stage.entries().count();
    let tracks = stage.tracks.len();
    next.scene = (stage != Stage::default()).then(|| Box::new(stage));
    let auto_holds = planned_holds(next.scene.as_deref(), view.tape.duration(), view.clips)?;
    let scene_changed = next != view.tape.recipe;
    let effects_id = control::fingerprint(&next);
    let prior_timeline_id = view.timeline_id();
    let (replaced, timeline_id) = if inputs.is_empty() {
      let timeline_id = view.id_for_recipe(&next, None);
      if scene_changed && !dry_run {
        self.apply_recipe(parked, next, None, cx)?;
      }
      (0, timeline_id)
    } else {
      self.apply_scene_inputs(parked, inputs, next, dry_run, cx)?
    };
    let changed = scene_changed || replaced > 0;
    if changed && !dry_run && parked.is_none() && self.mesh.is_some() {
      self.update_motion_positions();
      self.follow_timeline_motion();
      self.poll_mesh(cx);
    }
    Ok(
      json!({"applied":changed&&!dry_run,"changed":changed,"replaced_shots":replaced,"placements":count,"tracks":tracks,"auto_holds":auto_holds,
      "effects_id":effects_id,"timeline_id":timeline_id,"prior_timeline_id":prior_timeline_id}),
    )
  }
}
