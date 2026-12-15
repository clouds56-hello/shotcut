//! Files and the sequence Media Pool use the same thumbnail controls.
//! Keep their preferences independent and leave list layouts untouched.
use super::*;

pub(super) const MAX_COLUMNS: u8 = 6;
const MIN_TILE_WIDTH: u16 = 92;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Pool {
  Files,
  Library,
}

/// Zero follows the original layout of the active surface. Keep the preferred
/// count when a narrow panel temporarily needs fewer columns.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(try_from = "u8")]
pub(super) struct Columns(u8);

impl TryFrom<u8> for Columns {
  type Error = String;
  fn try_from(value: u8) -> Result<Self, Self::Error> {
    if value > MAX_COLUMNS {
      return Err(format!(
        "Use 1 to {MAX_COLUMNS} grid columns or 0 for automatic sizing."
      ));
    }
    Ok(Self(value))
  }
}

impl Columns {
  pub(super) fn max_for(width: u16) -> u8 {
    (width / MIN_TILE_WIDTH).clamp(2, u16::from(MAX_COLUMNS)) as u8
  }

  pub(super) fn resolved(self, pool: Pool, width: u16) -> usize {
    let automatic = match pool {
      Pool::Files => width / 140,
      Pool::Library => (width + 50) / 110,
    };
    let count = if self.0 == 0 {
      automatic.max(2)
    } else {
      u16::from(self.0)
    };
    usize::from(count.min(u16::from(Self::max_for(width))))
  }

  fn fraction(count: u8, max: u8) -> f32 {
    f32::from(max - count) / f32::from(max - 1)
  }

  pub(super) fn from_slider(max: u8, position: Option<f32>) -> Self {
    position.map_or(Self::default(), |t| {
      Self(max - (t.clamp(0., 1.) * f32::from(max - 1)).round() as u8)
    })
  }
}

/// Inclusive one-based positions in the filtered results, shared by the
/// agent view and the bookmark used when the thumbnail size changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub(super) struct Visible {
  first: usize,
  last: usize,
}

impl Visible {
  pub(super) fn read(
    scroll: &UniformListScrollHandle,
    columns: usize,
    row_height: f32,
    count: usize,
  ) -> Option<Self> {
    let s = scroll.0.borrow();
    let top = f32::from(-s.base_handle.offset().y).max(0.);
    let height = f32::from(s.base_handle.bounds().size.height);
    Self::at(top, height, columns, row_height, count)
  }

  fn at(top: f32, height: f32, columns: usize, row_height: f32, count: usize) -> Option<Self> {
    let first = (top / row_height).floor() as usize * columns + 1;
    let last = (((top + height) / row_height).ceil() as usize * columns).min(count);
    (height > 0. && first <= last).then_some(Self { first, last })
  }

  fn anchor(self, selected: Option<usize>) -> (usize, ScrollStrategy) {
    if let Some(index) = selected
      && (self.first..=self.last).contains(&(index + 1))
    {
      (index, ScrollStrategy::Center)
    } else {
      (self.first - 1, ScrollStrategy::Top)
    }
  }

  pub(super) fn restore(
    self,
    scroll: &UniformListScrollHandle,
    columns: usize,
    selected: Option<usize>,
  ) {
    let (index, strategy) = self.anchor(selected);
    scroll.scroll_to_item_strict(index / columns, strategy);
  }
}

impl Pool {
  pub(super) fn fits_header(self, width: u16) -> bool {
    width
      >= match self {
        Self::Files => 536,
        Self::Library => 344,
      }
  }
}

impl Review {
  pub(super) fn set_grid_columns(&mut self, pool: Pool, columns: Columns, cx: &mut Context<Self>) {
    match pool {
      Pool::Files => {
        if self.files.grid_columns != columns {
          // A pointer can end up over another file as the grid changes.
          if !self.skim.pinned() && !self.skim.on_file_tape() {
            self.clear_skim(cx);
          }
          self.files.grid_columns = columns;
        }
      }
      Pool::Library => self.studio.grid_columns = columns,
    }
  }

  pub(super) fn grid_control(&self, pool: Pool, width: u16, cx: &Context<Self>) -> Div {
    let preference = match pool {
      Pool::Files => self.files.grid_columns,
      Pool::Library => self.studio.grid_columns,
    };
    let max = Columns::max_for(width);
    let count = preference.resolved(pool, width) as u8;
    let automatic = preference.0 == 0;
    let label = if count == 1 {
      "1 column".to_owned()
    } else {
      format!("{count} columns")
    };
    let step = |id: &'static str, icon, title: &'static str, next: u8| {
      let enabled = (1..=max).contains(&next);
      icon_button(id, icon, false, title)
        .size(px(22.))
        .when(!enabled, |b| {
          b.opacity(0.35)
            .cursor_default()
            .aria_description("Unavailable at this size")
        })
        .when(enabled, |b| {
          b.on_click(cx.listener(move |v, _, w, cx| {
            v.set_grid_columns(pool, Columns(next), cx);
            v.focus_player(w, cx);
            cx.notify();
          }))
        })
    };
    let description = if automatic {
      format!("Thumbnail size · Auto · {label}")
    } else if count != preference.0 {
      format!(
        "Thumbnail size · {label} fit here · {} preferred",
        preference.0
      )
    } else {
      format!("Thumbnail size · {label}")
    };
    let inline = pool.fits_header(width);
    let controls = div()
      .flex()
      .items_center()
      .gap(px(if width < 218 { 4. } else { 7. }))
      .when_else(
        inline,
        |d| d.w(px(130.)).flex_none(),
        |d| d.flex_1().max_w(px(186.)),
      )
      .child(step(
        "smaller-thumbnails",
        Icon::Minus,
        "Smaller thumbnails",
        count + 1,
      ))
      .child(self.slider(
        slider::Slider::Grid(pool, max),
        "grid-size",
        Columns::fraction(count, max),
        description,
        "Drag to resize thumbnails. Double-click for automatic sizing".into(),
        cx,
      ))
      .child(step(
        "larger-thumbnails",
        Icon::Add,
        "Larger thumbnails",
        count - 1,
      ));
    if inline {
      return controls;
    }
    div()
      .h(px(24.))
      .flex_none()
      .flex()
      .items_center()
      .justify_between()
      .px(px(if width < 218 { 4. } else { 8. }))
      .gap_1()
      .bg(rgb(RAISED))
      .border_b_1()
      .border_color(rgb(BASE))
      .child(div().text_size(px(11.)).text_color(rgb(MUTED)).child(label))
      .child(controls)
      .child(
        icon_button(
          "auto-thumbnails",
          Icon::Reset,
          automatic,
          "Size thumbnails automatically",
        )
        .size(px(22.))
        .on_click(cx.listener(move |v, _, w, cx| {
          v.set_grid_columns(pool, Columns::default(), cx);
          v.focus_player(w, cx);
          cx.notify();
        })),
      )
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn zoom_follows_a_visible_selection_and_respects_manual_scrolling() {
    let range = Visible::at(125., 165., 2, 100., 9).unwrap();
    assert_eq!(range, Visible { first: 3, last: 6 });
    assert_eq!(range.anchor(Some(5)).0, 5);
    assert_eq!(range.anchor(Some(6)).0, 2);
    assert_eq!(range.anchor(Some(1)).0, 2);
    assert_eq!(range.anchor(None).0, 2);
    assert_eq!(
      Visible::at(100., 100., 3, 100., 5).unwrap(),
      Visible { first: 4, last: 5 }
    );
    assert!(Visible::at(100., 0., 3, 100., 5).is_none());
    assert!(Visible::at(0., 500., 3, 100., 0).is_none());
  }

  #[test]
  fn preferred_count_survives_clamping_and_slider_steps_round_trip() {
    let preferred = Columns::try_from(5).unwrap();
    assert_eq!(preferred.resolved(Pool::Files, 292), 3);
    assert_eq!(preferred.resolved(Pool::Library, 200), 2);
    assert_eq!(preferred.resolved(Pool::Library, 600), 5);
    assert_eq!(Columns::default().resolved(Pool::Files, 600), 4);
    assert_eq!(Columns::default().resolved(Pool::Library, 600), 5);
    assert!(Columns::try_from(MAX_COLUMNS + 1).is_err());
    for max in 2..=MAX_COLUMNS {
      for count in 1..=max {
        assert_eq!(
          Columns::from_slider(max, Some(Columns::fraction(count, max))),
          Columns(count)
        );
      }
      assert_eq!(Columns::from_slider(max, Some(1.5)), Columns(1));
      assert_eq!(Columns::from_slider(max, Some(-0.5)), Columns(max));
      assert_eq!(Columns::from_slider(max, None), Columns::default());
    }
  }
}
