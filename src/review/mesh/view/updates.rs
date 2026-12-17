//! Distinguish a refresh of the private preview from writing the edit.
use super::*;
use reconcile::{Choices, Keep, Sync};

fn value(v: &Value) -> String {
  match v {
    Value::Null => "None".into(),
    Value::Bool(true) => "Visible".into(),
    Value::Bool(false) => "Hidden".into(),
    Value::String(s) => s.clone(),
    _ => format!("{:.0}%", 100. * v.as_f64().unwrap_or_default()),
  }
}

impl Review {
  pub(super) fn mesh_updates(&self, p: &Panel, cx: &Context<Self>) -> Option<Div> {
    let origin = p.origin.as_ref()?;
    let bar = div()
      .flex()
      .flex_none()
      .items_center()
      .bg(rgb(PANEL))
      .border_b_1()
      .border_color(rgb(BORDER))
      .px_2()
      .gap_2();
    let update = match self.animation_sync(p, origin) {
      Sync::Current => return None,
      Sync::Unavailable(reason) => return Some(bar.h(px(34.)).text_color(rgb(GOLD)).child(reason)),
      Sync::Changed(update) => update,
    };
    let token = update.token.clone();
    let choices = if p.decisions.token == token {
      p.decisions.values.clone()
    } else {
      Choices::new()
    };
    let ready = update.ready(&choices);
    let count = update.changes.iter().filter(|c| c.conflict).count();
    let total = update.changes.len();
    let heading = div()
      .flex()
      .flex_col()
      .flex_none()
      .text_color(rgb(GOLD))
      .child(if total > 2 {
        format!("{total} updates ↓")
      } else {
        "Timeline update".into()
      })
      .when(count > 0, |b| {
        b.child(
          div()
            .text_size(px(10.))
            .text_color(rgb(MUTED))
            .child(format!("Resolved  {}/{count}", choices.len())),
        )
      });
    let mut rows = div()
      .id("mesh-updates")
      .flex()
      .flex_col()
      .flex_1()
      .min_w(px(0.))
      .max_h(px(72.))
      .overflow_y_scroll();
    if update.changes.is_empty() {
      rows = rows.child(
        div()
          .h(px(34.))
          .flex()
          .items_center()
          .child("Same controls"),
      )
    }
    for (i, c) in update.changes.iter().enumerate() {
      let row = div()
        .flex()
        .flex_none()
        .gap_2()
        .items_center()
        .h(px(36.))
        .child(
          div()
            .min_w(px(0.))
            .flex_1()
            .truncate()
            .text_color(rgb(TEXT))
            .child(c.label.clone()),
        );
      if !c.conflict {
        rows = rows.child(row.child(div().text_color(rgb(MUTED)).child(format!(
          "{} → {}",
          value(&c.base),
          value(&c.timeline)
        ))));
        continue;
      }
      let choose = |side: Keep| {
        let (id, name, v) = if side == Keep::Preview {
          ("mesh-keep-preview", "Preview", &c.preview)
        } else {
          ("mesh-use-timeline", "Timeline", &c.timeline)
        };
        let key = c.key.clone();
        let token = token.clone();
        let selected = choices.get(&key) == Some(&side);
        let tip = format!(
          "Keep {} from {name} for {} · Opened at {}",
          value(v),
          c.label,
          value(&c.base)
        );
        let b = button((id, i), format!("{name}  {}", value(v)), selected)
          .role(gpui::Role::Button)
          .aria_label(tip.clone())
          .tooltip(hint(tip))
          .max_w(relative(0.4))
          .truncate()
          .px_2()
          .h(px(26.))
          .text_size(px(11.));
        #[cfg(feature = "visual-tests")]
        let b = if i == 0 {
          b.relative().child(self.measure_monitor(id))
        } else {
          b
        };
        b.on_click(cx.listener(move |v, _, _, cx| {
          let Some(p) = v.mesh.as_mut() else { return };
          if p.decisions.token != token {
            p.decisions.token = token.clone();
            p.decisions.values.clear()
          }
          p.decisions.values.insert(key.clone(), side);
          cx.notify()
        }))
      };
      rows = rows.child(
        row
          .child(choose(Keep::Timeline))
          .child(choose(Keep::Preview)),
      );
    }
    let id = origin.id.clone();
    let refresh = action_button(
      self,
      "mesh-rebase",
      Icon::Refresh,
      false,
      if ready {
        "Update the preview with these changes. Apply separately to edit the timeline."
      } else {
        "Choose a value for each conflicting control"
      },
    )
    .when(!ready, |b| b.opacity(0.4).cursor_default())
    .when(ready, |b| {
      b.on_click(cx.listener(move |v, _, w, cx| {
        v.apply_mesh(
          Action::Rebase {
            placement_id: id.clone(),
            if_sync: token.clone(),
            choices: choices.clone(),
          },
          w,
          cx,
        )
      }))
    });
    Some(bar.child(heading).child(rows).child(refresh))
  }
}
