//! Collection tabs give exact counts to assistive technology. Shorten
//! only the visible numbers that would run into the adjacent tab.
use super::*;

#[derive(Clone, Copy)]
pub(super) enum Count {
  All(usize),
  Matches(usize, usize),
  Loading,
  Failed,
}

impl Count {
  pub fn description(self) -> String {
    match self {
      Self::All(n) => n.to_string(),
      Self::Matches(0, 0) => "0".into(),
      Self::Matches(n, total) => format!("{n} of {total}"),
      Self::Loading => "Counting…".into(),
      Self::Failed => "Count unavailable".into(),
    }
  }

  pub fn label(self, width: f32) -> String {
    let format = |number: fn(usize) -> String| match self {
      Self::All(n) => number(n),
      Self::Matches(0, 0) => "0".into(),
      Self::Matches(n, total) => format!("{}/{}", number(n), number(total)),
      Self::Loading => "…".into(),
      Self::Failed => "!".into(),
    };
    let exact = format(|v| v.to_string());
    if exact.len() as f32 * 6.5 <= width {
      return exact;
    }
    format(|v| {
      let (unit, suffix) = match v {
        0..1_000 => return v.to_string(),
        1_000..999_500 => (1_000., "k"),
        _ => (1_000_000., "M"),
      };
      let value = v as f64 / unit;
      if value < 10. && value.fract() != 0. {
        format!("{value:.1}{suffix}")
      } else {
        format!("{value:.0}{suffix}")
      }
    })
  }

  pub fn tab(self, label: &str, width: f32, selected: bool, filtered: bool, accent: u32) -> Div {
    let value = self.label(width - 1.);
    let size = ((width - 1.) / (value.len() as f32 * 0.61)).clamp(8.5, 10.5);
    let title = strong(
      label,
      if selected { TEXT } else { SOFT },
      if width < 54. && filtered {
        10.5
      } else if width < 54. {
        11.
      } else {
        12.
      },
    )
    .line_height(px(17.))
    .flex_none();
    column()
      .size_full()
      .justify_center()
      .items_center()
      .child(
        row()
          .gap(px(2.))
          .child(title)
          .when(filtered && width < 54., |r| {
            r.child(div().size(px(4.)).rounded_full().bg(rgb(MINT)))
          })
          .when(filtered && width >= 54., |r| {
            r.child(Icon::Filter.draw(MINT, 9.))
          }),
      )
      .child(mono(value, accent, size).line_height(px(14.)))
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  #[test]
  fn filtered_tabs_keep_the_denominator_and_a_precise_description() {
    let narrow = 46.5;
    assert_eq!(Count::Matches(0, 205).label(narrow), "0/205");
    assert_eq!(Count::All(205).label(narrow), "205");
    assert_eq!(Count::Matches(204, 205).label(narrow), "204/205");
    assert_eq!(Count::Matches(0, 0).label(narrow), "0");
    let large = Count::Matches(1_584, 23_589);
    assert_eq!(large.label(narrow), "1.6k/24k");
    assert_eq!(large.label(100.), "1584/23589");
    assert_eq!(large.description(), "1584 of 23589");
    assert_eq!(Count::Loading.label(narrow), "…");
    assert_eq!(Count::Failed.label(narrow), "!");
  }
}
