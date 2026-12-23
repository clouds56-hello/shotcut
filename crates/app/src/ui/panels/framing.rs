use super::*;

pub(super) const COMPARISON: &str = "camera-comparison";
impl Review {
  pub(crate) fn reveal_camera_comparison(&self) {
    if self.show_inspector && self.panel == crate::review::Panel::Picture {
      self
        .requested_detail_scroll()
        .reveal_section(COMPARISON.into());
    }
  }

  pub(super) fn guide_controls(&self, cx: &mut Context<Self>) -> Div {
    let m = &self.model;
    let mut line = row().flex_none().h(px(24.)).gap(px(1.));
    let report = match self.framing.reading(m) {
      Some(Ok(r)) => r,
      Some(Err(message)) => {
        return line.child(
          icons::hinted(div(), "guide-error", message.to_owned())
            .aria_label(message.to_owned())
            .child(txt("Cannot check guides", AMBER, 11.5)),
        );
      }
      None => return line.child(txt("Checking guides…", SOFT, 11.5)),
    };
    let d = &report.data;
    let count = d.ranges.len();
    let nearby = report.nearby(m);
    let (name, color) = if d.measured == 0 {
      ("No guides measured".to_owned(), DIM)
    } else if count == 0 && d.measured < d.pictures {
      (
        format!("0 outside · {} unmeasured", d.pictures - d.measured),
        SOFT,
      )
    } else if count == 0 {
      ("No guide outside".to_owned(), SOFT)
    } else if let Some(i) = nearby.current {
      (format!("Guide outside  {i}/{count}"), AMBER)
    } else {
      (format!("Guide outside  ·  {count}"), AMBER)
    };
    let hint = format!(
      "{} of {} pictures measured · Amber marks show recorded guides outside the frame in this edit. Each arrow seeks to the largest distance in one interval.",
      d.measured, d.pictures
    );
    line = line
      .child(
        icons::hinted(
          div().min_w_0().overflow_hidden(),
          "guide-ranges",
          hint.clone(),
        )
        .aria_label(name.clone())
        .aria_description(hint)
        .child(strong(name, color, 11.5)),
      )
      .child(space());
    if count == 0 {
      return line;
    }
    for (forward, hit, key, glyph, direction) in [
      (
        false,
        nearby.previous,
        "prev-guide-range",
        Icon::StepBack,
        "Previous",
      ),
      (
        true,
        nearby.next,
        "next-guide-range",
        Icon::StepForward,
        "Next",
      ),
    ] {
      let el = if let Some(hit) = hit {
        let name = m
          .project
          .get(&hit.shot)
          .map_or_else(|_| hit.shot.as_str(), |e| e.name.as_str());
        let hint = format!(
          "{direction} guide outside the frame · {name} · {} · {:.1} px past {}",
          elapsed(hit.peak_at),
          hit.pixels,
          hit.edge
        );
        let go = button(
          cx,
          key,
          glyph,
          hint,
          false,
          Action::StepFramingRange { forward },
        )
        .size(px(21.));
        self.trace_control(key, div().flex_none().child(go))
      } else {
        let hint = format!("{direction} guide outside the frame unavailable");
        div().flex_none().child(
          icon(key, glyph, hint, false)
            .size(px(21.))
            .opacity(0.35)
            .cursor_default(),
        )
      };
      line = line.child(el);
    }
    line
  }
}
