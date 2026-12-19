//! Inspect a cut in place, including a parked sequence. The optional
//! project guide is edited independently of any timeline or preview.
use super::*;
use crate::project::guide::Guide;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
  List {
    #[serde(default)]
    filter: Filter,
    chapter: Option<String>,
    #[serde(default)]
    offset: usize,
    limit: Option<usize>,
  },
  Inspect {
    shot_id: String,
  },
  Check {
    shot_id: Option<String>,
    #[serde(default)]
    all: bool,
    #[serde(default)]
    refresh: bool,
  },
  Checks {
    shot_id: Option<String>,
    offset: Option<usize>,
    limit: Option<usize>,
  },
  StopChecks {},
  ClearChecks {},
  Guide {
    sequence_id: String,
  },
  SetGuide {
    sequence_id: String,
    if_guide: String,
    guide: Value,
    #[serde(default)]
    dry_run: bool,
  },
}

impl Review {
  pub(in crate::review) fn agent_storyboard(
    &mut self,
    parked: Option<&str>,
    mut args: Value,
    cx: &mut Context<Self>,
  ) -> Result<Value, String> {
    args
      .as_object_mut()
      .ok_or("Invalid storyboard command.")?
      .remove("op");
    let request: Request =
      serde_json::from_value(args).map_err(|e| format!("Invalid storyboard request. {e}"))?;
    if let Request::Guide { sequence_id } | Request::SetGuide { sequence_id, .. } = &request {
      let project = self.project.as_mut().ok_or("Open a project first.")?;
      let current = &project
        .sequences
        .iter()
        .find(|s| &s.sequence_id == sequence_id)
        .ok_or("Unknown project sequence.")?
        .guide;
      let current_id = control::fingerprint(current);
      if let Request::SetGuide {
        if_guide,
        guide,
        dry_run,
        ..
      } = &request
      {
        if current_id != *if_guide {
          return Err("Guide changed. Read storyboard.guide again.".into());
        }
        let new: Option<Guide> =
          serde_json::from_value(guide.clone()).map_err(|e| format!("Invalid guide. {e}"))?;
        let next = control::fingerprint(&new);
        project
          .set_guide(sequence_id, new, *dry_run)
          .map_err(|e| e.to_string())?;
        if !dry_run && next != current_id {
          self.studio.outline.take();
          self.studio.source_matches.take();
          cx.notify();
        }
        return Ok(
          json!({"sequence_id":sequence_id,"dry_run":dry_run,"guide_id":next,"previous_id":current_id}),
        );
      }
      return Ok(json!({"sequence_id":sequence_id,"guide_id":current_id,"guide":current}));
    }
    if parked.is_none() && self.preview.is_none() {
      return Err("Open a sequence or specify target_sequence.".into());
    }
    if matches!(request, Request::StopChecks {} | Request::ClearChecks {}) {
      self.cancel_checks(parked, matches!(request, Request::ClearChecks {}), cx);
      return Ok(self.describe_checks(parked, None));
    }
    if let Request::Checks {
      shot_id: None,
      offset,
      limit,
    } = request
    {
      let limit = limit.unwrap_or(100);
      if !(1..=500).contains(&limit) {
        return Err("Use a page size of 1 to 500 shots.".into());
      }
      let offset = offset.unwrap_or(0);
      let view = self.edit_view(parked);
      let checks = view.tape.checks();
      let mut report = self.describe_checks(parked, None);
      report["total"] = json!(checks.count());
      report["offset"] = json!(offset);
      report["shots"]=json!(checks.rows().skip(offset).take(limit).map(|(row,stats)|{
        json!({"number":row+1,"shot_id":view.tape.keys().nth(row).map(|key|view.shot_id(key)),"checks":stats})
      }).collect::<Vec<_>>());
      return Ok(report);
    }
    let tape = self.edit_view(parked).tape;
    let outline = if parked.is_some() {
      Rc::new(self.make_outline(tape))
    } else {
      self.program_outline()
    };
    let shots = &outline.shots;
    let find = |id: &str| {
      shots
        .iter()
        .find(|s| s.shot_id == id)
        .ok_or("Unknown shot in this sequence.")
    };
    match request {
      Request::Check {
        shot_id,
        all,
        refresh,
      } => {
        let shot = match (shot_id, all) {
          (Some(id), false) => Some(find(&id)?),
          (None, true) => None,
          _ => return Err("Use one shot_id or all:true to check this cut.".into()),
        };
        if let Some(s) = shot {
          self.queue_shots(parked, [s], refresh, cx);
        } else {
          self.queue_shots(parked, shots, refresh, cx);
        }
        Ok(self.describe_checks(parked, shot))
      }
      Request::Checks {
        shot_id,
        offset,
        limit,
      } => {
        if offset.is_some() || limit.is_some() {
          return Err("Omit pagination for a single shot.".into());
        }
        Ok(self.describe_checks(parked, shot_id.as_deref().map(find).transpose()?))
      }
      Request::List {
        filter,
        chapter,
        offset,
        limit,
      } => {
        let limit = limit.unwrap_or(100);
        if !(1..=500).contains(&limit) {
          return Err("Use a page size of 1 to 500 shots.".into());
        }
        let results = shots
          .iter()
          .filter(|s| filter.matches(s) && chapter.as_ref().is_none_or(|c| *c == s.chapter))
          .collect::<Vec<_>>();
        let chapters = outline
          .chapters
          .iter()
          .map(|(name, count)| json!({"name":name,"count":count}))
          .collect::<Vec<_>>();
        let page = results
          .iter()
          .skip(offset)
          .take(limit)
          .map(|s| {
            let kinds = Filter::ALL
              .into_iter()
              .filter(|f| *f != Filter::All && f.matches(s))
              .collect::<Vec<_>>();
            json!({"number":s.number,"shot_id":s.shot_id,"title":s.title,"chapter":s.chapter,
            "start_ms":s.start_ms,"end_ms":s.end_ms,"camera_keys":s.camera_keys,
            "active_inputs":s.inputs.iter().filter(|i|i.active()).count(),"filters":kinds})
          })
          .collect::<Vec<_>>();
        Ok(
          json!({"sequence_id":tape.sequence_id,"reference_sequence_id":outline.reference,
          "counts":outline.counts,"chapters":chapters,"total":results.len(),"offset":offset,"shots":page}),
        )
      }
      Request::Inspect { shot_id } => {
        let shot = find(&shot_id)?;
        let mut report = json!(shot);
        report["sequence_id"] = json!(tape.sequence_id);
        report["reference_sequence_id"] = json!(outline.reference);
        for (value, input) in report["inputs"]
          .as_array_mut()
          .unwrap()
          .iter_mut()
          .zip(&shot.inputs)
        {
          value["sample_ms"] = json!(input.sample(self.edit_view(parked).position));
          value["poster_ms"] = json!(input.poster_ms());
          for (link, attachment) in value["files"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .zip(&input.files)
          {
            link["available"] = json!(
              self
                .project
                .as_ref()
                .is_some_and(|p| attachment.resolve(&p.path).is_ok())
            );
          }
        }
        Ok(report)
      }
      Request::Guide { .. }
      | Request::SetGuide { .. }
      | Request::StopChecks {}
      | Request::ClearChecks {} => unreachable!(),
    }
  }
}
