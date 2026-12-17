//! Revision comparisons use immutable edit bodies. The head, working tab,
//! playback cursor and media bindings have no part in the calculation.
mod details;
mod labels;
pub(super) use details::Details;
mod positions;
#[cfg(test)]
mod tests;
use super::*;
use crate::review::tape::{Descriptions, Subject};
use crate::{library::format_time, review::tape};
pub(super) use labels::Labels;

#[derive(Debug, Serialize)]
struct Difference {
  from_revision: Option<u64>,
  revision: u64,
  same_edit: Option<bool>,
  summary: String,
  changes: Vec<String>,
  groups: Vec<Group>,
}

#[derive(Debug, Serialize)]
pub(in crate::review::drafts) struct Group {
  #[serde(flatten)]
  pub(in crate::review::drafts) subject: Subject,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub(in crate::review::drafts) key: Option<tape::KeyChange>,
  pub(in crate::review::drafts) before_ms: Option<u64>,
  pub(in crate::review::drafts) after_ms: Option<u64>,
  pub(in crate::review::drafts) lines: std::ops::Range<usize>,
}

impl Group {
  pub(in crate::review::drafts) fn is_end_key(&self, before: bool) -> bool {
    let at = if before {
      self.before_ms
    } else {
      self.after_ms
    };
    self
      .key
      .as_ref()
      .zip(at)
      .is_some_and(|(k, ms)| k.end_key(before, ms))
  }

  pub(in crate::review::drafts) fn key_title(&self) -> Option<String> {
    self.key.as_ref()?;
    let target = match &self.subject {
      Subject::Camera => "Scene camera",
      Subject::Primary => "V1",
      Subject::Placement { id } => id.as_str(),
      _ => return None,
    };
    let kind = if self.is_end_key(true) || self.is_end_key(false) {
      "End key"
    } else {
      "Key"
    };
    Some(format!("{target} · {kind}"))
  }
}

fn describe_shots(before: &Edit, after: &Edit, groups: &mut Descriptions) {
  let shot = |id: &str| Subject::Shot { id: id.to_owned() };
  let a: Vec<_> = before.retained_shots().collect();
  let b: Vec<_> = after.retained_shots().collect();
  let old: HashMap<_, _> = a
    .iter()
    .map(|(clip, id, range)| (*id, (*clip, range)))
    .collect();
  let new: std::collections::HashSet<_> = b.iter().map(|(_, id, _)| *id).collect();

  // Inserting or removing a shot shifts all following row numbers. Only
  // compare order among the shots that actually survived on both sides.
  let from: Vec<_> = a
    .iter()
    .map(|s| s.1)
    .filter(|id| new.contains(id))
    .collect();
  let to: Vec<_> = b
    .iter()
    .map(|s| s.1)
    .filter(|id| old.contains_key(id))
    .collect();
  if let Some(start) = from.iter().zip(&to).position(|(x, y)| x != y) {
    let end = from.iter().zip(&to).rposition(|(x, y)| x != y).unwrap();
    let moved = if from[start + 1..=end] == to[start..end] {
      Some(from[start])
    } else if to[start + 1..=end] == from[start..end] {
      Some(to[start])
    } else {
      None
    };
    if let Some(id) = moved {
      let row = |shots: &[(&str, &str, std::ops::Range<u64>)]| {
        shots.iter().position(|s| s.1 == id).unwrap() + 1
      };
      groups
        .group(shot(id))
        .push(format!("Moved {id}   {:02} → {:02}", row(&a), row(&b)));
    } else {
      for i in start..=end {
        if from[i] != to[i] {
          groups
            .group(shot(to[i]))
            .push(format!("{}   Order changed", to[i]));
        }
      }
    }
  }
  for (_, id, _) in &a {
    if !new.contains(id) {
      groups.group(shot(id)).push(format!("Removed shot   {id}"));
    }
  }
  for (clip, id, range) in &b {
    let lines = groups.group(shot(id));
    let Some((source, previous)) = old.get(id) else {
      lines.push(format!("Added shot   {id}"));
      continue;
    };
    if source != clip {
      lines.push(format!("{id}   Clip   {source} → {clip}"));
    }
    if previous != &range {
      let range_label =
        |r: &std::ops::Range<u64>| format!("{}–{}", format_time(r.start), format_time(r.end));
      lines.push(format!(
        "Trim {id}   {} → {}",
        range_label(previous),
        range_label(range)
      ));
    }
  }
}

pub(in crate::review::drafts) fn describe(
  before: &Edit,
  after: &Edit,
) -> Result<(Vec<String>, Vec<Group>)> {
  let mut descriptions = Descriptions::default();
  let prev = positions::Index::new(before)?;
  let next = positions::Index::new(after)?;
  describe_shots(before, after, &mut descriptions);
  if before.effects != after.effects {
    // An absent shot has no camera or grade to reset. Only compare
    // individual settings for occurrences that exist in both revisions.
    descriptions.add_effects(&before.effects, &after.effects, |id| {
      prev.has_shot(id) && next.has_shot(id)
    });
  }
  if before.music != after.music {
    descriptions
      .group(Subject::Music)
      .extend(tape::describe_music(
        before.music.as_ref(),
        after.music.as_ref(),
      ));
  }
  let mut lines = vec![];
  let mut groups = vec![];
  for (subject, key, changes) in descriptions.groups() {
    let start = lines.len();
    lines.extend(changes);
    groups.push(Group {
      before_ms: prev.at(&subject, key.as_ref()),
      after_ms: next.at(&subject, key.as_ref()),
      key,
      subject,
      lines: start..lines.len(),
    });
  }
  if groups.is_empty() && !before.same_cut(after) {
    lines.push("Sequence settings changed".into());
    groups.push(Group {
      subject: Subject::Sequence,
      key: None,
      lines: 0..1,
      before_ms: None,
      after_ms: None,
    });
  }
  Ok((lines, groups))
}

pub(in crate::review::drafts) fn summary(groups: &[Group], lines: &[String]) -> String {
  if groups.is_empty() {
    return "No edit changes".into();
  }
  if groups.len() == 1 {
    let first = lines[0].split_whitespace().collect::<Vec<_>>().join(" ");
    if groups[0].key.is_some() && lines.len() > 1 {
      let change = lines[1].split_whitespace().collect::<Vec<_>>().join(" ");
      let more = if lines.len() > 2 {
        format!("  +{}", lines.len() - 2)
      } else {
        String::new()
      };
      return format!("{first} · {change}{more}");
    }
    return if lines.len() == 1 {
      first
    } else {
      format!("{first}  +{}", lines.len() - 1)
    };
  }
  let mut counts = [0u32; 5];
  let mut other = Vec::new();
  for g in groups {
    if g.key.is_some() {
      counts[4] += 1;
      continue;
    }
    match g.subject {
      Subject::Shot { .. } => counts[0] += 1,
      Subject::Placement { .. } => counts[1] += 1,
      Subject::Track { .. } => counts[2] += 1,
      Subject::Transition { .. } => counts[3] += 1,
      Subject::Music => other.push("Music".into()),
      Subject::Primary => other.push("V1".into()),
      Subject::Camera => other.push("Camera".into()),
      Subject::Mixer => other.push("Mixer".into()),
      Subject::Look => other.push("Look".into()),
      Subject::Sequence => other.push("Sequence".into()),
    }
  }
  counts
    .into_iter()
    .zip(["shot", "layer", "track", "join", "key"])
    .filter(|(n, _)| *n > 0)
    .map(|(n, name)| format!("{n} {name}{}", if n == 1 { "" } else { "s" }))
    .chain(other)
    .collect::<Vec<_>>()
    .join(" · ")
}

impl Difference {
  fn read(db: &Connection, id: &str, revision: u64, from_revision: Option<u64>) -> Result<Self> {
    let load = |rev| -> Result<Edit> {
      let edit = resources::stored(db, rev)?;
      ensure!(
        edit.sequence_id.as_deref() == Some(id),
        "Sequence identity mismatch"
      );
      Ok(edit)
    };
    let after = load(revision)?;
    let (same_edit, summary, changes, groups) = if let Some(from) = from_revision {
      let before = load(from)?;
      let same = before.same_cut(&after);
      let (changes, groups) = if same {
        (vec![], vec![])
      } else {
        describe(&before, &after)?
      };
      (Some(same), summary(&groups, &changes), changes, groups)
    } else {
      // Migrated files can have multiple independent roots. The adjacent
      // revision on disk need not be an ancestor.
      let (n, ms) = after.summary();
      let noun = if n == 1 { "shot" } else { "shots" };
      (
        None,
        format!("{n} {noun} · {}", format_time(ms)),
        Vec::new(),
        Vec::new(),
      )
    };
    Ok(Self {
      from_revision,
      revision,
      same_edit,
      summary,
      changes,
      groups,
    })
  }
}

impl History {
  pub(super) fn diff(&self, id: &str, revision: u64, from: Option<u64>) -> Result<Value> {
    let r = self.info(revision)?;
    let base = from.or(r.parent);
    if let Some(n) = base {
      self.info(n)?;
    }
    let db = open(&self.path, false)?;
    let mut value = serde_json::to_value(Difference::read(&db, id, revision, base)?)?;
    value["sequence_id"] = json!(id);
    value["parent"] = json!(r.parent);
    value["actor"] = json!(r.actor);
    value["operation"] = json!(r.operation);
    Ok(value)
  }
}
