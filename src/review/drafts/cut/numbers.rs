//! A document owns its save numbers. The pre-existing picker and A/B API
//! address one number across the whole workspace. Allocate display numbers
//! only for collisions, without modifying any file or revision ID.
use super::*;
use std::collections::BTreeSet;

#[derive(Clone, Default)]
pub(super) struct Numbers(BTreeMap<u64, u64>);

impl Numbers {
  pub(super) fn local(&self, display: u64) -> u64 {
    self
      .0
      .iter()
      .find_map(|(&local, &alias)| (display == alias).then_some(local))
      .unwrap_or(display)
  }

  pub(super) fn display(&self, local: u64) -> u64 {
    self.0.get(&local).copied().unwrap_or(local)
  }

  pub(super) fn project(project: &Project) -> Result<HashMap<String, Self>> {
    let mut entries = Vec::new();
    for sequence in &project.sequences {
      let db = open(&sequence.file, false)?;
      let mut query =
        db.prepare("SELECT version,created_ms FROM revisions WHERE version IS NOT NULL")?;
      let rows = query.query_map([], |row| {
        Ok((
          row.get::<_, Option<u64>>(1)?,
          row.get::<_, u64>(0)?,
          sequence.sequence_id.clone(),
        ))
      })?;
      entries.extend(rows.collect::<rusqlite::Result<Vec<_>>>()?);
    }
    Self::assign(entries)
  }

  fn assign(mut entries: Vec<(Option<u64>, u64, String)>) -> Result<HashMap<String, Self>> {
    // Untimestamped imports precede later saves. Process newer saves last
    // so they cannot displace a number already used by the reviewer.
    entries.sort();
    let mut taken = BTreeSet::new();
    let mut result = HashMap::<String, Self>::new();
    for (_, version, id) in entries {
      ensure!(version > 0, "Invalid version zero");
      if !taken.insert(version) {
        let next = taken
          .last()
          .unwrap()
          .checked_add(1)
          .context("No available version")?;
        result.entry(id).or_default().0.insert(version, next);
        taken.insert(next);
      }
    }
    Ok(result)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  #[test]
  fn standalone_saves_do_not_displace_legacy_or_prior_workspace_numbers() {
    let aliases = Numbers::assign(vec![
      (Some(20), 3, "wide".into()),
      (None, 2, "close".into()),
      (None, 1, "wide".into()),
      (Some(10), 2, "wide".into()),
      (Some(30), 5, "close".into()),
    ])
    .unwrap();
    assert!(!aliases.contains_key("close"));
    let wide = &aliases["wide"];
    assert_eq!(wide.display(1), 1);
    assert_eq!(wide.display(2), 3);
    assert_eq!(wide.display(3), 4);
    assert_eq!(wide.local(3), 2);
    assert_eq!(wide.local(4), 3);
  }
}
