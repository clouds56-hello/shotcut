//! Shot conversations stay in the same inspector as image and history.
//! The timeline and list navigate. Only the composer and resolution
//! controls write to the shared project.
use super::*;
use crate::review::discussion::{Filter, SendState, Target};
use review_core::{ReviewPoint, ShotSide};
use review_store::{Actor, MessageKind, ThreadHead, ThreadMessage};
use uuid::Uuid;

mod composer;

fn actor(who: Actor) -> &'static str {
  match who {
    Actor::Human => "Reviewer",
    Actor::Agent => "Agent",
  }
}

fn subject(name: &str, p: &ReviewPoint) -> String {
  match p.side {
    ShotSide::Outgoing => format!("Outgoing · {name}"),
    ShotSide::Incoming => format!("Incoming · {name}"),
    ShotSide::Single => name.to_owned(),
  }
}

fn layer(p: &ReviewPoint) -> Option<String> {
  p.layer
    .as_ref()
    .map(|l| format!("{} / {}", l.scene, l.layer))
}

fn message(msg: &ThreadMessage) -> Div {
  let who = actor(msg.actor);
  let shade = if msg.actor == Actor::Agent {
    BLUE
  } else {
    MINT
  };
  let event = match msg.kind {
    MessageKind::Resolve => Some("resolved"),
    MessageKind::Reopen => Some("reopened"),
    _ => None,
  };
  if let Some(verb) = event {
    return row()
      .flex_none()
      .gap_1()
      .child(
        if msg.kind == MessageKind::Resolve {
          Icon::Check
        } else {
          Icon::Undo
        }
        .draw(SOFT, 14.),
      )
      .child(txt(format!("{who} {verb}"), SOFT, 11.));
  }
  column()
    .flex_none()
    .gap_1()
    .child(row().gap_1().child(strong(who, shade, 11.)).child(txt(
      format!("·  {}", msg.version),
      DIM,
      10.,
    )))
    .child(detail(msg.text.clone()).text_color(rgb(TEXT)))
}

impl Review {
  fn comment_action(
    &self,
    cx: &mut Context<Self>,
    key: &'static str,
    glyph: Icon,
    label: impl Into<SharedString>,
    enabled: bool,
    action: impl 'static + Fn(&mut Self, &mut Window, &mut Context<Self>),
  ) -> Div {
    let button = icon(key, glyph, label, false).size(px(26.));
    let button = if enabled {
      button.on_click(cx.listener(move |v, _, w, c| {
        action(v, w, c);
        c.notify();
      }))
    } else {
      button.opacity(0.38).cursor_default()
    };
    self.trace_control(key, div().flex_none().child(button))
  }

  pub(in crate::ui) fn comments_button(&self, width: f32, cx: &mut Context<Self>) -> Div {
    let count = self.model.info.as_ref().map_or(0, |i| i.discussion.open);
    let open = self.reading_comments();
    let draft = self.comments.draft.is_some();
    let tooltip = format!(
      "{} comments · {count} open{}    New at picture    C",
      if open { "Close" } else { "Show" },
      if draft { " · Unsent text" } else { "" }
    );
    let label = if count > 999 {
      "999+".to_owned()
    } else {
      count.to_string()
    };
    let button = clickable("comments", tooltip)
      .h(px(30.))
      .px_1()
      .gap(px(4.))
      .flex_none()
      .rounded(px(5.))
      .when(open, |el| el.bg(rgb(SELECTED)))
      .hover(|el| el.bg(rgb(HOVER)))
      .child(Icon::Comment.draw(if open { MINT } else { SOFT }, 17.))
      .when(count > 0 && width >= 750., |el| {
        el.child(strong(label, if open { MINT } else { TEXT }, 11.))
      })
      .when(draft || count > 0 && width < 750., |el| {
        el.child(
          div()
            .size(px(5.))
            .rounded_full()
            .bg(rgb(if draft { AMBER } else { MINT })),
        )
      })
      .on_click(
        cx.listener(move |v, _, w, c| v.apply(Action::CommentsPanel { open: !open }, w, c)),
      );
    self.trace_control("comments", div().flex_none().child(button))
  }

  fn comments_header(&self, cx: &mut Context<Self>) -> Div {
    let state = &self.comments;
    let reading = state.inbox.location.selected.is_some();
    let composing = state.composing();
    let title = if reading {
      state
        .detail()
        .map(|head| head.subject.shot_name.clone())
        .unwrap_or_else(|| "Discussion".to_owned())
    } else if composing {
      "New comment".to_owned()
    } else {
      "Comments".to_owned()
    };
    let mut head = row()
      .h(px(43.))
      .flex_none()
      .px_2()
      .gap(px(4.))
      .border_b_1()
      .border_color(rgb(EDGE));
    if reading {
      head = head.child(self.comment_action(
        cx,
        "comments-back",
        Icon::Back,
        "All discussions",
        !state.busy(),
        |v, _, _| v.comments.select(None),
      ));
    } else {
      head = head.child(Icon::Comment.draw(MINT, 16.));
    }
    head = head.child(strong(title, TEXT, 13.)).child(space());
    if state.busy() {
      head = head.child(txt("Saving…", MINT, 11.));
    } else if composing {
      head = head.child(self.comment_action(
        cx,
        "discard-comment",
        Icon::Trash,
        "Discard this unsent message",
        true,
        Self::cancel_comment,
      ));
    } else if state.draft.is_some() {
      head = head.child(self.comment_action(
        cx,
        "continue-comment",
        Icon::Reply,
        "Continue writing    C",
        true,
        Self::continue_comment,
      ));
    } else {
      let available =
        self.model.info.is_some() && self.model.source.is_none() && !self.model.reference_only();
      let hint = if available {
        "New comment on working picture    C"
      } else {
        "Open a working sequence to comment"
      };
      head = head.child(self.comment_action(
        cx,
        "new-comment",
        Icon::AddComment,
        hint,
        available,
        |v, w, c| v.new_comment(false, w, c),
      ));
    }
    head.child(self.comment_action(
      cx,
      "close-comments",
      Icon::Close,
      "Close comments",
      true,
      |v, w, c| v.apply(Action::CommentsPanel { open: false }, w, c),
    ))
  }

  fn thread_row(
    &self,
    head: &ThreadHead,
    current: Option<&ReviewPoint>,
    cx: &mut Context<Self>,
  ) -> Div {
    let saved = &head.subject;
    let id = head.id;
    let name = subject(&saved.shot_name, &saved.point);
    let time = elapsed(current.unwrap_or(&saved.point).at);
    let body = head
      .preview
      .split_whitespace()
      .collect::<Vec<_>>()
      .join(" ");
    let mut meta = row()
      .gap_1()
      .w_full()
      .child(txt(
        actor(head.author),
        if head.author == Actor::Human {
          MINT
        } else {
          BLUE
        },
        11.,
      ))
      .child(txt(saved.sequence_name.clone(), DIM, 11.));
    if current.is_none() {
      meta = meta
        .child(space())
        .child(txt("Off cut", AMBER, 10.).flex_none());
    } else if head.version > 1 {
      meta = meta
        .child(space())
        .child(txt(format!("{} events", head.version), DIM, 10.).flex_none());
    }
    let item = column()
      .w_full()
      .gap_1()
      .child(
        row()
          .gap_1()
          .child(mono(time.clone(), SOFT, 11.).flex_none())
          .child(strong(name.clone(), TEXT, 12.))
          .when(head.resolved, |el| {
            el.child(space()).child(Icon::Check.draw(MINT, 14.))
          }),
      )
      .child(txt(body.clone(), SOFT, 12.))
      .child(meta);
    self.trace_control(
      format!("thread-{id}"),
      div().flex_none().child(
        clickable(
          SharedString::from(format!("comment-{id}")),
          format!("{name} · {time}    {body}"),
        )
        .w_full()
        .p_2()
        .rounded(px(5.))
        .bg(rgb(RAISED))
        .hover(|el| el.bg(rgb(HOVER)))
        .child(item)
        .on_click(cx.listener(move |v, _, w, c| v.apply(Action::ShowThread { id }, w, c))),
      ),
    )
  }

  fn pagination(&self, cx: &mut Context<Self>) -> Option<Div> {
    let inbox = &self.comments.inbox;
    let selected = inbox.location.selected.is_some();
    let index = if selected {
      inbox.location.messages.len()
    } else {
      inbox.location.list.len()
    };
    if index == 0 && inbox.page.next.is_none() {
      return None;
    }
    let mut bar = row()
      .px_2()
      .flex_none()
      .border_t_1()
      .border_color(rgb(EDGE))
      .h(px(30.));
    for older in [false, true] {
      if older {
        bar = bar
          .child(space())
          .child(txt(format!("Page {}", index + 1), SOFT, 11.))
          .child(space());
      }
      let enabled = if older {
        inbox.page.next.is_some()
      } else {
        index > 0
      };
      let (key, glyph, title) = if older {
        ("comments-older", Icon::StepForward, "Older messages")
      } else {
        ("comments-newer", Icon::StepBack, "More recent messages")
      };
      bar = bar.child(
        self.comment_action(cx, key, glyph, title, enabled, move |v, _, _| {
          v.comments.inbox.older(older);
          v.comments.scroll = Default::default();
          v.comments.list_scroll = Default::default();
        }),
      );
    }
    Some(bar)
  }

  fn discussions(&self, cx: &mut Context<Self>) -> Div {
    let inbox = &self.comments.inbox;
    let filter = inbox.location.filter;
    let mut tabs = row().h(px(36.)).px_2().gap(px(3.)).flex_none();
    for (kind, label) in [
      (Filter::Open, "Open"),
      (Filter::Resolved, "Resolved"),
      (Filter::All, "All"),
    ] {
      let selected = filter == kind;
      tabs = tabs.child(
        clickable(label, format!("Show {} comments", label.to_lowercase()))
          .px(px(7.))
          .h(px(23.))
          .rounded(px(5.))
          .when(selected, |el| el.bg(rgb(SELECTED)))
          .hover(|s| s.bg(rgb(HOVER)))
          .child(strong(label, if selected { MINT } else { SOFT }, 11.))
          .on_click(cx.listener(move |v, _, _, c| {
            v.comments.inbox.filter(kind);
            v.comments.list_scroll = Default::default();
            c.notify();
          })),
      );
    }
    let mut list = column()
      .flex_1()
      .px_2()
      .pb_2()
      .gap(px(6.))
      .id("comments-list")
      .track_scroll(&self.comments.list_scroll)
      .overflow_y_scroll();
    for row in &inbox.page.items {
      list = list.child(self.thread_row(&row.head, row.current.as_ref().ok(), cx));
    }
    if inbox.page.items.is_empty() && inbox.error.is_none() {
      let text = if inbox.loading() {
        "Reading comments…"
      } else if filter == Filter::Resolved {
        "No resolved comments."
      } else {
        "Press C on a picture to start a discussion."
      };
      list = list.child(detail(text).p_2());
    }
    column()
      .flex_1()
      .child(tabs)
      .child(list)
      .children(self.pagination(cx))
  }

  fn comment_navigation(
    &self,
    id: Uuid,
    current: Option<&ReviewPoint>,
    cx: &mut Context<Self>,
  ) -> Div {
    let target = current.cloned();
    let comparing = matches!(self.model.reference.as_ref().map(|r|&r.source),Some(crate::model::ReferenceSource::Thread{id:open,..}) if *open==id);
    row()
      .flex_none()
      .gap(px(4.))
      .child(self.comment_action(
        cx,
        "visit-comment",
        Icon::Shot,
        if target.is_some() {
          "Go to this picture in the working cut"
        } else {
          "This picture is missing from the working cut"
        },
        target.is_some(),
        move |v, w, c| {
          if let Some(point) = &target {
            v.apply(
              Action::VisitPoint {
                point: Box::new(point.clone()),
              },
              w,
              c,
            );
          }
        },
      ))
      .child(self.comment_action(
        cx,
        "compare-comment",
        Icon::Compare,
        if comparing {
          "Leave comparison    B"
        } else {
          "Open the original comment picture beside the working cut"
        },
        !self.versions.busy(),
        move |v, w, c| {
          v.apply(
            if comparing {
              Action::Compare { revision: None }
            } else {
              Action::CompareThread { id }
            },
            w,
            c,
          )
        },
      ))
  }

  fn conversation(&self, cx: &mut Context<Self>) -> Div {
    let comments = &self.comments;
    let Some(thread) = &comments.inbox.page.detail else {
      return column().flex_1().child(
        detail(if comments.inbox.loading() {
          "Reading discussion…"
        } else {
          "Discussion unavailable"
        })
        .p_2(),
      );
    };
    let head = &thread.item.head;
    let saved = &head.subject;
    let p = &saved.point;
    let current = thread.item.current.as_ref().ok();
    let mut strip = row()
      .h(px(32.))
      .px_2()
      .flex_none()
      .child(mono(elapsed(p.at), MINT, 11.))
      .child(space())
      .child(self.comment_navigation(head.id, current, cx));
    if !comments.composing() && !head.resolved && comments.draft.is_none() {
      strip = strip.child(self.comment_action(
        cx,
        "reply-comment",
        Icon::Reply,
        "Reply to this discussion",
        !comments.busy(),
        Self::reply_comment,
      ));
    }
    if !comments.composing() || head.resolved {
      let (glyph, title) = if head.resolved {
        (Icon::Undo, "Reopen this discussion")
      } else {
        (Icon::Check, "Mark this discussion resolved")
      };
      strip = strip.child(self.comment_action(
        cx,
        "resolve-comment",
        glyph,
        title,
        !comments.busy(),
        |v, _, _| v.resolve_comment(),
      ));
    }
    let mut body = column()
      .px_3()
      .py_2()
      .flex_1()
      .gap_2()
      .id("discussion-messages")
      .track_scroll(&comments.scroll)
      .overflow_y_scroll();
    let mut identity = column()
      .gap_1()
      .flex_none()
      .when(p.side != ShotSide::Single, |el| {
        el.child(strong(
          if p.side == ShotSide::Outgoing {
            "Outgoing shot"
          } else {
            "Incoming shot"
          },
          TEXT,
          12.,
        ))
      })
      .child(txt(saved.sequence_name.clone(), SOFT, 11.))
      .when_some(layer(p), |el, label| el.child(txt(label, BLUE, 11.)));
    if head.resolved {
      identity = identity.child(txt("Resolved", MINT, 11.));
    }
    if let Err(error) = &thread.item.current {
      identity = identity.child(detail(format!("Saved cut only · {error}")).text_color(rgb(AMBER)));
    } else if let Some(now) = current
      && p.at != now.at
    {
      identity = identity.child(txt(format!("Now at {}", elapsed(now.at)), MINT, 11.));
    }
    if head.changed > 0 {
      identity = identity.child(txt(
        format!(
          "{} unpublished change{}",
          head.changed,
          if head.changed == 1 { "" } else { "s" }
        ),
        SOFT,
        11.,
      ));
    }
    body = body.child(identity.border_b_1().border_color(rgb(EDGE)).pb_2());
    if let Some(first) = &thread.first {
      body = body.child(message(first)).when(
        thread.messages.first().is_some_and(|msg| msg.version > 2),
        |el| el.child(txt("See older pages for earlier replies", DIM, 11.).flex_none()),
      );
    }
    for item in &thread.messages {
      body = body.child(message(item));
    }
    column()
      .flex_1()
      .child(strip)
      .child(body)
      .children(self.pagination(cx))
  }

  pub(super) fn comments_panel(&self, cx: &mut Context<Self>) -> Div {
    let state = &self.comments;
    let mut panel = column().flex_1().child(self.comments_header(cx));
    if self.model.info.is_none() {
      return panel.child(detail("Reconnect the project to read and share comments.").p_3());
    }
    if let Some(error) = state
      .error
      .as_ref()
      .or(state.inbox.error.as_ref())
      .or(state.inbox.mark_error.as_ref())
    {
      panel = panel.child(
        row()
          .px_2()
          .gap_1()
          .flex_none()
          .child(detail(error.clone()).text_color(rgb(AMBER)).flex_1())
          .child(self.comment_action(
            cx,
            "comments-retry",
            Icon::Refresh,
            "Refresh discussions",
            true,
            |v, _, _| {
              v.comments.error = None;
              v.comments.inbox.invalidate();
            },
          )),
      );
    }
    if state.inbox.location.selected.is_some() {
      panel = panel.child(self.conversation(cx));
    } else if !state.composing() {
      panel = panel.child(self.discussions(cx));
    }
    if state.composing() {
      panel = panel.child(self.composer(cx));
    }
    panel
  }
}
