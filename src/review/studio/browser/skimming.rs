//! The Media Pool samples original pictures on three different clocks.
//! Only an explicit open moves the transport or changes pages.
use super::*;
use std::cell::Cell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::review) enum PoolItem {
  File(usize),
  Clip(usize),
  Shot { row: usize, index: usize },
}

impl PoolItem {
  pub(in crate::review) fn scope(self) -> Scope {
    match self {
      Self::File(_) => Scope::Files,
      Self::Clip(_) => Scope::All,
      Self::Shot { .. } => Scope::InCut,
    }
  }

  fn row(self) -> usize {
    match self {
      Self::File(i) | Self::Clip(i) | Self::Shot { row: i, .. } => i,
    }
  }

  pub(in crate::review) fn clip_index(self) -> Option<usize> {
    match self {
      Self::File(_) => None,
      Self::Clip(i) | Self::Shot { index: i, .. } => Some(i),
    }
  }

  pub(in crate::review) fn recording_name(self, v: &Review) -> Option<&str> {
    if let Self::File(i) = self {
      Some(&v.files.recording(i)?.name)
    } else {
      Some(v.library.clips.get(self.clip_index()?)?.recording_name())
    }
  }

  fn span(self, v: &Review) -> Option<timeline::Span> {
    let (start, end) = match self {
      Self::File(i) => {
        let info = v.thumbnails.file_info(v.files.path(i)?)?;
        (info.start_ms, info.end_ms)
      }
      Self::Clip(i) => {
        let c = v.library.clips.get(i)?;
        (c.start_ms, c.end_ms)
      }
      Self::Shot { row, index } => {
        if v.tape.placements.source(*v.visible.get(row)?) != index {
          return None;
        }
        let timing = v.tape.timing();
        (timing.start_ms(row), timing.end_ms(row))
      }
    };
    (end > start).then_some(timeline::Span { start, end })
  }
}

impl Review {
  pub(super) fn skim_on(&self, item: PoolItem) -> bool {
    self.skim.pool_target().is_some_and(|(i, _, _)| i == item)
  }

  pub(super) fn skim_pool_item(
    &mut self,
    item: PoolItem,
    time: u64,
    agent: bool,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    // A file can still be cold when addressed by name. Its first decode
    // discovers the real track bounds and clamps to the playable samples.
    let (source, tape) = match item {
      PoolItem::File(i) => {
        self.files.path(i).ok_or("Recording unavailable.")?;
        (time, None)
      }
      _ => {
        item
          .span(self)
          .filter(|s| (s.start..s.end).contains(&time))
          .ok_or("Choose a time inside the requested clip or shot.")?;
        if let PoolItem::Shot { row, .. } = item {
          (self.tape.timing().source_ms(row, time), Some(time))
        } else {
          (time, None)
        }
      }
    };
    self.start_pool_skim(item, source, tape, agent, cx)
  }

  fn open_pool_frame(
    &mut self,
    item: PoolItem,
    time: u64,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.require_sequence_seek()?;
    match item {
      PoolItem::File(i) => self.open_files(Some((i, Some(time))), cx),
      PoolItem::Clip(i) => self.open_library_clip(i, time, cx),
      PoolItem::Shot { row, .. } => {
        if !item
          .span(self)
          .is_some_and(|s| (s.start..s.end).contains(&time))
        {
          return Err("The shot changed. Preview it again.".into());
        }
        self.clear_skim(cx);
        self.follow_shot_side(row, time);
        self.seek_tape(time, 0., cx);
        Ok(())
      }
    }
  }

  pub(super) fn open_pool_skim(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
    let ready = self
      .viewer_skim()
      .or_else(|| self.source_viewer_skim())
      .filter(|_| !self.skim.busy());
    let Some((item, time)) = ready.and_then(|frame| match frame.item {
      skim::Item::Pool(item) => Some((item, frame.tape_ms.unwrap_or(frame.source_ms))),
      _ => None,
    }) else {
      return Err("Wait for a Media Pool preview first.".into());
    };
    self.open_pool_frame(item, time, cx)
  }

  pub(super) fn pool_thumbnail(
    &self,
    item: PoolItem,
    picture: Div,
    entity: &Entity<Self>,
  ) -> Stateful<Div> {
    let picture = picture.id(("pool-thumbnail", item.row()));
    #[cfg(feature = "visual-tests")]
    let picture = picture.child(self.measure_pool_thumbnail(item.row()));
    if let PoolItem::Clip(index) = item
      && self.library.clips[index].image_sha256.is_some()
    {
      return picture;
    }
    let Some(span) = item.span(self).filter(|_| !self.skim.disabled) else {
      return picture;
    };
    let cursor = self.skim.pool_target().filter(|(i, _, _)| *i == item);
    let bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
    let at = {
      let bounds = bounds.clone();
      move |x| {
        let b = bounds.get()?;
        let fraction = (x - b.left()) / b.size.width.max(px(1.));
        Some(skim::source_time(span.start, span.end, fraction))
      }
    };
    let generation = self.load_generation;
    let current = move |v: &Review| {
      v.preview.is_some()
        && v.load_generation == generation
        && v.studio.scope == item.scope()
        && v.studio.pool_mode != PoolMode::Index
        && !v.skim.disabled
        && !v.loading
        && item
          .span(v)
          .is_some_and(|s| s.start == span.start && s.end == span.end)
    };
    let hover = entity.downgrade();
    let leave = hover.clone();
    let click = hover.clone();
    let pointer = at.clone();
    picture
      .child(
        canvas(move |b, _, _| bounds.set(Some(b)), |_, (), _, _| {})
          .absolute()
          .size_full(),
      )
      .when_some(cursor, |d, (_, source, tape)| {
        let time = tape.unwrap_or(source);
        d.child(
          div()
            .absolute()
            .left(relative(span.fraction(time)))
            .ml(px(-1.))
            .top_0()
            .bottom_0()
            .w(px(2.))
            .bg(rgb(PLAYHEAD)),
        )
        .child(
          div()
            .absolute()
            .right(px(2.))
            .bottom(px(2.))
            .px_1()
            .text_size(px(10.))
            .font_family("Menlo")
            .text_color(rgb(ACCENT))
            .bg(rgb(BASE))
            .child(if self.skim.failed() {
              "Unavailable".into()
            } else {
              format_time(time)
            }),
        )
      })
      .on_mouse_move(move |e, _, cx| {
        if e.pressed_button.is_none()
          && let Some(time) = pointer(e.position.x)
        {
          let _ = hover.update(cx, |v, cx| {
            if current(v) && !v.skim.pinned() {
              let _ = v.skim_pool_item(item, time, false, cx);
            }
          });
        }
      })
      .on_hover(move |over, _, cx| {
        if !*over {
          let _ = leave.update(cx, |v, cx| {
            if !v.skim.pinned() && v.skim_on(item) {
              v.clear_skim(cx);
            }
          });
        }
      })
      .on_click(move |event, w, cx| {
        let shift = event.modifiers().shift;
        let load = event.modifiers().alt
          || (!shift
            && !matches!(item, PoolItem::Shot { .. })
            && click
              .upgrade()
              .is_some_and(|v| v.read(cx).source_viewer_visible()));
        if !shift && !load {
          return;
        }
        cx.stop_propagation();
        if let Some(time) = at(event.position().x) {
          let _ = click.update(cx, |v, cx| {
            if current(v) {
              let result = if load {
                let source = match item {
                  PoolItem::Shot { row, .. } => v.tape.timing().source_ms(row, time),
                  _ => time,
                };
                v.load_source_viewer(item, Some(source), w, cx)
              } else {
                if matches!(item, PoolItem::Shot { .. }) {
                  v.select_timeline(cx);
                }
                v.open_pool_frame(item, time, cx)
              };
              v.finish_navigation(result, w, cx);
            }
          });
        }
      })
  }

  pub(in crate::review) fn pool_skim_caption(
    &self,
    item: PoolItem,
    frame: &skim::Preview,
    cx: &Context<Self>,
  ) -> Div {
    let (title, description) = match item {
      PoolItem::File(i) => {
        let Some(file) = self.files.recording(i) else {
          return div();
        };
        let name = files::count_label(file.clips.len());
        let detail = self
          .file_clip_at(file, frame.source_ms)
          .map(|i| self.library.clips[i].description.clone())
          .unwrap_or_else(|| files::size_label(file));
        (name, detail)
      }
      PoolItem::Clip(i) => (
        format!("#{:03}", i + 1),
        self.library.clips[i].description.clone(),
      ),
      PoolItem::Shot { row, index } => {
        let Some(&key) = self.visible.get(row) else {
          return div();
        };
        (
          self.shot_id(key).to_owned(),
          self.library.clips[index].description.clone(),
        )
      }
    };
    let mut bar = div()
      .flex_none()
      .flex()
      .items_center()
      .h(px(40.))
      .px_2()
      .gap_2()
      .bg(rgb(SELECTED))
      .child(Icon::Skim.glyph(ACCENT).size(px(16.)).flex_none())
      .child(
        div()
          .max_w(relative(0.28))
          .truncate()
          .text_color(rgb(ACCENT))
          .child(title),
      )
      .when_some(frame.tape_ms, |d, t| d.child(timecode(format_time(t))))
      .child(div().flex_1().min_w(px(0.)).truncate().child(description));
    if self.skim.pinned() {
      let open = icon_button(
        "open-pool-skim",
        Icon::OpenVersion,
        false,
        "Go to the preview frame",
      )
      .on_click(cx.listener(move |v, _, w, cx| {
        if v.skim.pinned() && v.skim_on(item) {
          let result = v.open_pool_skim(cx);
          v.finish_navigation(result, w, cx);
        }
      }));
      let close = icon_button(
        "end-pool-skim",
        Icon::Close,
        false,
        "Return to the playhead    Esc",
      )
      .on_click(cx.listener(|v, _, _, cx| v.clear_skim(cx)));
      #[cfg(feature = "visual-tests")]
      let (open, close) = (
        open.child(self.measure_monitor("open-pool-skim")),
        close.child(self.measure_monitor("end-pool-skim")),
      );
      bar = bar.child(open).child(close);
    } else {
      bar = bar.child(
        div()
          .flex_none()
          .text_size(px(11.))
          .text_color(rgb(ACCENT))
          .child("⇧ Click to open"),
      );
    }
    bar
  }
}
