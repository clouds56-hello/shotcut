use super::*;
use review_store::COMMENT_CHARS;

impl Review {
  fn send_note(&self, earlier: bool, enabled: bool, cx: &mut Context<Self>) -> Div {
    if earlier {
      let name = "Post on saved picture";
      let button = clickable(
        "post-earlier",
        "Post on the picture captured before the latest edit",
      )
      .h(px(25.))
      .px_2()
      .rounded(px(4.))
      .bg(rgb(SELECTED))
      .child(strong(name, MINT, 11.));
      let button = if enabled {
        button.on_click(cx.listener(|v, _, w, c| v.send_comment(true, w, c)))
      } else {
        button.opacity(0.4).cursor_default()
      };
      return self.trace_control("post-earlier", div().flex_none().child(button));
    }
    self.comment_action(
      cx,
      "post-comment",
      Icon::Send,
      "Save comment to project    ⌘Enter",
      enabled,
      |v, w, c| v.send_comment(false, w, c),
    )
  }

  fn pin_row(&self, point: &ReviewPoint, cx: &mut Context<Self>) -> Div {
    let available = self.model.source.is_none() && !self.model.reference_only();
    let selected = self.model.selected_part().is_some();
    let with_layer = point.layer.is_some();
    let anchor = point.clone();
    let visit = clickable(
      "visit-pinned",
      "Find this shot in the working cut without changing the comment",
    )
    .gap_1()
    .px_1()
    .h(px(25.))
    .rounded(px(4.))
    .hover(|el| el.bg(rgb(HOVER)))
    .child(Icon::Shot.draw(MINT, 14.))
    .child(mono(elapsed(point.at), MINT, 11.))
    .on_click(cx.listener(move |v, _, w, c| {
      v.apply(
        Action::VisitPoint {
          point: Box::new(anchor.clone()),
        },
        w,
        c,
      );
      if v.error.is_none() {
        v.focus_comment(w, c);
      }
    }));
    row()
      .gap_1()
      .flex_none()
      .h(px(26.))
      .child(self.trace_control("visit-pinned", div().flex_none().child(visit)))
      .child(space())
      .when(selected || with_layer, |el| {
        el.child(self.comment_action(
          cx,
          "pin-layer",
          if with_layer { Icon::Shot } else { Icon::Layers },
          if with_layer {
            "Use the whole shot at the current picture"
          } else {
            "Attach the selected layer at the current picture"
          },
          available && !self.comments.busy(),
          move |v, w, c| v.pin_comment(!with_layer, w, c),
        ))
      })
      .child(self.comment_action(
        cx,
        "pin-current",
        Icon::Pin,
        "Move this comment to the current working picture",
        available && !self.comments.busy(),
        |v, w, c| v.pin_comment(false, w, c),
      ))
  }

  pub(super) fn composer(&self, cx: &mut Context<Self>) -> Div {
    let comments = &self.comments;
    let Some(draft) = comments.draft.as_ref() else {
      return column();
    };
    let field = comments.input.as_ref();
    let text = draft.text.trim();
    let count = text.chars().count();
    let refused = field.is_some_and(|f| f.read(cx).refused());
    let enabled = !refused
      && (1..=COMMENT_CHARS).contains(&count)
      && !field.is_some_and(|f| f.read(cx).marked());
    let state = comments.send_state(&self.model);
    let mut box_ = column()
      .p_2()
      .gap_1()
      .bg(rgb(HEADER))
      .border_t_1()
      .border_color(rgb(EDGE));
    let mut target = column().flex_none().gap(px(2.));
    let picture = matches!(&draft.target, Target::Picture { .. });
    if let Target::Picture {
      generation,
      name,
      point,
      dirty,
      changed_view,
      ..
    } = &draft.target
    {
      target = target
        .child(self.pin_row(point, cx))
        .child(strong(subject(name, point), TEXT, 12.))
        .when_some(layer(point), |el, label| el.child(txt(label, BLUE, 11.)))
        .child(txt(format!("Working snapshot {generation}"), SOFT, 11.));
      if *dirty {
        target = target.child(
          detail("Includes all unpublished edits.")
            .text_size(px(11.))
            .text_color(rgb(AMBER)),
        );
      }
      if *changed_view {
        target = target.child(
          detail("Others see the camera view without local overrides.")
            .text_size(px(11.))
            .text_color(rgb(AMBER)),
        );
      }
    }
    if state == SendState::Earlier {
      target = target.child(
        detail("The working cut changed. Keep this picture or pin the current one.")
          .text_color(rgb(AMBER))
          .text_size(px(11.)),
      );
    } else if state == SendState::Missing {
      target = target.child(
        detail("Earlier picture unavailable. Pin a current picture to continue.")
          .text_color(rgb(AMBER))
          .text_size(px(11.)),
      );
    }
    if picture {
      box_ = box_.flex_1().child(
        column()
          .min_h_0()
          .id("comment-subject")
          .overflow_y_scroll()
          .child(target),
      );
    } else {
      box_ = box_.flex_none();
    }
    if comments.busy() {
      return box_.child(detail("Saving to project…"));
    }
    if let Some(field) = field {
      let field = self.trace_control(
        "comment-input",
        row()
          .h(px(78.))
          .w_full()
          .flex_none()
          .px_2()
          .rounded(px(5.))
          .border_1()
          .border_color(rgb(EDGE))
          .bg(rgb(DARK))
          .child(field.clone()),
      );
      box_ = box_.child(field);
    } else {
      box_ = box_.child(self.comment_action(
        cx,
        "continue-input",
        Icon::Reply,
        "Continue writing",
        true,
        Self::continue_comment,
      ));
    }
    let mut actions = row().gap_1().h(px(28.)).flex_none();
    if comments.discard {
      actions = actions
        .child(strong("Discard text?", AMBER, 11.))
        .child(space())
        .child(self.comment_action(
          cx,
          "keep-comment",
          Icon::Back,
          "Keep writing",
          true,
          |v, w, c| {
            v.comments.discard = false;
            v.focus_comment(w, c);
          },
        ))
        .child(self.comment_action(
          cx,
          "confirm-discard",
          Icon::Trash,
          "Discard unsent text",
          true,
          Self::cancel_comment,
        ));
    } else if state == SendState::Changed {
      let reading_older = !comments.inbox.location.messages.is_empty();
      let name = if reading_older {
        "Read latest first"
      } else {
        "Review new reply"
      };
      let button = clickable(
        "read-reply",
        "Review incoming messages and prepare this reply again",
      )
      .px_2()
      .h(px(25.))
      .rounded(px(4.))
      .bg(rgb(SELECTED))
      .child(strong(name, MINT, 11.))
      .on_click(cx.listener(|v, _, w, c| v.update_reply(w, c)));
      actions = actions.child(self.trace_control("read-reply", div().flex_none().child(button)));
    } else if state == SendState::Resolved {
      actions = actions.child(txt("Resolved · reopen to reply", AMBER, 11.));
    } else {
      let label = if refused {
        "Paste too long".to_owned()
      } else if count > COMMENT_CHARS - 100 {
        format!("{count} / {COMMENT_CHARS}")
      } else if picture {
        "Post to project".to_owned()
      } else {
        "Post reply".to_owned()
      };
      if state != SendState::Earlier {
        actions = actions.child(txt(
          label,
          if refused || count > COMMENT_CHARS {
            AMBER
          } else {
            SOFT
          },
          11.,
        ));
      }
      actions = actions.child(space()).child(self.send_note(
        state == SendState::Earlier,
        enabled && matches!(state, SendState::Ready | SendState::Earlier),
        cx,
      ));
    }
    box_.child(actions)
  }
}
