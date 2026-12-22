//! Caption each displayed cut independently. An A/B pair may contain
//! two different blends or a recording opposite the finished picture.
use super::*;
use crate::preview::ShownTransition;

impl Review {
  fn transition_title(&self, reference: bool, shown: &ShownTransition) -> Option<String> {
    let m = &self.model;
    let placement = shown.inspecting.as_ref()?;
    let project = if reference {
      &m.reference.as_ref()?.project
    } else {
      &m.project
    };
    let cut = project.placement(m.sequence.as_ref()?, placement).ok()?;
    project.get(&cut.shot).ok().map(|entry| entry.name.clone())
  }

  pub(super) fn transition_help(&self, reference: bool, shown: &ShownTransition) -> String {
    let name = blend_name(shown.blend);
    let progress = blend_progress(shown.progress);
    let mut label = format!("{name}   {progress}");
    if let Some(side) = side(shown, false) {
      label.push_str(&format!("    {side}"));
      if let Some(title) = self.transition_title(reference, shown) {
        label.push_str(&format!(" · {title}"));
      }
    }
    label
  }

  pub(super) fn transition_bar(&self, mut bar: Div, width: f32) -> Div {
    let m = &self.model;
    let a = self.preview.shown_transition(true);
    let b = self.preview.shown_transition(false);
    if a.is_none() && b.is_none() {
      return bar;
    }
    let shared = a == b
      && a.is_some_and(|s| {
        s.inspecting.is_none() || self.transition_title(true, s) == self.transition_title(false, s)
      });
    let paired = m.reference.is_some() && !shared;
    let two = !shared && a.is_some() && b.is_some();
    let spatial = m.observing();
    if width < 400. {
      return bar;
    }
    let short = width
      < if two {
        if spatial { 1050. } else { 888. }
      } else {
        654.
      };
    for (reference, shown) in [(true, a.filter(|_| !shared)), (false, b)] {
      let Some(shown) = shown else { continue };
      let key = if !paired {
        "monitor-transition"
      } else if reference {
        "monitor-transition-a"
      } else {
        "monitor-transition-b"
      };
      let tint = if paired && !reference { MINT } else { BLUE };
      let help = self.transition_help(reference, shown);
      let text = if let Some(side) = side(shown, two && width < 585.) {
        match self.transition_title(reference, shown) {
          Some(title) if !short => format!("{side} · {title}"),
          _ => side.to_owned(),
        }
      } else if short {
        blend_progress(shown.progress)
      } else {
        help.clone()
      };
      let line = row()
        .gap(px(5.))
        .when(paired, |s| {
          s.child(strong(if reference { "A" } else { "B" }, tint, 11.).flex_none())
        })
        .when(!spatial || !two || width >= 585., |s| {
          s.child(Icon::Blend.draw(tint, 14.))
        })
        .child(txt(text, tint, 12.).max_w(px(if two { 164. } else { 214. })));
      let hint = icons::hinted(line, key, help.clone()).aria_label(help);
      bar = bar.child(self.trace_control(key, div().min_w_0().child(hint)));
    }
    bar
  }
}

fn side(shown: &ShownTransition, compact: bool) -> Option<&'static str> {
  let id = shown.inspecting.as_ref()?;
  if id == &shown.from {
    Some(if compact { "Out" } else { "Outgoing" })
  } else {
    Some(if compact { "In" } else { "Incoming" })
  }
}
