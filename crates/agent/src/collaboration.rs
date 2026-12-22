//! Headless comparisons use the exact same typed changes and guards as
//! the native history inspector. Request one address for its shot links.
use super::{Error, Origin, Result, Session};
use review_core::{Address, ComponentChange, Project, Resolution};
use review_store::RebaseTarget;
use review_store::RenderSource as Version;
use serde_json::{Value, json};

impl Session {
  pub(crate) fn read_version(&self, version: &Origin) -> Result<Version> {
    Ok(match version {
      Origin::Thread { id } => self.history()?.thread_source(*id)?,
      Origin::Delivery { id } => {
        let value = self.history()?.delivery(*id)?;
        Version {
          project_id: value.delivery.project,
          base: value.delivery.base,
          project: value.project,
        }
      }
      Origin::Revision { revision } => {
        let (project_id, project) = self.history()?.snapshot(*revision)?;
        Version {
          project_id,
          base: *revision,
          project,
        }
      }
      Origin::Working { token } => {
        let s = self.checked(*token)?;
        Version {
          project_id: s.status.project,
          base: s.status.base,
          project: s.project,
        }
      }
      Origin::Base { token } => {
        let (status, project) = self.work()?.recorded_base(*token)?;
        Version {
          project_id: status.project,
          base: status.base,
          project,
        }
      }
      Origin::Rebase {
        target,
        resolutions,
      } => {
        let plan = self
          .work()?
          .plan_rebase(&self.history()?, target, resolutions)?;
        let project_id = plan.working.status.project;
        Version {
          project_id,
          base: target.head,
          project: plan.into_preview()?,
        }
      }
    })
  }

  pub(crate) fn describe_changes(
    &self,
    from: &Origin,
    to: &Origin,
    focus: Option<&Address>,
    sequence: Option<&review_core::Id>,
  ) -> Result<Value> {
    let a = self.read_version(from)?;
    let b = self.read_version(to)?;
    if a.project_id != b.project_id {
      return Err(review_store::Error::Unrelated.into());
    }
    let changes = a.project.component_changes(&b.project);
    let uses = match focus {
      None => None,
      Some(at) => {
        let change = focused(&changes, at)?;
        Some(
          json!({"before":a.project.change_uses(change)?,"after":b.project.change_uses(change)?}),
        )
      }
    };
    let items = changes
      .iter()
      .map(|c| {
        json!({
          "at":c.at,"label":c.at.part.label(),"name":name(&b.project,&a.project,&c.at),
          "before":c.base,"after":c.working
        })
      })
      .collect::<Vec<_>>();
    let mut reply = json!({"from":from,"to":to,"changes":items,"uses":uses});
    if let Some(id) = sequence {
      reply["sequence"] = json!(id);
      reply["shots"] = json!(a.project.changed_shots(&b.project, id, &changes)?);
    }
    Ok(reply)
  }

  pub(crate) fn inspect_rebase(
    &self,
    target: &RebaseTarget,
    resolutions: &[Resolution],
    focus: Option<&Address>,
  ) -> Result<Value> {
    let plan = self
      .work()?
      .plan_rebase(&self.history()?, target, resolutions)?;
    let result = &plan.result;
    let work = &plan.working.project;
    let head = &plan.published;
    let uses = match focus {
      None => None,
      Some(at) => {
        let change = focused(&result.changes, at)?;
        Some(json!({
          "working":work.change_uses(change)?,"published":head.change_uses(change)?,
          "combined":result.preview.as_ref().map(|p|p.change_uses(change)).transpose()?
        }))
      }
    };
    let items = result
      .changes
      .iter()
      .map(|c| {
        let mut item = json!(c);
        item["label"] = json!(c.at.part.label());
        item["name"] = json!(name(work, head, &c.at));
        item
      })
      .collect::<Vec<_>>();
    Ok(json!({
      "target":target,"base":plan.working.status.base,
      "ready":result.preview.is_some(),"unresolved":result.unresolved,"problem":result.problem,
      "changes":items,"uses":uses,
    }))
  }
}

fn name<'a>(first: &'a Project, other: &'a Project, at: &'a Address) -> &'a str {
  first
    .get(&at.object)
    .or_else(|_| other.get(&at.object))
    .map_or(at.object.as_str(), |e| &e.name)
}

fn focused<'a>(changes: &'a [ComponentChange], at: &Address) -> Result<&'a ComponentChange> {
  changes.iter().find(|c| c.at == *at).ok_or(Error::Invalid(
    "focus must name a change in this comparison",
  ))
}
