//! Timeline markers are independent of list filters, page size and scroll.
//! Read only the thread being inspected, and keep the previous page visible
//! when an agent appends a message. Reads never replace a person's draft.
use super::*;
use review_store::{Conversation, ThreadMessage};

const TOPICS: usize = 24;
const MESSAGES: usize = 12;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Filter {
  #[default]
  Open,
  Resolved,
  All,
}

#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Location {
  pub filter: Filter,
  pub selected: Option<Uuid>,
  pub list: Vec<i64>,
  pub messages: Vec<i64>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
  project: Uuid,
  token: Uuid,
  latest: i64,
}

pub struct Item {
  pub head: ThreadHead,
  pub current: Result<ReviewPoint, String>,
}

impl Item {
  fn new(head: ThreadHead, p: &Project) -> Self {
    let target = &head.subject.point;
    let current = target.locate(p).map_err(|e| {
      if p.sequence(&target.sequence).is_err() {
        "The sequence was removed.".to_owned()
      } else if p.placement(&target.sequence, &target.placement).is_err() {
        "The shot was removed from the sequence.".to_owned()
      } else if let review_core::Error::Invalid { message, .. } = e {
        message
      } else {
        e.to_string()
      }
    });
    Self { head, current }
  }
}

pub struct Detail {
  pub item: Item,
  pub first: Option<ThreadMessage>,
  pub messages: Vec<ThreadMessage>,
}

#[derive(Default)]
pub struct Page {
  pub items: Vec<Item>,
  pub detail: Option<Detail>,
  pub next: Option<i64>,
}

impl Page {
  fn read(
    history: &History,
    project_id: Uuid,
    project: &Project,
    location: &Location,
  ) -> Result<Self> {
    if let Some(id) = location.selected {
      let Conversation {
        head,
        messages,
        next,
      } = history.thread(id, location.messages.last().copied(), MESSAGES)?;
      ensure!(
        head.subject.project == project_id,
        "The attached project changed"
      );
      let first = if next.is_some() {
        history.thread(id, Some(2), 1)?.messages.into_iter().next()
      } else {
        None
      };
      let detail = Detail {
        item: Item::new(head, project),
        first,
        messages,
      };
      Ok(Self {
        detail: Some(detail),
        next: next.filter(|&v| v > 2),
        ..Default::default()
      })
    } else {
      let resolved = match location.filter {
        Filter::Open => Some(false),
        Filter::Resolved => Some(true),
        Filter::All => None,
      };
      let page = history.threads(None, resolved, location.list.last().copied(), TOPICS)?;
      ensure!(page.project == project_id, "The attached project changed");
      Ok(Self {
        items: page
          .threads
          .into_iter()
          .map(|head| Item::new(head, project))
          .collect(),
        next: page.next,
        detail: None,
      })
    }
  }
}

pub struct Mark {
  pub id: Uuid,
  pub point: ReviewPoint,
}

/// At most one read per input at a time. If another change arrives during
/// a query, discard that response and start with the latest key.
struct Read<K, T> {
  request: Option<K>,
  job: Option<Job<T>>,
  response: Option<K>,
}

impl<K, T> Default for Read<K, T> {
  fn default() -> Self {
    Self {
      request: None,
      job: None,
      response: None,
    }
  }
}

impl<K: PartialEq, T: Send + 'static> Read<K, T> {
  fn poll(
    &mut self,
    key: K,
    read: impl FnOnce() -> Result<T> + Send + 'static,
  ) -> Option<Result<T>> {
    if let Some(reply) = Job::take(&mut self.job)
      && self.request.take().as_ref() == Some(&key)
    {
      self.response = Some(key);
      return Some(reply);
    }
    if self.job.is_none() && self.response.as_ref() != Some(&key) {
      self.request = Some(key);
      self.job = Some(Job::start(read));
    }
    None
  }

  fn invalidate(&mut self) {
    self.request = None;
    self.response = None;
  }
}

#[derive(Default)]
pub struct Inbox {
  pub location: Location,
  pub page: Page,
  pub marks: Vec<Mark>,
  pub error: Option<String>,
  pub mark_error: Option<String>,
  pages: Read<(Stamp, Location), Page>,
  anchors: Read<(Stamp, Id), Vec<Mark>>,
}

impl Inbox {
  pub fn invalidate(&mut self) {
    self.pages.invalidate();
    self.anchors.invalidate();
  }

  pub fn loading(&self) -> bool {
    self.pages.job.is_some()
  }

  pub fn select(&mut self, id: Option<Uuid>) {
    self.location.selected = id;
    self.location.messages.clear();
    self.reset_page();
  }

  pub fn filter(&mut self, filter: Filter) {
    self.location = Location {
      filter,
      ..Default::default()
    };
    self.reset_page();
  }

  pub fn older(&mut self, older: bool) {
    let cursors = if self.location.selected.is_some() {
      &mut self.location.messages
    } else {
      &mut self.location.list
    };
    if older {
      if let Some(before) = self.page.next {
        cursors.push(before);
      }
    } else {
      cursors.pop();
    }
    self.reset_page();
  }

  fn reset_page(&mut self) {
    self.page = Page::default();
    self.error = None;
    self.pages.invalidate();
  }

  pub fn poll(&mut self, m: &Model, open: bool) -> bool {
    let (Some(history), Some(info)) = (&m.history, &m.info) else {
      if self.anchors.response.is_some() || self.pages.response.is_some() {
        self.invalidate();
        self.marks.clear();
        self.page = Page::default();
        return true;
      }
      return false;
    };
    let stamp = Stamp {
      project: m.status.project,
      token: m.status.token,
      latest: info.discussion.latest,
    };
    let mut changed = false;
    if let Some(sequence) = m
      .sequence
      .as_ref()
      .filter(|_| !m.reference_only() && info.discussion.open > 0)
    {
      let key = (stamp, sequence.clone());
      if self
        .anchors
        .response
        .as_ref()
        .is_none_or(|(s, id)| s.token != stamp.token || id != sequence)
      {
        changed |= !self.marks.is_empty();
        self.marks.clear();
      }
      let db = history.clone();
      let project = m.project.clone();
      let sequence = sequence.clone();
      if let Some(response) = self.anchors.poll(key, move || {
        let entries = db.open_anchors(stamp.project, &sequence)?;
        let mut marks = entries
          .into_iter()
          .filter_map(|(id, p)| {
            Some(Mark {
              id,
              point: p.locate(&project).ok()?,
            })
          })
          .collect::<Vec<_>>();
        marks.sort_by_key(|mark| mark.point.at);
        Ok(marks)
      }) {
        changed = true;
        self.mark_error = response.as_ref().err().map(|e| e.to_string());
        self.marks = response.unwrap_or_default();
      }
    } else {
      changed |= !self.marks.is_empty();
      self.anchors.invalidate();
      self.marks.clear();
      self.mark_error = None;
    }
    if open {
      let key = (stamp, self.location.clone());
      let db = history.clone();
      let project = m.project.clone();
      let location = self.location.clone();
      if let Some(response) = self.pages.poll(key, move || {
        Page::read(&db, stamp.project, &project, &location)
      }) {
        changed = true;
        self.error = response.as_ref().err().map(|e| e.to_string());
        self.page = response.unwrap_or_default();
      }
    }
    changed
  }
}
