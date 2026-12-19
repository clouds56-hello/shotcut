//! Hovering a sample never seeks. Build the three or four little pictures
//! directly from the completed scan, including the neighboring page at a seam.
use super::super::background::Background;
use super::*;
use std::{cell::Cell, rc::Rc};

struct Tile {
  time: u64,
  image: Arc<gpui::RenderImage>,
  region: Option<[f32; 4]>,
  subject: bool,
}

struct Hover {
  review: gpui::WeakEntity<Review>,
  cancel: Arc<AtomicBool>,
  area: Option<Graph>,
  title: String,
  preview: Option<Preview>,
}

struct Preview {
  index: usize,
  marked: bool,
  action: String,
  background: Background,
  tiles: Vec<Tile>,
}

pub(super) type Graph = Rc<Cell<Option<Bounds<Pixels>>>>;

pub(super) fn frame_at_pointer(
  area: &Graph,
  position: gpui::Point<Pixels>,
  count: usize,
) -> Option<usize> {
  let b = area.get().filter(|b| b.size.width > px(0.))?;
  let fraction = ((position.x - b.left()) / b.size.width).clamp(0., 1.);
  Some(((fraction * count as f32) as usize).min(count - 1))
}

pub(super) fn tip(
  review: gpui::WeakEntity<Review>,
  cancel: Arc<AtomicBool>,
  area: Option<Graph>,
  title: String,
  fallback: String,
) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView + 'static {
  move |window, cx| {
    let Some(editor) = review.upgrade().filter(|e| !e.read(cx).snapshot.playing) else {
      return hint(fallback.clone())(window, cx);
    };
    cx.new(|cx: &mut Context<Hover>| {
      cx.observe(&editor, |_, _, cx| cx.notify()).detach();
      cx.on_release(|v, cx| v.clear(cx)).detach();
      Hover {
        review: review.clone(),
        cancel: cancel.clone(),
        area: area.clone(),
        title: title.clone(),
        preview: None,
      }
    })
    .into()
  }
}

impl Hover {
  fn clear(&mut self, cx: &mut App) {
    if let Some(previous) = self.preview.take() {
      for tile in previous.tiles {
        cx.drop_image(tile.image, None);
      }
    }
  }

  fn current<'a>(&self, v: &'a Review, window: &Window) -> Option<(&'a Scan, usize, Background)> {
    if v.snapshot.playing {
      return None;
    }
    let target = v.input_target()?;
    let scan = v
      .scan_for(&target)
      .filter(|s| Arc::ptr_eq(&s.cancel, &self.cancel))?;
    let data = scan.result.as_ref()?.as_ref().ok()?;
    let index = match &self.area {
      Some(area) => frame_at_pointer(area, window.mouse_position(), data.values.len())?,
      None => data.marker(
        target.span.index(v.scene_time()).unwrap_or_default(),
        !window.modifiers().shift,
      )?,
    };
    let background = if matches!(target.subject, Subject::Primary(_)) {
      Background::Black
    } else {
      v.tape.layers.background
    };
    Some((scan, index, background))
  }
}

impl Render for Hover {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let Some(editor) = self.review.upgrade() else {
      return div();
    };
    let Some((scan, index, background)) = self.current(editor.read(cx), window) else {
      return div();
    };
    // The pointer can stay over the same button while the playhead, the
    // requested direction or the matte swatch changes underneath it.
    if self
      .preview
      .as_ref()
      .is_none_or(|p| p.index != index || p.background != background)
    {
      let fresh = Preview::build(scan, index, background, self.area.is_some());
      self.clear(cx);
      self.preview = fresh;
    }
    self
      .preview
      .as_ref()
      .map_or_else(div, |p| p.view(&self.title, &editor, cx))
  }
}

impl Preview {
  fn build(scan: &Scan, index: usize, background: Background, hovered: bool) -> Option<Self> {
    let data = scan.result.as_ref()?.as_ref().ok()?;
    let report = data.report.as_ref()?;
    let span = &scan.target.span;
    let slot = index;
    let index = index + span.visible().start;
    let change = report
      .changes
      .iter()
      .find(|change| change.frames.contains(&index));
    let subject = change.map_or(index..index + 1, |c| c.frames.clone());
    let range = subject.start.saturating_sub(1)..(subject.end + 1).min(report.pictures.len());
    let width = continuity::WIDTH as u32;
    let height = continuity::HEIGHT as u32;
    let mut tiles = Vec::with_capacity(range.len());
    for i in range {
      let pixels = &report.pictures[i];
      let frame = if background == Background::Alpha {
        crate::render::Frame::alpha_mask(width, height, pixels)?
      } else {
        crate::render::Frame {
          width,
          height,
          bgra: pixels.to_vec(),
        }
      };
      let selected = subject.contains(&i);
      tiles.push(Tile {
        time: span.sample_time(i),
        image: studio::display_image(frame).ok()?,
        region: change.filter(|_| selected).map(|event| event.region),
        subject: selected,
      })
    }
    let delta = if index > 0 {
      format!("Δ {:.1}", report.mean[index])
    } else {
      "First frame".into()
    };
    let note = if change.is_some_and(|c| c.transparent) {
      "Fully transparent"
    } else if change.is_some() {
      "Brief change"
    } else {
      "Input"
    };
    let action = if hovered {
      format!("{delta}   ·   {note}   ·   Click to seek")
    } else {
      format!("{delta}   ·   {note}   ·   Click for next   ·   Shift-click for previous")
    };
    Some(Self {
      index: slot,
      marked: change.is_some(),
      action,
      background,
      tiles,
    })
  }

  fn view(&self, title: &str, editor: &Entity<Review>, cx: &App) -> Div {
    let v = editor.read(cx);
    let width = if self.tiles.len() == 4 { 128. } else { 160. };
    let height = width * 9. / 16.;
    let pictures = self.tiles.iter().map(|tile| {
      let color = if tile.subject {
        if tile.region.is_some() { GOLD } else { ACCENT }
      } else {
        MUTED
      };
      div()
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(3.))
        .w(px(width))
        .child(
          div()
            .relative()
            .overflow_hidden()
            .w_full()
            .h(px(height))
            .child(self.background.input(tile.image.clone()))
            .when_some(tile.region, |d, [x0, y0, x1, y1]| {
              d.child(
                div()
                  .absolute()
                  .left(px(x0 * width))
                  .top(px(y0 * height))
                  .w(px((x1 - x0) * width))
                  .h(px((y1 - y0) * height))
                  .border_1()
                  .border_color(rgb(GOLD)),
              )
            }),
        )
        .child(
          div()
            .text_center()
            .text_color(rgb(color))
            .child(format_time(tile.time)),
        )
    });
    div()
      .flex()
      .flex_col()
      .gap(px(5.))
      .p_2()
      .rounded(px(5.))
      .border_1()
      .border_color(rgb(BORDER))
      .bg(rgb(RAISED))
      .text_color(rgb(TEXT))
      .text_size(px(12.))
      .child(div().truncate().max_w(px(484.)).child(title.to_owned()))
      .child(div().flex().gap(px(4.)).children(pictures))
      .when(self.marked, |d| {
        // Reuse shot board rendering and its bounded cache. Hovering over
        // an unmarked sample never queues a Program decode.
        let pictures = self.tiles.iter().map(|tile| {
          let (picture, _) = v.shot_poster(tile.time, crate::render::View::Program, editor);
          picture
            .w(px(width))
            .h(px(height))
            .overflow_hidden()
            .bg(rgb(BASE))
        });
        d.child(div().text_color(rgb(ACCENT)).child("Program"))
          .child(div().flex().gap(px(4.)).children(pictures))
      })
      .child(
        div()
          .text_size(px(11.))
          .text_color(rgb(MUTED))
          .child(self.action.clone()),
      )
  }
}
