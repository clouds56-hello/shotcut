//! Discussion state has its own navigation, draft and write result.
//! A new comment is anchored to the painted working picture. Posting it
//! never mutates the edit graph or moves the live playhead.
use super::*;
use crate::{
  job::Job,
  ui::field::{Event, Field},
};
use gpui::{AppContext, Entity};
use review_core::{Id, PointRequest, Project, ReviewLayer, ReviewPoint};
use review_store::{Actor, COMMENT_CHARS, History, Origin, RenderSource, ThreadChange, ThreadHead};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};
use uuid::Uuid;

mod read;
pub use read::{Filter, Inbox, Location, Mark};

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Target {
  Picture {
    token: Uuid,
    generation: i64,
    base: Uuid,
    dirty: bool,
    changed_view: bool,
    point: Box<ReviewPoint>,
    name: String,
  },
  Reply {
    id: Uuid,
    version: i64,
  },
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Writing {
  pub target: Target,
  pub text: String,
}

/// Unsent text belongs to a private working document. A different
/// working file on the same project cannot submit it by accident.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Parked {
  project: Uuid,
  location: Location,
  draft: Writing,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reading {
  #[serde(default)]
  parked: BTreeMap<Uuid, Parked>,
  #[serde(default)]
  previous: Option<(Panel, bool)>,
  pub location: Location,
  pub draft: Option<Writing>,
}

impl Reading {
  pub fn unsent(&self) -> bool {
    self.draft.is_some() || !self.parked.is_empty()
  }
}

#[derive(Default)]
pub struct Comments {
  parked: BTreeMap<Uuid, Parked>,
  previous: Option<(Panel, bool)>,
  pub inbox: Inbox,
  pub draft: Option<Writing>,
  pub input: Option<Entity<Field>>,
  captured: Option<Arc<Project>>,
  posting: Option<Job<ThreadHead>>,
  sending_text: bool,
  pub error: Option<String>,
  pub discard: bool,
  pub scroll: gpui::ScrollHandle,
  pub list_scroll: gpui::ScrollHandle,
}

impl Comments {
  pub fn resume(&self) -> Reading {
    Reading {
      parked: self.parked.clone(),
      previous: self.previous,
      location: self.inbox.location.clone(),
      draft: self.draft.clone(),
    }
  }

  pub fn restore(&mut self, reading: Reading, m: &Model) {
    self.parked = reading.parked;
    self.previous = reading
      .previous
      .filter(|(panel, _)| *panel != Panel::Comments);
    self.inbox.location = reading.location;
    self.draft = reading.draft;
    if let Some(Writing {
      target: Target::Picture {
        token, base, point, ..
      },
      ..
    }) = &self.draft
      && *token == m.status.token
      && *base == m.status.base
      && m
        .project
        .review_point(&point.request())
        .is_ok_and(|p| p == **point)
    {
      self.captured = Some(m.project.clone());
    }
  }

  pub(super) fn switch_from(&mut self, prior: &mut Comments, old: &Model, m: &Model) {
    let mut parked = std::mem::take(&mut prior.parked);
    if let Some(draft) = prior.draft.take() {
      parked.insert(
        old.status.id,
        Parked {
          project: old.status.project,
          location: prior.inbox.location.clone(),
          draft,
        },
      );
    }
    if let Some(entry) = parked.remove(&m.status.id)
      && entry.project == m.status.project
    {
      self.restore(
        Reading {
          parked,
          location: entry.location,
          draft: Some(entry.draft),
          previous: None,
        },
        m,
      );
    } else {
      self.parked = parked;
    }
  }

  pub fn busy(&self) -> bool {
    self.posting.is_some()
  }

  pub fn detail(&self) -> Option<&ThreadHead> {
    Some(&self.inbox.page.detail.as_ref()?.item.head)
  }

  pub fn composing(&self) -> bool {
    self
      .draft
      .as_ref()
      .is_some_and(|draft| match &draft.target {
        Target::Picture { .. } => self.inbox.location.selected.is_none(),
        Target::Reply { id, .. } => Some(*id) == self.inbox.location.selected,
      })
  }

  pub fn select(&mut self, id: Option<Uuid>) {
    self.inbox.select(id);
    self.scroll = Default::default();
    self.discard = false;
    self.error = None;
  }

  pub fn forget(&mut self) {
    self.input = None;
    self.draft = None;
    self.captured = None;
    self.discard = false;
    self.error = None;
  }

  pub fn send_state(&self, m: &Model) -> SendState {
    let Some(draft) = &self.draft else {
      return SendState::Unavailable;
    };
    if self.busy() || m.info.is_none() || !self.composing() {
      return SendState::Unavailable;
    }
    match &draft.target {
      Target::Picture { .. } if self.captured.is_none() => SendState::Missing,
      Target::Picture { token, .. } if *token != m.status.token => SendState::Earlier,
      Target::Reply { id, version } => {
        let Some(head) = self.detail().filter(|h| h.id == *id) else {
          return SendState::Unavailable;
        };
        if head.resolved {
          return SendState::Resolved;
        }
        if !self.inbox.location.messages.is_empty() || head.version != *version {
          return SendState::Changed;
        }
        SendState::Ready
      }
      _ => SendState::Ready,
    }
  }

  pub fn status(&self, m: &Model, open: bool) -> Value {
    let inbox = &self.inbox;
    let detail = inbox.page.detail.as_ref();
    json!({
      "open":open,
      "counts":m.info.as_ref().map(|info|info.discussion),
      "markers":inbox.marks.len(),
      "filter":inbox.location.filter,
      "selected":inbox.location.selected,
      "listing":inbox.page.items.iter().map(|i|i.head.id).collect::<Vec<_>>(),
      "version":self.detail().map(|h|h.version),
      "resolved":self.detail().map(|h|h.resolved),
      "current":detail.and_then(|d|d.item.current.as_ref().ok()),
      "messages":detail.map(|d|d.messages.iter().map(|msg|msg.version).collect::<Vec<_>>()),
      "older":inbox.page.next.is_some(),
      "reading":inbox.loading(),
      "posting":self.busy(),
      "composing":self.composing(),
      "draft":self.draft.is_some(),
      "send":self.send_state(m),
      "error":self.error.as_ref().or(inbox.error.as_ref()).or(inbox.mark_error.as_ref()),
    })
  }
}

#[derive(Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SendState {
  Ready,
  Earlier,
  Missing,
  Changed,
  Resolved,
  Unavailable,
}

impl Review {
  pub fn reading_comments(&self) -> bool {
    self.inspector_visible() && self.active_panel() == Panel::Comments
  }

  pub fn show_comments(&mut self, open: bool) {
    if open {
      self.reveal_editor();
      if self.panel != Panel::Comments {
        self.comments.previous = Some((self.panel, self.show_inspector));
      }
      self.panel = Panel::Comments;
      self.show_inspector = true;
    } else if self.panel == Panel::Comments {
      (self.panel, self.show_inspector) = self
        .comments
        .previous
        .take()
        .unwrap_or((Panel::Picture, true));
    }
  }

  pub fn comment_focused(&self, window: &Window, cx: &gpui::App) -> bool {
    self.reading_comments()
      && self.comments.composing()
      && self
        .comments
        .input
        .as_ref()
        .is_some_and(|f| f.read(cx).focus.is_focused(window))
  }

  pub fn focus_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if let Some(field) = &self.comments.input {
      let focus = field.read(cx).focus.clone();
      // A mouse down outside the field also queues a blur. Return the
      // cursor after that event when the same click chose a new anchor.
      cx.defer_in(window, move |v, w, c| {
        if v.reading_comments()
          && v.comments.composing()
          && v
            .comments
            .input
            .as_ref()
            .is_some_and(|f| f.read(c).focus == focus)
        {
          w.focus(&focus, c);
        }
      });
      return;
    }
    let Some(draft) = self.comments.draft.as_ref() else {
      return;
    };
    let field = cx.new(|cx| Field::comment(draft.text.clone(), window, cx));
    cx.subscribe_in(&field, window, |v, f, event, w, c| {
      if v.comments.input.as_ref() != Some(f) {
        return;
      }
      match event {
        Event::Change => {
          if let Some(draft) = v.comments.draft.as_mut() {
            draft.text = f.read(c).text().to_owned();
            v.comments.discard = false;
          }
        }
        Event::Submit => v.send_comment(false, w, c),
        Event::Cancel | Event::Blur => v.leave_comment(w, c),
      }
      c.notify();
    })
    .detach();
    self.comments.input = Some(field);
  }

  pub(super) fn leave_comment(&self, window: &mut Window, cx: &mut Context<Self>) {
    if self
      .comments
      .input
      .as_ref()
      .is_some_and(|f| f.read(cx).focus.is_focused(window))
      && let Some(focus) = &self.focus
    {
      window.focus(focus, cx);
    }
  }

  pub fn continue_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(draft) = self.comments.draft.as_ref() else {
      return;
    };
    let id = match draft.target {
      Target::Picture { .. } => None,
      Target::Reply { id, .. } => Some(id),
    };
    self.show_comments(true);
    if !self.comments.composing() {
      self.comments.select(id);
    }
    self.focus_comment(window, cx);
    cx.notify();
  }

  pub fn new_comment(&mut self, layer: bool, window: &mut Window, cx: &mut Context<Self>) {
    if self.comments.busy() {
      return;
    }
    if self.comments.draft.is_some() {
      self.continue_comment(window, cx);
      return;
    }
    self.show_comments(true);
    self.comments.select(None);
    self.pin_comment(layer, window, cx);
  }

  pub fn pin_comment(&mut self, layer: bool, window: &mut Window, cx: &mut Context<Self>) {
    match self.comment_target(layer) {
      Ok((target, at)) => {
        self.transport.stop();
        self.pending_steps = 0;
        self.model.seek(at);
        self.model.follow_playhead();
        self.layout.view = self.model.viewport;
        self
          .preview
          .request(&self.model, crate::preview::FrameChange::Continue, false);
        self.comments.captured = Some(self.model.project.clone());
        self.comments.error = None;
        self.comments.discard = false;
        if let Some(draft) = &mut self.comments.draft {
          draft.target = target;
        } else {
          self.comments.draft = Some(Writing {
            target,
            text: String::new(),
          });
        }
        self.focus_comment(window, cx);
      }
      Err(e) => self.comments.error = Some(e.to_string()),
    }
    cx.notify();
  }

  fn comment_target(&self, layer: bool) -> Result<(Target, Time)> {
    let m = &self.model;
    ensure!(m.info.is_some(), "Reconnect the project to leave a comment");
    ensure!(
      m.source.is_none() && !m.reference_only(),
      "Open a working sequence to comment on a shot"
    );
    let at = self
      .preview
      .displayed_slot(m)
      .context("Wait for a picture in the working monitor")?;
    let sequence = m.sequence.clone().context("Choose a sequence first")?;
    let incoming = m.project.cut_at(&sequence, at)?;
    let placement = m
      .inspect_outgoing
      .as_ref()
      .filter(|id| {
        incoming
          .transition_at(at)
          .is_some_and(|(t, _)| &t.from == *id)
      })
      .cloned();
    let layer = if layer {
      let (scene, layer) = m.selected_part().context("Select a layer in this shot")?;
      Some(ReviewLayer {
        scene: scene.clone(),
        layer: layer.clone(),
        via: Some(vec![]),
        post: None,
      })
    } else {
      None
    };
    let point = m.project.review_point(&PointRequest {
      sequence,
      placement,
      at,
      layer,
    })?;
    let name = m.project.get(&point.shot)?.name.clone();
    Ok((
      Target::Picture {
        token: m.status.token,
        base: m.status.base,
        generation: m.status.generation,
        dirty: m.status.dirty,
        changed_view: m.mode != model::Mode::Camera || m.visibility != model::Visibility::default(),
        point: Box::new(point),
        name,
      },
      at,
    ))
  }

  pub fn reply_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if self.comments.busy() {
      return;
    }
    if self.comments.draft.is_some() {
      self.continue_comment(window, cx);
      return;
    }
    if let Some(head) = self.comments.detail().filter(|h| !h.resolved) {
      let target = Target::Reply {
        id: head.id,
        version: head.version,
      };
      if self.comments.inbox.location.messages.is_empty() {
        self.comments.scroll.scroll_to_bottom();
      }
      self.comments.draft = Some(Writing {
        target,
        text: String::new(),
      });
      self.comments.error = None;
      self.focus_comment(window, cx);
      cx.notify();
    }
  }

  pub fn update_reply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if !self.comments.inbox.location.messages.is_empty() {
      let id = self.comments.inbox.location.selected;
      self.comments.select(id);
    } else if let Some((current, now)) = self.comments.detail().map(|h| (h.id, h.version))
      && let Some(Writing {
        target: Target::Reply { id, version },
        ..
      }) = &mut self.comments.draft
      && *id == current
    {
      *version = now;
      self.comments.scroll.scroll_to_bottom();
      self.comments.error = None;
      self.focus_comment(window, cx);
    }
    cx.notify();
  }

  pub fn cancel_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if self.comments.busy() {
      return;
    }
    if self.comments.discard
      || self
        .comments
        .draft
        .as_ref()
        .is_none_or(|d| d.text.is_empty())
    {
      self.leave_comment(window, cx);
      self.comments.forget();
    } else {
      self.comments.discard = true;
    }
    cx.notify();
  }

  pub fn send_comment(&mut self, earlier: bool, window: &mut Window, cx: &mut Context<Self>) {
    let state = self.comments.send_state(&self.model);
    if state != SendState::Ready && !(state == SendState::Earlier && earlier) {
      return;
    }
    let Some(history) = self.model.history.clone() else {
      return;
    };
    let Some(draft) = &self.comments.draft else {
      return;
    };
    if self.comments.discard
      || self
        .comments
        .input
        .as_ref()
        .is_some_and(|f| f.read(cx).marked() || f.read(cx).refused())
    {
      return;
    }
    let text = draft.text.trim().to_owned();
    if text.is_empty() || text.chars().count() > COMMENT_CHARS {
      return;
    }
    let job = match &draft.target {
      Target::Picture {
        token, base, point, ..
      } => {
        let Some(project) = self.comments.captured.clone() else {
          return;
        };
        let (project_id, base, token) = (self.model.status.project, *base, *token);
        let request = point.request();
        let work = self.work.clone();
        Job::start(move || {
          // A concurrent edit can reach disk before the watcher has read it.
          if !earlier {
            ensure!(
              work.status()?.token == token,
              "The working cut changed. Check the pinned picture before posting."
            );
          }
          let source = RenderSource {
            project_id,
            base,
            project: (*project).clone(),
          };
          Ok(history.comment(
            &source,
            &Origin::Working { token },
            &request,
            Actor::Human,
            &text,
          )?)
        })
      }
      Target::Reply { id, version } => {
        let (id, version) = (*id, *version);
        Job::start(move || {
          Ok(history.change_thread(id, version, Actor::Human, ThreadChange::Reply(text))?)
        })
      }
    };
    self.leave_comment(window, cx);
    self.comments.sending_text = true;
    self.comments.posting = Some(job);
    self.comments.error = None;
    cx.notify();
  }

  pub fn resolve_comment(&mut self) {
    if self.comments.busy() || self.model.info.is_none() {
      return;
    }
    let Some(history) = self.model.history.clone() else {
      return;
    };
    let Some(head) = self.comments.detail() else {
      return;
    };
    let (id, version) = (head.id, head.version);
    let change = if head.resolved {
      ThreadChange::Reopen
    } else {
      ThreadChange::Resolve
    };
    self.comments.sending_text = false;
    self.comments.posting = Some(Job::start(move || {
      Ok(history.change_thread(id, version, Actor::Human, change)?)
    }));
    self.comments.error = None;
  }

  pub(super) fn poll_comments(&mut self) -> bool {
    let open = self.reading_comments();
    let comments = &mut self.comments;
    let mut changed = false;
    if let Some(result) = Job::take(&mut comments.posting) {
      changed = true;
      comments.inbox.invalidate();
      match result {
        Ok(head) => {
          if comments.sending_text {
            comments.forget();
          }
          comments.select(Some(head.id));
        }
        Err(error) => {
          comments.error = Some(
            if matches!(
              error.downcast_ref::<review_store::Error>(),
              Some(review_store::Error::ThreadChanged { .. })
            ) {
              "Another message arrived. Review it before trying again.".into()
            } else {
              format!("Could not save · {error}")
            },
          )
        }
      }
    }
    let before = comments.detail().map(|h| (h.id, h.version));
    let at_end = f32::from(comments.scroll.max_offset().y + comments.scroll.offset().y).abs() < 3.;
    changed |= comments.inbox.poll(&self.model, open);
    if let Some(head) = comments.detail()
      && before != Some((head.id, head.version))
      && comments.inbox.location.messages.is_empty()
      && (at_end || before.is_none())
      && head.version > 1
    {
      comments.scroll.scroll_to_bottom();
    }
    changed
  }
}
