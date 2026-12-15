//! Sortable Files list and the sort menu shared with the thumbnail grid.
use super::order::{Direction, Field, Sort};
use super::view::size_label;
use super::*;
use crate::thumbnails::FileInfo;
use time::OffsetDateTime;

pub(super) fn created(info: FileInfo) -> Option<String> {
  let t =
    OffsetDateTime::from_unix_timestamp_nanos(i128::from(info.created_ms?) * 1_000_000).ok()?;
  Some(format!(
    "{} {:02}:{:02}:{:02}",
    t.date(),
    t.hour(),
    t.minute(),
    t.second()
  ))
}

impl Field {
  pub(in crate::review) const ALL: [Self; 6] = [
    Self::Name,
    Self::Duration,
    Self::Created,
    Self::Size,
    Self::Clips,
    Self::FilenameTime,
  ];

  fn label(self) -> &'static str {
    match self {
      Self::Name => "File Name",
      Self::Duration => "Duration",
      Self::Created => "Created UTC",
      Self::FilenameTime => "Filename time",
      Self::Size => "Size",
      Self::Clips => "Clips",
    }
  }

  fn tip(self) -> &'static str {
    match self {
      Self::Name => "file name",
      Self::Duration => "full recording length",
      Self::Created => "embedded creation time (UTC)",
      Self::FilenameTime => "date and time in the filename (no time zone)",
      Self::Size => "file size",
      Self::Clips => "number of saved clips",
    }
  }

  pub(super) fn shown(self, width: u16) -> bool {
    width
      >= match self {
        Self::Name | Self::Duration => 0,
        Self::Size => 368,
        Self::Clips => 420,
        Self::Created | Self::FilenameTime => 526,
      }
  }

  fn column(self) -> Div {
    let cell = div().flex().items_center().h_full();
    let width = match self {
      Self::Name => return cell.flex_1().min_w(px(0.)),
      Self::Duration => 82.,
      Self::Created | Self::FilenameTime => 104.,
      Self::Size => 70.,
      Self::Clips => 53.,
    };
    cell.w(px(width)).flex_none().justify_end().pr(px(7.))
  }
}

impl Direction {
  fn title(self) -> &'static str {
    match self {
      Self::Asc => "ascending",
      Self::Desc => "descending",
    }
  }

  fn arrow(self) -> Icon {
    match self {
      Self::Asc => Icon::Ascending,
      Self::Desc => Icon::Descending,
    }
  }
}

impl Sort {
  // The two dates share a column. Keep the other cells in place when
  // switching which timestamp to compare across recordings.
  fn columns(self, width: u16) -> impl Iterator<Item = Field> {
    let date = if self.by == Field::FilenameTime {
      self.by
    } else {
      Field::Created
    };
    [
      Field::Name,
      Field::Duration,
      date,
      Field::Size,
      Field::Clips,
    ]
    .into_iter()
    .filter(move |field| field.shown(width))
  }
}

impl Browser {
  pub(in crate::review) fn list_columns(&self, width: u16) -> Vec<Field> {
    if !self.active() || width == 0 || self.mode != Mode::List {
      return Vec::new();
    }
    self.sort.columns(width).collect()
  }
}

impl Review {
  pub(super) fn file_sort_button(&self, width: u16, cx: &Context<Self>) -> Stateful<Div> {
    let sort = self.files.sort;
    let icon = match sort.direction {
      Direction::Asc => Icon::SortAscending,
      Direction::Desc => Icon::SortDescending,
    };
    let bounds = self.files.sort_button.clone();
    let active = self.files.sort_open || sort != Sort::default();
    let pending = self.files.sorting_files();
    let show_name = self.files.mode == Mode::Grid || !sort.by.shown(width);
    let tip = format!(
      "Sort files by {}, {}",
      sort.by.tip(),
      sort.direction.title()
    );
    let button = icon_button(
      "file-sort",
      if pending { Icon::Pending } else { icon },
      active,
      tip,
    )
    .when(show_name && active || pending, |b| {
      // Leave room for the file count and clear-filters button at minimum width.
      let compact = width < 312;
      let gap = px(if compact { 2. } else { 4. });
      b.w_auto()
        .px(gap)
        .gap(gap)
        .text_size(px(if compact { 10. } else { 11. }))
        .child(if pending {
          self.files.headers.remaining.to_string()
        } else {
          sort.by.label().to_owned()
        })
    })
    .child(
      canvas(move |b, _, _| bounds.set(Some(b)), |_, (), _, _| {})
        .absolute()
        .inset_0()
        .size_full(),
    )
    .on_click(cx.listener(|v, _, w, cx| {
      v.files.sort_open = !v.files.sort_open;
      v.focus_player(w, cx);
      cx.notify();
    }));
    #[cfg(feature = "visual-tests")]
    let button = button.when(self.offscreen, |b| {
      b.child(self.measure_file_button(control::FileButton::SortMenu, 0))
    });
    button
  }

  fn file_sort_choice(&self, field: Field, menu: bool, cx: &Context<Self>) -> Stateful<Div> {
    let active = field == self.files.sort.by;
    let direction = self.files.sort.direction;
    let next = if active && direction == Direction::Asc {
      Direction::Desc
    } else {
      Direction::Asc
    };
    let tip = format!("Sort by {}, {}", field.tip(), next.title());
    let color = if active {
      ACCENT
    } else if menu {
      TEXT
    } else {
      MUTED
    };
    let cell = if menu {
      div()
        .w_full()
        .flex()
        .items_center()
        .h(px(27.))
        .px_2()
        .gap_2()
        .rounded(px(3.))
        .when(active, |d| d.bg(rgb(SELECTED)))
    } else {
      field
        .column()
        .when(field == Field::Name, |d| d.pl_2())
        .border_r_1()
        .border_color(rgb(BASE))
        .gap(px(2.))
    };
    let choice = cell
      .id((
        if menu {
          "file-sort-option"
        } else {
          "file-column"
        },
        field as usize,
      ))
      .role(gpui::Role::Button)
      .aria_label(tip.clone())
      .tooltip(hint(tip))
      .text_color(rgb(color))
      .cursor_pointer()
      .hover(|d| d.bg(rgb(BORDER)).text_color(rgb(TEXT)))
      .child(div().when(menu, |d| d.flex_1()).child(field.label()))
      .when(active, |d| {
        d.child(direction.arrow().glyph(ACCENT).size(px(13.)))
      })
      .on_click(cx.listener(move |v, _, w, cx| {
        let result = v.sort_files(
          Sort {
            by: field,
            direction: next,
          },
          cx,
        );
        v.finish_navigation(result, w, cx);
      }));
    #[cfg(feature = "visual-tests")]
    let choice = choice.when(self.offscreen, |d| {
      d.child(self.measure_file_button(
        if menu {
          control::FileButton::SortOption
        } else {
          control::FileButton::SortColumn
        },
        field as usize,
      ))
    });
    choice
  }

  pub(super) fn file_sort_menu(&self, cx: &Context<Self>) -> Stateful<Div> {
    div()
      .id("file-sort-menu")
      .absolute()
      .top(px(34.))
      .right(px(78.))
      .w(px(174.))
      .occlude()
      .flex()
      .flex_col()
      .bg(rgb(RAISED))
      .border_1()
      .border_color(rgb(BORDER))
      .p_1()
      .rounded(px(5.))
      .shadow_md()
      .children(
        Field::ALL
          .into_iter()
          .map(|field| self.file_sort_choice(field, true, cx)),
      )
      .on_mouse_down_out(cx.listener(|v, event: &gpui::MouseDownEvent, _, cx| {
        if !v
          .files
          .sort_button
          .get()
          .is_some_and(|bounds| bounds.contains(&event.position))
        {
          v.files.sort_open = false;
          cx.notify();
        }
      }))
  }

  pub(super) fn file_columns(&self, width: u16, cx: &Context<Self>) -> Div {
    div()
      .flex()
      .flex_none()
      .w_full()
      .h(px(24.))
      .bg(rgb(RAISED))
      .border_b_1()
      .border_color(rgb(BASE))
      .text_size(px(11.))
      .children(
        self
          .files
          .list_columns(width)
          .into_iter()
          .map(|field| self.file_sort_choice(field, false, cx)),
      )
  }

  pub(super) fn file_cells(
    &self,
    file: &SourceFile,
    info: Option<FileInfo>,
    width: u16,
  ) -> impl IntoIterator<Item = Div> + use<> {
    let sort = self.files.sort;
    sort
      .columns(width)
      .skip(1)
      .map(|field| {
        let label = match field {
          Field::Name => unreachable!(),
          Field::Duration => info.map(|m| format_time(m.end_ms - m.start_ms)),
          Field::Created => info.and_then(created),
          Field::FilenameTime => file.filename_time.clone(),
          Field::Size => Some(size_label(file)),
          Field::Clips => Some(file.clips.len().to_string()),
        }
        .unwrap_or_else(|| "–".to_owned());
        let mut cell = field
          .column()
          .text_size(px(11.))
          .text_color(rgb(if field == sort.by { TEXT } else { MUTED }));
        if matches!(field, Field::Created | Field::FilenameTime)
          && let Some((date, time)) = label.split_once(' ')
        {
          cell = cell
            .flex_col()
            .items_end()
            .justify_center()
            .child(date.to_owned())
            .child(time.to_owned());
        } else {
          cell = cell.child(
            div()
              .when(field == Field::Duration, |v| {
                v.font_family("Menlo").text_size(px(10.))
              })
              .truncate()
              .child(label),
          );
          if field == Field::Duration
            && let Some(range) = self.files.marked_range(file)
          {
            cell = cell
              .flex_col()
              .items_end()
              .justify_center()
              .gap_1()
              .child(pool::range_badge(range));
          }
        }
        cell
      })
      .collect::<Vec<_>>()
  }
}
