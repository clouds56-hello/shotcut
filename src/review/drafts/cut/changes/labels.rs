//! Request descriptions only for the rows that are being displayed. All
//! decoding happens away from the UI. Store bounded text, never edit bodies.
use super::*;
use gpui::{App, AppContext, Entity};
use std::{cell::RefCell, collections::VecDeque, ops::Range, sync::Arc};

const BATCH: usize = 12;
const LIMIT: usize = 384;

pub(in crate::review::drafts::cut) struct Label {
  pub title: String,
  pub details: String,
}

fn shorten(s: &str) -> String {
  if s.chars().nth(110).is_some() {
    format!("{}…", s.chars().take(107).collect::<String>())
  } else {
    s.to_owned()
  }
}

impl From<Difference> for Label {
  fn from(d: Difference) -> Self {
    let mut details = d
      .changes
      .iter()
      .take(4)
      .map(|s| shorten(s))
      .collect::<Vec<_>>();
    if details.is_empty() {
      details.push(d.summary.clone());
    }
    if d.changes.len() > 4 {
      details.push(format!("+ {} more", d.changes.len() - 4));
    }
    Self {
      title: shorten(&d.summary),
      details: details.join("\n"),
    }
  }
}

#[derive(Default)]
pub(in crate::review::drafts::cut) struct Labels {
  pending: RefCell<Option<Arc<()>>>,
  rows: HashMap<u64, Label>,
  order: VecDeque<u64>,
}

impl Labels {
  pub(in crate::review::drafts::cut) fn get(&self, rev: u64) -> Option<&Label> {
    self.rows.get(&rev)
  }

  fn insert(&mut self, rev: u64, label: Label) {
    self.rows.insert(rev, label);
    self.order.push_back(rev);
    if self.order.len() > LIMIT
      && let Some(old) = self.order.pop_front()
    {
      self.rows.remove(&old);
    }
  }
}

impl History {
  // Each document has a single outstanding batch. A reload discards its
  // ticket, even if the new document has the same ID and revision numbers.
  pub(in crate::review::drafts::cut) fn request_labels(
    &self,
    id: &str,
    rows: Range<usize>,
    entity: &Entity<Review>,
    cx: &App,
  ) {
    if self.labels.pending.borrow().is_some() {
      return;
    }
    let targets: Vec<_> = rows
      .filter_map(|i| self.revisions.get(self.revisions.len().checked_sub(i + 1)?))
      .filter(|r| !self.labels.rows.contains_key(&r.revision))
      .take(BATCH)
      .map(|r| (r.revision, r.parent))
      .collect();
    if targets.is_empty() {
      return;
    }
    let ticket = Arc::new(());
    self.labels.pending.replace(Some(ticket.clone()));
    let name = id.to_owned();
    let sequence = name.clone();
    let file = self.path.clone();
    let task = cx.background_spawn(async move {
      let db = open(&file, false).ok();
      targets
        .into_iter()
        .map(|(n, parent)| {
          let result = db
            .as_ref()
            .and_then(|db| Difference::read(db, &name, n, parent).ok());
          let label = result.map(Label::from).unwrap_or_else(|| Label {
            title: "Changes unavailable".into(),
            details: "Could not read these revisions.".into(),
          });
          (n, label)
        })
        .collect::<Vec<_>>()
    });
    let entity = entity.downgrade();
    cx.spawn(async move |cx| {
      let loaded = task.await;
      let _ = entity.update(cx, |view, cx| {
        let Some(h) = view.drafts.book.files.get_mut(&sequence) else {
          return;
        };
        if !h
          .labels
          .pending
          .borrow()
          .as_ref()
          .is_some_and(|t| Arc::ptr_eq(t, &ticket))
        {
          return;
        }
        h.labels.pending.take();
        for (revision, label) in loaded {
          h.labels.insert(revision, label);
        }
        if view.tape.sequence_id.as_ref() == Some(&sequence) {
          cx.notify();
        }
      });
    })
    .detach();
  }
}
