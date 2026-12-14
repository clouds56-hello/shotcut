use super::*;
use gpui::ClickEvent;
use std::ops::Range;

const LILAC: u32 = 0xd4baff;
const PURPLE: u32 = 0x413357;

impl Music {
  pub(in crate::review) fn attached(&self) -> bool {
    self.track.is_some()
  }

  pub(in crate::review) fn lane(&self, viewport: Range<u64>) -> Option<Div> {
    let track = self.track.as_ref()?;
    Some(
      div()
        .relative()
        .overflow_hidden()
        .bg(rgb(0x14101c))
        .when(!track.mix.enabled, |lane| lane.opacity(0.4))
        .when_some(track.placement.slice(viewport), |lane, part| {
          lane.child(
            waveforms::music_wave(track.peaks.clone(), part.source.clone())
              .when(track.hits.visible, |wave| {
                wave.child(track.hits.markers(part.source))
              })
              .absolute()
              .left(relative(part.left))
              .w(relative(part.width))
              .h_full(),
          )
        }),
    )
  }
}

#[derive(Clone, Copy)]
enum Change {
  Solo,
  Volume(i8),
  Move(i64),
  Reset,
  Align,
  Remove,
}

impl Review {
  fn edit_music(&mut self, change: Change, window: &mut Window, cx: &mut Context<Self>) {
    let duration = self.tape_duration();
    let at = self
      .comparison_join()
      .unwrap_or_else(|| self.tape_position());
    let Some(track) = &mut self.music.track else {
      return;
    };
    self.music.error = None;
    match change {
      Change::Remove => self.music = Music::default(),
      Change::Solo => track.mix.set_solo(!track.mix.solo_active()),
      Change::Volume(delta) => {
        track.mix.level = track.mix.level.saturating_add_signed(delta).min(100);
      }
      Change::Move(_) | Change::Reset | Change::Align => {
        let start = match change {
          Change::Move(delta) => track.placement.start_ms.saturating_add(delta),
          Change::Align => i64::try_from(at).unwrap_or(i64::MAX),
          _ => 0,
        };
        track.placement.move_to(start, duration);
        track.hits.clear_undo();
        // Honor even a 10 ms nudge, regardless of normal playback tolerance.
        self.music.pause();
      }
    }
    self.focus_player(window, cx);
    self.sync_music(cx);
    cx.notify();
  }

  pub(in crate::review) fn music_notice(&self, cx: &Context<Self>) -> Option<Div> {
    let loading = self.music.loading();
    let unresolved = self.music.unresolved.is_some() && !loading;
    let message = if loading {
      "Reading music…"
    } else {
      self
        .music
        .error
        .as_deref()
        .or(unresolved.then_some(MISSING_MUSIC))?
    };
    Some(
      div()
        .flex()
        .items_center()
        .gap_3()
        .flex_none()
        .px_3()
        .h(px(30.))
        .bg(rgb(if loading { PURPLE } else { 0x492d24 }))
        .child(div().min_w(px(0.)).truncate().child(message.to_owned()))
        .when(unresolved, |row| {
          row
            .child(
              icon_button(
                "relink-music",
                Icon::Folder,
                false,
                "Choose music and keep the saved offset and mix    M",
              )
              .on_click(cx.listener(|view, _, window, cx| view.choose_music(window, cx))),
            )
            .child(
              icon_button(
                "remove-missing-music",
                Icon::Trash,
                false,
                "Remove this music reference from the current preview",
              )
              .on_click(cx.listener(|view, _, _, cx| view.restore_music(None, cx))),
            )
        })
        .when(!unresolved, |row| {
          row.child(
            icon_button(
              "cancel-music",
              Icon::Close,
              false,
              if loading {
                "Cancel loading music"
              } else {
                "Dismiss music message"
              },
            )
            .on_click(cx.listener(|view, _, _, cx| {
              view.music.loading = None;
              view.music.error = None;
              cx.notify();
            })),
          )
        }),
    )
  }

  pub(in crate::review) fn add_music_button(&self, cx: &Context<Self>) -> Option<Stateful<Div>> {
    if self.music.attached() || self.music.loading() || self.music.unresolved.is_some() {
      return None;
    }
    Some(
      icon_button(
        "add-music",
        Icon::AddMusic,
        false,
        "Choose music for the tape    M",
      )
      .on_click(cx.listener(|view, _, window, cx| view.choose_music(window, cx))),
    )
  }

  pub(in crate::review) fn music_controls(
    &self,
    width: Pixels,
    position: u64,
    cx: &Context<Self>,
  ) -> Option<Div> {
    let track = self.music.track.as_ref()?;
    let name = track
      .path
      .file_name()
      .unwrap_or_default()
      .to_string_lossy()
      .into_owned();
    let comparing = self.comparison_join().is_some();
    let mix = track.mix;
    let start = track.placement.start_ms;
    let offset = format!(
      "{}{}",
      if start < 0 {
        "−"
      } else if start > 0 {
        "+"
      } else {
        ""
      },
      format_time(start.unsigned_abs())
    );
    let edit = |id: &'static str, icon: Icon, tip: &'static str, change: Change| {
      let selected = matches!(change, Change::Solo) && mix.solo_active();
      let at_limit = matches!(change, Change::Volume(d) if (d > 0 && mix.level == 100) || (d < 0 && mix.level == 0));
      icon_button(id, icon, selected, tip)
        .h(px(22.))
        .w(px(24.))
        .when_else(
          at_limit,
          |item| item.opacity(0.38).cursor_default(),
          |item| {
            item.on_click(cx.listener(move |view, event: &ClickEvent, window, cx| {
              let change = match change {
                Change::Move(delta) if event.modifiers().shift => Change::Move(delta / 10),
                _ => change,
              };
              view.edit_music(change, window, cx);
            }))
          },
        )
    };
    let outside = self.preview.is_some()
      && mix.enabled
      && track.placement.slice(0..self.tape_duration()).is_none();
    let clock = track.placement.source_at(position).map_or_else(
      || {
        if i128::from(position) < i128::from(start) {
          "Waiting".into()
        } else {
          "Ended".into()
        }
      },
      format_time,
    );
    Some(
      div()
        .h(px(28.))
        .flex_none()
        .flex()
        .items_center()
        .gap_1()
        .pt(px(3.))
        .child(
          icon_button(
            "music-toggle",
            if mix.enabled {
              Icon::Music
            } else {
              Icon::MusicOff
            },
            mix.enabled,
            if mix.enabled {
              "Disable music    M"
            } else {
              "Enable music    M"
            },
          )
          .h(px(22.))
          .w(px(27.))
          .on_click(cx.listener(|view, _, window, cx| view.music_key(false, window, cx))),
        )
        .child(
          div()
            .id("replace-music")
            .role(gpui::Role::Button)
            .aria_label(format!("Replace music file {name}"))
            .aria_description("Choose another music file    Shift-M")
            .flex_1()
            .min_w(px(0.))
            .truncate()
            .text_ellipsis_middle()
            .text_color(rgb(if mix.enabled { LILAC } else { MUTED }))
            .cursor_pointer()
            .hover(|item| item.text_color(rgb(TEXT)))
            .tooltip(hint(format!("{name}    Choose another file    Shift-M")))
            .child(name)
            .on_click(cx.listener(|view, _, window, cx| view.choose_music(window, cx))),
        )
        .when(width >= px(760.), |row| {
          let label = if outside {
            "Outside edit".into()
          } else if comparing {
            format!("At cut  {clock}")
          } else {
            clock
          };
          row.child(
            timecode(label)
              .text_color(rgb(if outside { 0xffc660 } else { MUTED }))
              .mr_2(),
          )
        })
        .child(
          icon_button(
            "music-hits",
            Icon::MusicHits,
            track.hits.visible,
            if track.hits.visible {
              "Hide detected music hits    H"
            } else {
              "Show detected music hits    H"
            },
          )
          .h(px(22.))
          .w(px(26.))
          .on_click(cx.listener(|view, _, window, cx| view.hits_key(false, window, cx))),
        )
        .child(edit(
          "music-solo",
          Icon::SoloMusic,
          if mix.solo_active() {
            "End music solo and listen to source audio too"
          } else {
            "Solo music and mute source audio"
          },
          Change::Solo,
        ))
        .child(div().mx_1().w(px(1.)).h(px(16.)).bg(rgb(BORDER)))
        .child(edit(
          "music-down",
          Icon::Minus,
          "Lower music by five percentage points",
          Change::Volume(-5),
        ))
        .child(timecode(format!("{}%", mix.level)).w(px(38.)).text_center())
        .child(edit(
          "music-up",
          Icon::Add,
          "Raise music by five percentage points",
          Change::Volume(5),
        ))
        .child(div().mx_1().w(px(1.)).h(px(16.)).bg(rgb(BORDER)))
        .when(width >= px(660.), |row| {
          row.child(div().flex_none().text_color(rgb(MUTED)).child("Start"))
        })
        .child(edit(
          "music-earlier",
          Icon::Previous,
          "Move music 100 ms earlier    Shift-click for 10 ms",
          Change::Move(-100),
        ))
        .child(
          button("music-reset", offset.clone(), false)
            .role(gpui::Role::Button)
            .aria_label(format!("Music offset {offset}. Reset to zero"))
            .flex_none()
            .h(px(21.))
            .px_1()
            .font_family("Menlo")
            .tooltip(hint("Reset music to the start of the tape"))
            .on_click(
              cx.listener(|view, _, window, cx| view.edit_music(Change::Reset, window, cx)),
            ),
        )
        .child(edit(
          "music-later",
          Icon::Next,
          "Move music 100 ms later    Shift-click for 10 ms",
          Change::Move(100),
        ))
        .when(width >= px(610.), |row| {
          row.child(edit(
            "music-align",
            Icon::MusicStart,
            if comparing {
              "Start music at the proposed cut"
            } else {
              "Start music at the playhead"
            },
            Change::Align,
          ))
        })
        .child(edit(
          "remove-music",
          Icon::Close,
          "Remove music from this preview",
          Change::Remove,
        )),
    )
  }
}
