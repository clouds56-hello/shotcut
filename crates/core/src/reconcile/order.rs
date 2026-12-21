//! Stable membership and ordering are separate decisions. A move and a
//! material change on the same layer are compatible. Removing a moved
//! layer still needs a decision. Concurrent insertions keep both items.
use super::{ChangeSource, Id, Owner, Part};
use std::collections::{BTreeMap, BTreeSet};

pub(super) trait Member: Clone + PartialEq {
  const ITEM: Part;
  const ORDER: Part;
  fn id(&self) -> &Id;
  fn label(&self) -> String;
  fn combine(owner: &mut Owner<'_>, values: [&Self; 3]) -> Self;
}

impl Owner<'_> {
  pub(super) fn list<T: Member>(&mut self, lists: [&[T]; 3]) -> Vec<T> {
    let keys = lists.map(|list| list.iter().map(T::id).collect::<Vec<_>>());
    if keys[0] == keys[1] && keys[1] == keys[2] {
      return lists[0]
        .iter()
        .enumerate()
        .map(|(i, item)| {
          let refs = lists.map(|l| &l[i]);
          if refs[0] == refs[1] && refs[0] == refs[2] {
            return item.clone();
          }
          let mut row = Owner {
            review: self.review,
            object: self.object,
            item: Some(item.id()),
          };
          T::combine(&mut row, refs)
        })
        .collect();
    }
    let mut items = BTreeMap::new();
    for (index, list) in lists.iter().enumerate() {
      for item in *list {
        items.entry(item.id()).or_insert([None; 3])[index] = Some(item);
      }
    }
    let positions = keys[0]
      .iter()
      .copied()
      .enumerate()
      .map(|(i, k)| (k, i))
      .collect();
    let moved = [&keys[1], &keys[2]].map(|k| moved_items(&positions, k));
    let mut resolved = BTreeMap::new();
    for (&id, &row) in &items {
      let mut child = Owner {
        review: self.review,
        object: self.object,
        item: Some(id),
      };
      let selected = match row {
        [Some(a), Some(b), Some(c)] => Some(T::combine(&mut child, [a, b, c])),
        _ => {
          let label = |v: &Option<&T>| v.map(Member::label);
          let moved_against_removal = row[0].is_some()
            && (row[1].is_none() && moved[1].contains(id)
              || row[2].is_none() && moved[0].contains(id));
          let i = if moved_against_removal {
            child.record(T::ITEM, ChangeSource::Conflict, row.each_ref().map(label))
          } else {
            child.pick(T::ITEM, &row, label)
          };
          row[i].cloned()
        }
      };
      if let Some(value) = selected {
        resolved.insert(id, value);
      }
    }
    // Use the original conflict set for every plan, independent of any
    // choices made about membership. Filter out deletions only at the end.
    let common = |id: &&&Id| items[**id][1].is_some() && items[**id][2].is_some();
    let [a, b, c] = keys
      .each_ref()
      .map(|v| v.iter().filter(common).copied().collect::<Vec<_>>());
    let gaps = [0, 1].map(|i| additions(&keys[i + 1], &items, &moved[i]));
    let concurrent = gaps[0].keys().any(|k| gaps[1].contains_key(k));
    let origin = if concurrent || (b != c && b != a && c != a) {
      Some(ChangeSource::Conflict)
    } else if b != c {
      let (added, other, side) = if a == b {
        (&gaps[0], &c, ChangeSource::Published)
      } else {
        (&gaps[1], &b, ChangeSource::Working)
      };
      // Inserting between two items which the other editor separated
      // makes the intended position ambiguous.
      if added.is_empty() || gaps_preserved(&a, other, added) {
        Some(side)
      } else {
        Some(ChangeSource::Conflict)
      }
    } else if b
      .iter()
      .filter(|id| positions.contains_key(**id))
      .copied()
      .ne(a.iter().copied())
    {
      Some(ChangeSource::Both)
    } else {
      None
    };
    let (primary, secondary) = if let Some(origin) = origin
      && self.record_with_order(
        T::ORDER,
        origin,
        describe(keys.each_ref().map(Vec::as_slice)),
        {
          // A swap affects both participants even if the same shot was
          // used twice. Add the new IDs when insertion order is disputed.
          let mut affected = moved[0]
            .union(&moved[1])
            .map(|id| (*id).clone())
            .collect::<BTreeSet<_>>();
          if origin == ChangeSource::Conflict {
            affected.extend(
              items
                .iter()
                .filter(|(_, row)| row[0].is_none())
                .map(|(id, _)| (*id).clone()),
            );
          }
          (!affected.is_empty()).then(|| std::sync::Arc::new(affected))
        },
      ) == 2
    {
      (&keys[2], &keys[1])
    } else {
      (&keys[1], &keys[2])
    };
    interleave(primary, secondary, &mut resolved)
  }
}

fn describe(lists: [&[&Id]; 3]) -> [Option<String>; 3] {
  let offsets = super::summary::positions(lists);
  lists.map(|order| {
    if order.len() <= 10 {
      return Some(
        order
          .iter()
          .map(|id| id.as_str())
          .collect::<Vec<_>>()
          .join(" → "),
      );
    }
    Some(
      offsets
        .iter()
        .map(|i| {
          let start = i.saturating_sub(1).min(order.len() - 1);
          let end = (start + 4).min(order.len());
          format!(
            "#{} · {}",
            start + 1,
            order[start..end]
              .iter()
              .map(|id| id.as_str())
              .collect::<Vec<_>>()
              .join(" → ")
          )
        })
        .collect::<Vec<_>>()
        .join(" … "),
    )
  })
}

// Mark every original participating in an inversion in two linear scans.
fn moved_items<'a>(positions: &BTreeMap<&Id, usize>, list: &[&'a Id]) -> BTreeSet<&'a Id> {
  let mut moved = BTreeSet::new();
  let original = list
    .iter()
    .filter_map(|&k| positions.get(k).map(|&i| (k, i)));
  let mut max = 0;
  for (k, i) in original.clone() {
    if i < max {
      moved.insert(k);
    }
    max = max.max(i);
  }
  let mut min = usize::MAX;
  for (k, i) in original.rev() {
    if i > min {
      moved.insert(k);
    }
    min = min.min(i);
  }
  moved
}

type Gaps<'a> = BTreeMap<Option<&'a Id>, Option<&'a Id>>;

fn additions<'a, T: PartialEq>(
  list: &[&'a Id],
  items: &BTreeMap<&Id, [Option<&T>; 3]>,
  moved: &BTreeSet<&Id>,
) -> Gaps<'a> {
  let mut gaps = Gaps::new();
  let mut previous = None;
  let mut added = false;
  for &key in list {
    let [base, work, head] = items[key];
    if work.is_some() && head.is_some() {
      if added {
        gaps.insert(previous, Some(key));
      }
      previous = Some(key);
      added = false;
    } else if base != work.or(head) || moved.contains(key) {
      // A contested deletion may restore a modified item into this gap.
      added = true;
    }
  }
  if added {
    gaps.insert(previous, None);
  }
  gaps
}

fn gaps_preserved(before: &[&Id], after: &[&Id], added: &Gaps<'_>) -> bool {
  let mut preserved = 0;
  let mut previous = None;
  for next in after.iter().copied().map(Some).chain([None]) {
    if added.get(&previous) == Some(&next) {
      preserved += 1;
    }
    previous = next;
  }
  preserved == added.len() && after.len() == before.len()
}

fn interleave<T>(primary: &[&Id], secondary: &[&Id], values: &mut BTreeMap<&Id, T>) -> Vec<T> {
  let shared = primary.iter().copied().collect::<BTreeSet<_>>();
  let mut pending = BTreeMap::<Option<&Id>, Vec<T>>::new();
  let mut previous = None;
  for &k in secondary {
    if shared.contains(k) {
      previous = Some(k);
    } else if let Some(v) = values.remove(k) {
      pending.entry(previous).or_default().push(v);
    }
  }
  let mut result = Vec::with_capacity(primary.len());
  // A primary insertion in the same gap precedes secondary insertions.
  // Flush the latter just before the next common anchor.
  let mut previous = None;
  let common = secondary.iter().copied().collect::<BTreeSet<_>>();
  for &k in primary {
    if common.contains(k) {
      if let Some(block) = pending.remove(&previous) {
        result.extend(block);
      }
      previous = Some(k);
    }
    if let Some(v) = values.remove(k) {
      result.push(v);
    }
  }
  if let Some(block) = pending.remove(&previous) {
    result.extend(block);
  }
  debug_assert!(values.is_empty() && pending.is_empty());
  result
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::Placement;
  use crate::reconcile::{Review, Side};

  fn subsets(path: &str, remaining: &str, items: &mut Vec<Vec<Placement>>) {
    items.push(
      path
        .chars()
        .map(|c| Placement {
          id: c.to_string().parse().unwrap(),
          shot: "shot".parse().unwrap(),
          transition: None,
        })
        .collect(),
    );
    for c in remaining.chars() {
      subsets(&format!("{path}{c}"), &remaining.replace(c, ""), items);
    }
  }

  fn combine(base: &[Placement], a: &[Placement], b: &[Placement], take: Side) -> (String, usize) {
    let mut review = Review::default();
    let object = "film".parse().unwrap();
    let list = |review: &mut Review| {
      Owner {
        review,
        object: &object,
        item: None,
      }
      .list([base, a, b])
    };
    let mut result = list(&mut review);
    let count = review.unresolved;
    if count > 0 {
      let choices = review
        .changes
        .iter()
        .filter(|c| c.source == ChangeSource::Conflict)
        .map(|c| (c.at.clone(), take))
        .collect();
      review = Review {
        choices,
        ..Default::default()
      };
      result = list(&mut review);
      assert!(review.choices.is_empty() && review.unresolved == 0);
    }
    let ids = result.iter().map(Member::id).collect::<BTreeSet<_>>();
    assert_eq!(ids.len(), result.len());
    for new in a.iter().chain(b).filter(|p| !base.contains(p)) {
      assert!(ids.contains(new.id()));
    }
    (ids_as_text(&result), count)
  }
  fn ids_as_text(list: &[Placement]) -> String {
    list.iter().map(|p| p.id.as_str()).collect()
  }

  #[test]
  fn order_and_conflicts_are_symmetric_for_all_small_subsets_and_permutations() {
    let mut work = vec![];
    subsets("", "abcx", &mut work);
    let mut head = vec![];
    subsets("", "abcy", &mut head);
    let base = work.iter().find(|p| ids_as_text(p) == "abc").unwrap();
    for a in &work {
      assert_eq!(combine(base, a, a, Side::Working), (ids_as_text(a), 0));
      assert_eq!(combine(base, a, base, Side::Published), (ids_as_text(a), 0));
      for b in head.iter().chain(&work) {
        let forward = combine(base, a, b, Side::Working);
        let backward = combine(base, b, a, Side::Published);
        assert_eq!(
          forward,
          backward,
          "{} vs {}",
          ids_as_text(a),
          ids_as_text(b)
        );
      }
    }
  }
}
