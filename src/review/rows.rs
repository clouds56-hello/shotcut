use std::rc::Rc;

// Keep placement indices intact when searching. Unless a query is active,
// even a large library can be addressed directly by the virtual list.
#[derive(Clone, Default)]
pub(super) struct PoolRows {
  pub(super) count: usize,
  // A recording's clips are in source order, independent of library IDs.
  pub(super) source_order: bool,
  pub(super) hits: Option<Rc<Vec<usize>>>,
}

impl PoolRows {
  pub(super) fn search<'a, const N: usize>(
    count: usize,
    query: &str,
    fields: impl Fn(usize) -> [&'a str; N],
  ) -> Self {
    let query = query.trim().to_lowercase();
    let hits = (!query.is_empty()).then(|| {
      let terms: Vec<_> = query.split_whitespace().collect();
      let rows = (0..count).filter(|&i| {
        let values = fields(i).map(str::to_lowercase);
        terms
          .iter()
          .all(|term| values.iter().any(|field| field.contains(term)))
      });
      Rc::new(rows.collect())
    });
    Self {
      count,
      hits,
      source_order: false,
    }
  }

  // A filtered list keeps the original marker numbers. A split is the
  // first row on the right of the playhead, including same-time ties.
  pub(super) fn split(&self, index: usize) -> usize {
    debug_assert!(!self.source_order);
    self
      .hits
      .as_deref()
      .map_or(index, |hits| hits.partition_point(|&i| i < index))
  }

  pub(super) fn neighbor(&self, index: usize, forward: bool) -> Option<usize> {
    let split = self.split(index);
    self.get(if forward {
      split
    } else {
      split.checked_sub(1)?
    })
  }

  pub(super) fn len(&self) -> usize {
    self.hits.as_deref().map_or(self.count, Vec::len)
  }

  pub(super) fn get(&self, index: usize) -> Option<usize> {
    match &self.hits {
      Some(rows) => rows.get(index).copied(),
      None => (index < self.count).then_some(index),
    }
  }

  pub(super) fn position(&self, row: usize) -> Option<usize> {
    match &self.hits {
      Some(rows) if self.source_order => rows.iter().position(|&r| r == row),
      Some(rows) => rows.binary_search(&row).ok(),
      None => self.get(row),
    }
  }
}
