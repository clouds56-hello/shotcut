use super::*;
use gpui::MouseDownEvent;
use std::{cell::Cell, rc::Rc};

const BLUE: u32 = 0x92caff;
const GOLD: u32 = 0xffc660;

impl Side {
  pub(super) fn color(self) -> u32 {
    match self {
      Self::A => BLUE,
      Self::B => ACCENT,
    }
  }
}

impl Review {
  pub(in crate::review) fn timeline_compare_button(
    &self,
    cx: &Context<Self>,
  ) -> Option<Stateful<Div>> {
    if !self.can_park_tab() {
      return None;
    }
    let preparing = self.drafts.preparing.is_some();
    let pair = self.timeline_pair(Choice::Automatic);
    let enabled = preparing || pair.is_ok();
    let (icon, tip) = if preparing {
      (Icon::Close, "Cancel loading comparison    Esc".to_owned())
    } else {
      let tip = match pair {
        Ok(pair) => format!(
          "Compare this timeline with {} at the playhead    ⇧V",
          pair.label(self, Side::A, true)
        ),
        Err(reason) => format!("Compare at the playhead    {reason}"),
      };
      (Icon::Compare, tip)
    };
    let button = icon_button("compare-timeline", icon, preparing, tip).w(px(26.));
    #[cfg(feature = "visual-tests")]
    let button = button.child(self.measure_monitor("compare-timeline"));
    Some(button.when_else(
      enabled,
      |b| {
        b.on_click(cx.listener(|v, _, w, cx| {
          if !v.cancel_version_load(cx) {
            v.timeline_compare_click(None, w, cx);
          }
        }))
      },
      |b| b.opacity(0.4).cursor_default(),
    ))
  }

  pub(in crate::review) fn saved_edit_picker(&self, cx: &Context<Self>) -> Option<Div> {
    let selected = self.drafts.selected()?;
    let reference = self
      .drafts
      .reference_index()
      .map(|i| self.drafts.versions[i]);
    let preparing = self.drafts.preparing.is_some();
    let available = self.can_open_edit();
    let open = icon_button(
      "open-edit",
      if self.drafts.busy() {
        Icon::Pending
      } else {
        Icon::OpenVersion
      },
      false,
      "Open this saved edit paused    ⇧P",
    )
    .w(px(36.))
    .h(px(23.))
    .when_else(
      available,
      |item| item.on_click(cx.listener(|view, _, window, cx| view.open_edit(window, cx))),
      |item| item.opacity(0.45).cursor_default(),
    );
    let compare = if preparing {
      icon_button(
        "cancel-compare",
        Icon::Close,
        false,
        "Cancel comparison    Esc",
      )
    } else {
      button("compare-versions", "A/B", false)
        .px_0()
        .text_color(rgb(BLUE))
        .tooltip(hint(if reference.is_none() {
          "Choose a reference with the arrows to compare across sequences"
        } else {
          "Compare this reference (A) with the saved edit (B)    ⇧V"
        }))
    }
    .h(px(23.))
    .w(px(36.))
    .flex_none()
    .when_else(
      preparing || (available && reference.is_some()),
      |item| {
        item.on_click(cx.listener(|view, _, window, cx| {
          if !view.cancel_version_load(cx) {
            view.compare_versions(window, cx);
          }
        }))
      },
      |item| item.opacity(0.45).cursor_default(),
    );
    Some(
      div()
        .flex_none()
        .py_1()
        .px_2()
        .bg(rgb(PANEL))
        .border_t_1()
        .border_color(rgb(BORDER))
        .child(self.picker_row(Side::B, Some(selected), cx).child(open))
        .when(self.drafts.versions.len() > 1, |box_| {
          box_.child(self.picker_row(Side::A, reference, cx).child(compare))
        }),
    )
  }

  fn picker_row(&self, side: Side, version: Option<u64>, cx: &Context<Self>) -> Div {
    let reference = side == Side::A;
    let step = |forward: bool| {
      let index = if reference {
        self.drafts.step_reference(forward)
      } else {
        self
          .drafts
          .selected
          .checked_add_signed(if forward { 1 } else { -1 })
          .filter(|&i| i < self.drafts.versions.len())
      };
      let id = match (reference, forward) {
        (true, true) => "newer-ref",
        (true, false) => "older-ref",
        (false, true) => "next-edit",
        (false, false) => "previous-edit",
      };
      let direction = if forward { "newer" } else { "older" };
      let what = if reference { "reference" } else { "saved edit" };
      let mut tip = format!("Select {direction} {what}");
      let target = index.map(|i| self.drafts.versions[i]);
      if let Some(v) = target {
        tip.push_str(&format!(" · {}", self.drafts.version_label(v)));
      }
      icon_button(
        id,
        if forward { Icon::Next } else { Icon::Previous },
        false,
        tip,
      )
      .w(px(24.))
      .h(px(23.))
      .when_else(
        target.is_some() && !self.drafts.busy(),
        |item| {
          item
            .bg(rgb(RAISED))
            .on_click(cx.listener(move |v, _, w, cx| {
              if !v.drafts.busy()
                && let Some(index) = index
                && v.drafts.versions.get(index).copied() == target
              {
                if reference {
                  v.drafts.reference = Some(index);
                } else {
                  v.drafts.select_version(index);
                }
                v.drafts.error = None;
                v.focus_player(w, cx);
                cx.notify();
              }
            }))
        },
        |item| item.opacity(0.35).cursor_default(),
      )
    };
    let value = div()
      .id(if reference {
        "reference-version"
      } else {
        "selected-version"
      })
      .w(px(104.))
      .flex_none()
      .flex()
      .justify_center()
      .items_center()
      .gap_1()
      .text_color(rgb(side.color()));
    let value = if let Some(version) = version {
      value
        .tooltip(hint(self.drafts.version_label(version)))
        .when_some(self.drafts.owner(version), |d, id| {
          d.child(div().truncate().min_w(px(0.)).child(id.to_owned()))
            .child(div().text_color(rgb(MUTED)).child("·"))
        })
        .child(timecode(format!("v{version}")))
    } else {
      value.text_color(rgb(MUTED)).child("—")
    };
    div()
      .h(px(28.))
      .flex()
      .items_center()
      .gap_1()
      .child(div().flex_1().text_color(rgb(MUTED)).child(if reference {
        "Compare with"
      } else {
        "Saved edits"
      }))
      .child(step(false))
      .child(value)
      .child(step(true))
  }

  pub(in crate::review) fn version_surface(
    &self,
    width: Pixels,
    current: Option<&Arc<gpui::RenderImage>>,
    other: Option<&Arc<gpui::RenderImage>>,
    error: Option<&str>,
    cx: &Context<Self>,
  ) -> Option<gpui::AnyElement> {
    let session = self.versions.as_ref()?;
    let frame = self.version_frame();
    if session.displayed_layout(frame) == Layout::Wipe {
      let surface = match (error, current, other) {
        (Some(message), _, _) => player_message(message.to_owned()),
        (None, Some(active), Some(reference)) => self.wipe_surface(session, active, reference, cx),
        _ => player_message("Preparing preview…"),
      };
      return Some(surface.into_any_element());
    }
    // Each split header also needs room for the clock, active audio and
    // frame difference. Keep the distinguishing part of the name readable.
    let narrow = width < px(670.);
    let pane = |side: Side| {
      let active = session.active == side;
      let version = session.version(side);
      let label = side.label();
      let color = side.color();
      let target = session.picture(frame, side);
      let hidden = frame.view == render::View::Program
        && target.is_ok_and(|f| session.all_hidden(&self.tape, side, f));
      let image = if active { current } else { other };
      let screen = div().relative().flex_1().min_h(px(0.)).overflow_hidden();
      let screen = match (error, target, image) {
        (Some(message), _, _) => screen.child(player_message(message.to_owned())),
        (_, Err(miss), _) => {
          let reason = match miss {
            Miss::Missing => "Shot absent",
            Miss::Trimmed => "Frame trimmed out",
            Miss::Ambiguous => "Multiple matching shots",
          };
          screen
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_2()
            .text_color(rgb(MUTED))
            .child(reason)
            .child(
              button("match-by-time", "Match by time", false)
                .tooltip(hint("Compare elapsed time instead    S"))
                .on_click(cx.listener(|v, _, _, cx| v.set_version_mode(Mode::Time, cx))),
            )
        }
        (_, _, Some(image)) => {
          let still = still_image(image.clone());
          if active {
            screen.child(self.viewer_picture(still, 16. / 9., cx))
          } else {
            screen.child(self.projected_picture(still, 16. / 9., false))
          }
        }
        _ => screen.child(player_message("Preparing preview…")),
      };
      let header = div()
        .flex()
        .flex_none()
        .h(px(24.))
        .items_center()
        .gap_2()
        .px_2()
        .when(narrow, |h| h.px_1().gap_1())
        .bg(rgb(if active { RAISED } else { PANEL }))
        .text_color(rgb(color))
        .text_size(px(12.))
        .child(
          div()
            .flex_none()
            .font_weight(gpui::FontWeight::BOLD)
            .child(label),
        )
        .when(hidden, |header| {
          let tip = format!("{label} · All layers hidden at this time");
          header.child(
            div()
              .id(("version-hidden", side as usize))
              .flex_none()
              .aria_label(tip.clone())
              .tooltip(hint(tip))
              .child(Icon::Hidden.glyph(GOLD).size(px(14.))),
          )
        })
        .child(
          div()
            .flex_1()
            .min_w(px(0.))
            .truncate()
            .text_ellipsis_middle()
            .text_color(rgb(TEXT))
            .id(("version-identity", side as usize))
            .tooltip(hint(session.pair.label(self, side, false)))
            .child(session.pair.label(self, side, narrow)),
        )
        .when(active, |bar| {
          let audio = if self.muted {
            Icon::Muted
          } else {
            Icon::Volume
          };
          bar
            .children(self.difference_button(width < px(550.), cx))
            .child(audio.glyph(color).size(px(15.)))
        })
        .when(
          target.is_ok_and(|f| f.time == version.timeline.duration()),
          |bar| {
            let end = if session.held_end(frame.time) == Some(side) {
              "Held"
            } else {
              "End"
            };
            bar.child(div().flex_none().text_color(rgb(GOLD)).child(end))
          },
        )
        .children(target.ok().map(|f| {
          let clock = match session.mode {
            Mode::Source => version
              .timeline
              .visible_source(f)
              .map(|(_, source)| format!("SRC {}", format_time(source)))
              .unwrap_or_else(|| "—".into()),
            Mode::Time => playhead::format(f.time),
          };
          timecode(clock).text_size(px(11.))
        }));
      let pane = div()
        .id(("version-pane", side as usize))
        .flex_1()
        .min_w(px(0.))
        .relative()
        .flex()
        .flex_col()
        .overflow_hidden()
        .border_1()
        .border_color(rgb(if active { color } else { BORDER }))
        .child(header)
        .child(screen)
        .when(!active && target.is_ok(), |pane| {
          pane
            .role(gpui::Role::Button)
            .aria_label(format!("Activate version {label}"))
            .cursor_pointer()
            .hover(move |s| s.border_color(rgb(color)))
            .on_click(cx.listener(move |v, _, window, cx| {
              v.focus_player(window, cx);
              v.switch_version(side, false, cx);
            }))
        });
      #[cfg(feature = "visual-tests")]
      let pane = pane.child(self.measure_monitor(match side {
        Side::A => "version-left",
        Side::B => "version-right",
      }));
      pane
    };
    Some(
      div()
        .absolute()
        .inset_0()
        .flex()
        .gap(px(2.))
        .child(pane(Side::A))
        .child(pane(Side::B))
        .into_any_element(),
    )
  }

  fn last_common_button(
    &self,
    session: &Session,
    frame: Frame,
    cx: &Context<Self>,
  ) -> Option<Stateful<Div>> {
    let side = session.held_end(frame.time)?.label();
    let at = session.last_common_ms()?;
    let button = icon_button(
      "version-common-end",
      Icon::LastSharedFrame,
      false,
      format!(
        "Go to the last shared frame    {side} held at end · {}",
        playhead::format(at)
      ),
    )
    .w(px(24.));
    #[cfg(feature = "visual-tests")]
    let button = button.child(self.measure_monitor("version-common-end"));
    Some(button.when_else(
      self.tape.dragging(),
      |b| b.opacity(0.45).cursor_default(),
      |b| {
        b.on_click(cx.listener(move |v, _, w, cx| {
          v.clear_skim(cx);
          v.select_timeline(cx);
          v.seek_tape(at, 0., cx);
          v.focus_player(w, cx);
          cx.notify();
        }))
      },
    ))
  }

  pub(in crate::review) fn version_header(
    &self,
    width: Pixels,
    inspector: bool,
    cx: &Context<Self>,
  ) -> Option<Div> {
    let session = self.versions.as_ref()?;
    // Wipe mode has an extra reverse button and a position readout.
    let available = width
      - px(if session.layout == Layout::Wipe {
        66.
      } else {
        0.
      });
    let compact = available < px(834.);
    let tight = available < px(555.);
    let active = session.active;
    let frame = self.version_frame();
    let target = session.target(frame);
    let other = active.other().label();
    let can_switch = target.is_ok() && !self.tape.dragging();
    let outdated = self.comparison_outdated();
    let message = match target {
      _ if outdated => Some("Timeline updated · Esc to return".to_owned()),
      Err(Miss::Missing) => Some(format!("Shot absent in {other}")),
      Err(Miss::Trimmed) => Some(format!("Trimmed out of {other}")),
      Err(Miss::Ambiguous) => Some(format!("Several matches in {other}. Choose Time.")),
      Ok(_) => session.held_end(frame.time).map(|side| {
        let held = side.label();
        if session.layout == Layout::Wipe {
          format!("{held} held at end · Wipe paused")
        } else {
          format!("{held} held at end")
        }
      }),
    };
    let side_button = |side: Side| {
      let label = side.label();
      let selected = active == side;
      let tip = if !selected && target.is_err() {
        format!("No matching frame. Choose Time or play {label} from the start with Shift-{label}")
      } else {
        format!("Switch to {label}    {label}     Play from beginning    Shift-{label}")
      };
      let short = compact || session.pair.reference_sequence.is_some();
      let name = format!("{label}  {}", session.pair.label(self, side, short));
      button(("select-version", side as usize), name, selected)
        .h(px(24.))
        .min_w(px(if compact { 46. } else { 60. }))
        .max_w(px(if tight { 74. } else { 134. }))
        .when(tight, |b| b.px_1().text_size(px(11.)))
        .role(gpui::Role::Button)
        .aria_label(format!(
          "{label} · {}",
          session.pair.label(self, side, false)
        ))
        .text_color(rgb(side.color()))
        .tooltip(hint(format!(
          "{}    {tip}",
          session.pair.label(self, side, false)
        )))
        .when(selected, |item| {
          item.border_1().border_color(rgb(side.color()))
        })
        .when_else(
          selected || can_switch,
          |item| {
            item.on_click(cx.listener(move |view, _, _, cx| view.switch_version(side, false, cx)))
          },
          |item| item.cursor_default().opacity(0.45),
        )
    };
    let mode_button = |mode: Mode| {
      let (id, name, tip) = match mode {
        Mode::Source => (
          "sync-source",
          "Source",
          "Match the same shot and source frame    S",
        ),
        Mode::Time => (
          "sync-time",
          "Time",
          "Match elapsed time from the start of each edit    S",
        ),
      };
      let selected = session.mode == mode;
      button(id, name, selected)
        .h(px(24.))
        .flex_none()
        .when(tight, |b| b.px_1().text_size(px(11.)))
        .role(gpui::Role::Button)
        .aria_label(tip)
        .tooltip(hint(tip))
        .when(selected, |item| item.text_color(rgb(ACCENT)))
        .on_click(cx.listener(move |view, _, _, cx| view.set_version_mode(mode, cx)))
    };
    let selected_edit = session.pair.label(self, active, false);
    let working = session.pair.timeline.is_some();
    let can_open = !working || (!outdated && (active == Side::B || can_switch));
    let edit_tip = if !working {
      format!("Edit {selected_edit} at the current frame    E")
    } else if outdated {
      "The timeline changed. Return to the latest edit    Esc".into()
    } else if can_open {
      self.return_target().map_or_else(
        || "Open the B frame on the timeline    E".to_owned(),
        |target| format!("Open the B frame on the {}    E", target.destination()),
      )
    } else {
      "No matching frame on the timeline".into()
    };
    let warning = message.is_some();
    let status = message.unwrap_or_else(|| {
      let a = session.version(Side::A).timeline.duration();
      let b = session.version(Side::B).timeline.duration();
      let delta = a.abs_diff(b) as f64 / 1000.;
      match a.cmp(&b) {
        std::cmp::Ordering::Equal if tight => String::new(),
        std::cmp::Ordering::Equal if compact => "Same length".to_owned(),
        std::cmp::Ordering::Equal => "Equal duration".to_owned(),
        std::cmp::Ordering::Greater if compact => format!("B −{delta:.3} s"),
        std::cmp::Ordering::Less if compact => format!("B +{delta:.3} s"),
        std::cmp::Ordering::Greater => format!("B is {delta:.3} s shorter"),
        std::cmp::Ordering::Less => format!("B is {delta:.3} s longer"),
      }
    });
    Some(
      section_header_row()
        .when(!tight, |d| {
          d.child(
            div()
              .flex_none()
              .font_weight(gpui::FontWeight::SEMIBOLD)
              .child("A/B"),
          )
        })
        .gap(px(if compact { 3. } else { 7. }))
        .when(compact, |d| d.px_1())
        .child(self.comparison_tools(session, compact, cx))
        .child(side_button(Side::A))
        .child(side_button(Side::B))
        .when(!compact, |d| {
          d.child(div().ml_2().text_color(rgb(MUTED)).child("Match"))
        })
        .child(mode_button(Mode::Source))
        .child(mode_button(Mode::Time))
        .children(self.last_common_button(session, frame, cx))
        .child(
          div()
            .flex_1()
            .min_w(px(0.))
            .truncate()
            .text_color(rgb(if warning { GOLD } else { MUTED }))
            .id("version-comparison-status")
            .aria_label(status.clone())
            .tooltip(hint(status.clone()))
            .child(if tight && warning {
              match target {
                _ if outdated => "Updated",
                Err(Miss::Missing) => "Missing",
                Err(Miss::Trimmed) => "Trimmed",
                Err(Miss::Ambiguous) => "Multiple",
                Ok(_) => "Held",
              }
              .into()
            } else {
              status
            }),
        )
        .children(self.pair_changes_button(inspector, cx))
        .child(
          icon_button("edit-current-version", Icon::Edit, false, edit_tip).when_else(
            can_open,
            |b| b.on_click(cx.listener(|view, _, _, cx| view.edit_active_version(cx))),
            |b| b.opacity(0.4).cursor_default(),
          ),
        )
        .child(self.back_to_review_button(cx)),
    )
  }

  pub(in crate::review) fn comparison_tracks(
    &self,
    tape: Div,
    height: Pixels,
    viewer_width: Pixels,
    notes_below: bool,
  ) -> Div {
    let Some(session) = &self.versions else {
      return tape;
    };
    // Reserve space for both monitors even when switching from a single
    // video to a layered cut. One scroll offset follows the active side.
    let scroll = &session.track_scroll;
    // Allow for project, monitor, identity and transport bars plus a
    // pair of 16:9 pictures. Wider windows still need space to scrub.
    let height = f32::from(height);
    let pair_height = 176. + f32::from(viewer_width) * 9. / 32.;
    let mut limit = height - pair_height.min(height * 0.58);
    if notes_below {
      limit -= 112.;
    }
    if self.active_panels().viewer_tools {
      limit -= viewer::TOOLS_HEIGHT;
    }
    let body = div()
      .id("comparison-tracks")
      .relative()
      .flex_none()
      .flex()
      .flex_col()
      .max_h(px(limit.max(82.).floor()))
      .overflow_y_scroll()
      .track_scroll(scroll)
      .child(tape);
    let panel = div()
      .flex_none()
      .relative()
      .child(body)
      .child(workspace::scroll_indicator(scroll));
    #[cfg(feature = "visual-tests")]
    let panel = panel.when(self.offscreen, |d| {
      d.child(self.measure_monitor("pair-tracks-viewport"))
    });
    panel
  }

  pub(in crate::review) fn version_tracks(&self, width: Pixels, cx: &Context<Self>) -> Option<Div> {
    let session = self.versions.as_ref()?;
    let duration = session
      .versions
      .iter()
      .map(|v| v.timeline.duration())
      .max()?
      .max(1);
    let frame = self.version_frame();
    let show_mix = width >= px(1010.);
    let lane_width = (f32::from(width) - 36. - 201. - if show_mix { 224. } else { 0. }).max(1.);
    let x = |ms| (lane_width * (ms as f64 / duration as f64) as f32).round();
    let lane = |side: Side| {
      let version = session.version(side);
      let timeline = &version.timeline;
      let active = side == session.active;
      let picture = session.picture(frame, side).ok();
      let time = picture.map(|f| f.time);
      let row = picture
        .and_then(|f| timeline.visible_source(f))
        .map(|(row, _)| row);
      let cells = timeline.spans().iter().enumerate().filter_map(|(i, span)| {
        let left = x(span.tape.start);
        let width = x(span.tape.end) - left;
        if width < 1. {
          return None;
        }
        let selected = row == Some(i);
        let color = match (side, selected) {
          (Side::A, true) => 0x345b81,
          (Side::B, true) => 0x25615d,
          (Side::A, false) => 0x263848,
          (Side::B, false) => 0x203939,
        };
        Some(
          div()
            .absolute()
            .left(px(left))
            .w(px((width - 1.).max(1.)))
            .h_full()
            .bg(rgb(color))
            .text_color(rgb(if selected { TEXT } else { MUTED }))
            .flex()
            .items_center()
            .overflow_hidden()
            .when(width > 23., |cell| {
              let label = if width >= 87. {
                format!(
                  "{:02}   {}",
                  i + 1,
                  self.library.clips[span.clip_index].source_file
                )
              } else {
                format!("{:02}", i + 1)
              };
              cell.child(div().px_1().text_size(px(10.)).truncate().child(label))
            }),
        )
      });
      let geometry = Rc::new(Cell::new(None::<Bounds<Pixels>>));
      let down = geometry.clone();
      let total = timeline.duration();
      let track = div()
        .relative()
        .flex_none()
        .w(px(lane_width))
        .h(px(20.))
        .bg(rgb(0x0d1013))
        .child(
          div()
            .relative()
            .cursor_pointer()
            .h_full()
            .w(px(x(total).max(1.)))
            .child(
              canvas(
                move |bounds, _, _| geometry.set(Some(bounds)),
                |_, (), _, _| {},
              )
              .absolute()
              .size_full(),
            )
            .children(cells)
            .when_some(time, |lane, ms| {
              lane.child(
                div()
                  .absolute()
                  .left(px(x(ms) - 1.))
                  .w(px(2.))
                  .h_full()
                  .bg(rgb(if active { PLAYHEAD } else { side.color() })),
              )
            })
            .on_mouse_down(
              MouseButton::Left,
              cx.listener(move |view, event: &MouseDownEvent, window, cx| {
                if let Some(bounds) = down.get() {
                  let frac = ((event.position.x - bounds.left()) / bounds.size.width.max(px(1.)))
                    .clamp(0., 1.);
                  view.focus_player(window, cx);
                  view.show_version(
                    side,
                    (total as f64 * f64::from(frac)).round() as u64,
                    0.,
                    cx,
                  );
                }
              }),
            ),
        );
      div()
        .flex()
        .items_center()
        .h(px(22.))
        .gap(px(6.))
        .child(
          button(
            ("play-version", side as usize),
            format!("▶  {}", side.label()),
            active,
          )
          .flex_none()
          .w(px(43.))
          .h(px(20.))
          .px_0()
          .text_size(px(11.))
          .text_color(rgb(side.color()))
          .tooltip(hint(format!(
            "Play {} from the beginning    Shift-{}",
            side.label(),
            side.label()
          )))
          .on_click(cx.listener(move |view, _, _, cx| view.switch_version(side, true, cx))),
        )
        .child(
          timecode(time.map_or_else(|| "—".to_owned(), format_time))
            .text_size(px(11.))
            .w(px(61.))
            .text_color(rgb(side.color())),
        )
        .child(
          timecode(format!("/ {}", format_time(total)))
            .text_size(px(11.))
            .w(px(79.))
            .text_color(rgb(MUTED)),
        )
        .child(track)
        .when(show_mix, |lane| {
          lane.child(
            div()
              .flex_1()
              .truncate()
              .text_size(px(11.))
              .text_color(rgb(if active { 0xd4baff } else { MUTED }))
              .child(version.mix.clone()),
          )
        })
    };
    Some(
      div()
        .flex()
        .flex_none()
        .flex_col()
        .pt(px(5.))
        .pb(px(4.))
        .border_b_1()
        .border_color(rgb(BORDER))
        .child(lane(Side::A))
        .child(lane(Side::B)),
    )
  }
}
