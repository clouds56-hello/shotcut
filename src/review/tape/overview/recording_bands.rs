use super::{density::Band, *};
use crate::review::filmstrip::Tile;

impl Review {
  pub(super) fn recording_filmstrip(
    &self,
    overview: &Overview,
    bands: &[Band],
    active: usize,
    window: &Window,
    cx: &mut Context<Self>,
  ) -> Div {
    let map = &self.tape.map;
    let height = overview.height - 2.;
    let cells = bands.iter().map(|band| {
      let selected = band.rows.contains(&active) && band.number.is_some();
      let still = (band.number.is_some() && !band.tiles.is_empty())
        .then(|| self.clip_at(self.visible[band.rows.start]))
        .filter(|clip| clip.image_sha256.is_some());
      let frames = Tile::progressive(&band.tiles).filter_map(|tile| {
        let (row, source_ms) = map.at(tile.source_ms)?;
        let clip = self.clip_at(self.visible[row]);
        let frame =
          self
            .thumbnails
            .clip_frame(self.source_dir.as_deref(), clip, source_ms, window, cx)?;
        Some(
          tape_image(frame, tile.width, height)
            .absolute()
            .left(px(tile.left)),
        )
      });
      div()
        .absolute()
        .left(px(band.left))
        .w(px((band.width - 1.).max(1.)))
        .h_full()
        .overflow_hidden()
        .bg(rgb(if selected { 0x265954 } else { 0x344656 }))
        .border_t_2()
        .border_color(rgb(if selected { ACCENT } else { 0x607b91 }))
        .map(|cell| {
          if let Some(clip) = still {
            let poster = self
              .thumbnails
              .get(self.source_dir.as_deref(), clip, window, cx);
            cell.child(timeline::still_strip(poster, band.width - 1., height, None))
          } else {
            cell.children(frames)
          }
        })
    });
    let pixel = |time| (overview.view.fraction(time) as f32 * overview.width).round();
    // Keep decisions on their exact clip intervals, including a one-pixel
    // indication for a pick too short to get its own poster.
    let mut last = None;
    let flags = overview.rows.clone().filter_map(|row| {
      let entry = &map.entries()[row];
      let flag = self.flags.get(entry.index)?;
      let left = pixel(entry.start_ms).min(overview.width - 1.);
      if last == Some(left) {
        return None;
      }
      last = Some(left);
      Some(
        div()
          .absolute()
          .bottom_0()
          .left(px(left))
          .w(px((pixel(entry.end_ms) - left).max(1.)))
          .h(px(3.))
          .bg(rgb(flag.color())),
      )
    });
    div()
      .absolute()
      .inset_0()
      .overflow_hidden()
      .children(cells)
      .children(flags)
  }

  pub(super) fn recording_button(
    &self,
    band: &Band,
    active: usize,
    cx: &Context<Self>,
  ) -> Option<gpui::Stateful<Div>> {
    let number = band.number?;
    let selected = band.rows.contains(&active);
    let name = self.clip_at(self.visible[band.rows.start]).recording_name();
    let count = band.rows.len();
    let duration = format_time(band.range.end - band.range.start);
    let clips = if count == 1 {
      "1 clip".into()
    } else {
      format!("{count} clips")
    };
    let tip = format!("Frame recording {number}  ·  {name}\n{clips}  ·  {duration}");
    let label = format!("{number:02}");
    let button = div()
      .id(("tape-recording", number))
      .role(gpui::Role::Button)
      .absolute()
      .left(px(band.left))
      .w(px(band.width))
      .h_full()
      .border_r_1()
      .border_color(rgb(BASE))
      .bg(rgb(if selected {
        0x25524f
      } else if number.is_multiple_of(2) {
        0x293848
      } else {
        0x222f3c
      }))
      .flex()
      .items_center()
      .justify_center()
      .gap_1()
      .overflow_hidden()
      .text_size(px(10.))
      .text_color(rgb(if selected { ACCENT } else { TEXT }))
      .when(band.width >= label.len() as f32 * 6. + 4., |d| {
        d.child(label)
      })
      .when(band.width >= 80., |d| {
        d.child(div().text_color(rgb(0xadc0d2)).child(clips))
      })
      .when(band.width >= 156., |d| d.px_1().child(source_label(name)))
      .hover(|s| s.bg(rgb(0x426574)).text_color(rgb(TEXT)))
      .aria_label(tip.clone())
      .tooltip(hint(tip))
      .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
      .on_click(cx.listener(move |v, _, window, cx| {
        cx.stop_propagation();
        let _ = v.frame_recording(number, window, cx);
      }));
    #[cfg(feature = "visual-tests")]
    let button = button.when(self.offscreen, |d| {
      d.child(self.measure_file_button(control::FileButton::FrameRecording, number - 1))
    });
    Some(button)
  }
}
