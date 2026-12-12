use crate::{
  library::{self, Clip, Library, TimePoint, format_time},
  media,
  player::{Player, Snapshot},
  search::{SearchChanged, SearchInput},
};
use gpui::{
  App, Bounds, ClipboardItem, Context, Div, Entity, FocusHandle, KeyBinding, MouseButton,
  PathPromptOptions, Pixels, ScrollStrategy, SharedString, Stateful, Subscription, Task,
  UniformListScrollHandle, Window, actions, canvas, div, prelude::*, px, relative, rgb,
  uniform_list,
};
use std::{cell::Cell, path::PathBuf, rc::Rc, time::Duration};

const BASE: u32 = 0x14181b;
const PANEL: u32 = 0x1a2024;
const BORDER: u32 = 0x303b41;
const TEXT: u32 = 0xf0f2ed;
const MUTED: u32 = 0xa4b0b3;
const ACCENT: u32 = 0xc1e8aa;
const SELECTED: u32 = 0x27372e;

actions!(clip_review, [FocusSearch, ReloadClips, TogglePlayback]);

pub fn install_key_bindings(cx: &mut App) {
  cx.bind_keys([
    KeyBinding::new("cmd-f", FocusSearch, Some("ClipReview")),
    KeyBinding::new("cmd-r", ReloadClips, Some("ClipReview")),
    KeyBinding::new("space", TogglePlayback, Some("ClipReview && !ClipSearch")),
  ]);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Usage {
  All,
  Used,
  Unused,
}

impl Usage {
  const OPTIONS: [(Self, &'static str); 3] = [
    (Self::All, "All clips"),
    (Self::Used, "Used"),
    (Self::Unused, "Unused"),
  ];

  fn matches(self, clip: &Clip) -> bool {
    match self {
      Self::All => true,
      Self::Used => !clip.used_in.is_empty(),
      Self::Unused => clip.used_in.is_empty(),
    }
  }
}

enum MediaState {
  Empty,
  Loading,
  Loaded,
  Failed(String),
}

struct Scrub {
  source_ms: u64,
  resume: bool,
}

#[derive(Clone, Copy)]
enum Directory {
  Clips,
  Source,
}

pub struct Review {
  clips_dir: PathBuf,
  source_dir: Option<PathBuf>,
  library: Library,
  search_index: Vec<String>,
  visible: Vec<usize>,
  selected: Option<usize>,
  point_index: Option<usize>,
  usage: Usage,
  score: Option<u8>,
  search: Entity<SearchInput>,
  focus: FocusHandle,
  scroll: UniformListScrollHandle,
  load_generation: u64,
  media_generation: u64,
  loading: bool,
  load_error: Option<String>,
  status: Option<String>,
  player: Result<Player, String>,
  media: MediaState,
  snapshot: Snapshot,
  scrub: Option<Scrub>,
  muted: bool,
  _poll_player: Task<()>,
  _search_subscription: Subscription,
}

impl Review {
  pub fn new(
    clips_dir: PathBuf,
    source_dir: Option<PathBuf>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Self {
    let search = cx.new(SearchInput::new);
    let subscription = cx.subscribe(&search, |view, _, _: &SearchChanged, cx| {
      view.filter(cx, false);
    });
    let focus = cx.focus_handle();
    let player = Player::new(window, cx).inspect(|player| {
      let surface = player.view();
      surface.reserve_action::<FocusSearch>();
      surface.reserve_action::<ReloadClips>();
      surface.reserve_action::<TogglePlayback>();
    });
    let poll_player = cx.spawn(async move |view, cx| {
      loop {
        cx.background_executor()
          .timer(Duration::from_millis(80))
          .await;
        if view.update(cx, |view, cx| view.refresh_player(cx)).is_err() {
          break;
        }
      }
    });
    let mut view = Self {
      clips_dir,
      source_dir,
      library: Library {
        clips: Vec::new(),
        errors: Vec::new(),
      },
      search_index: Vec::new(),
      visible: Vec::new(),
      selected: None,
      point_index: None,
      usage: Usage::All,
      score: None,
      search,
      focus,
      scroll: UniformListScrollHandle::new(),
      load_generation: 0,
      media_generation: 0,
      loading: false,
      load_error: None,
      status: None,
      player,
      media: MediaState::Empty,
      snapshot: Snapshot::default(),
      scrub: None,
      muted: false,
      _poll_player: poll_player,
      _search_subscription: subscription,
    };
    view.reload(cx);
    view
  }

  fn current(&self) -> Option<&Clip> {
    self
      .selected
      .and_then(|index| self.library.clips.get(index))
  }

  fn point<'a>(&self, clip: &'a Clip) -> Option<&'a TimePoint> {
    clip.time_points.get(self.point_index?)
  }

  pub fn focus_search(&self, window: &mut Window, cx: &mut Context<Self>) {
    cx.focus_view(&self.search, window);
  }

  fn reload(&mut self, cx: &mut Context<Self>) {
    let path = self.clips_dir.clone();
    self.load_generation += 1;
    let generation = self.load_generation;
    self.loading = true;
    self.load_error = None;
    cx.notify();
    let work = cx.background_spawn(async move {
      library::load(&path).map(|library| {
        let search_index = library.clips.iter().map(search_text).collect();
        (library, search_index)
      })
    });
    cx.spawn(async move |view, cx| {
      let result = work.await;
      let _ = view.update(cx, |view, cx| {
        if view.load_generation != generation {
          return;
        }
        view.loading = false;
        match result {
          Ok((library, search_index)) => {
            let retain = view.current().map(|clip| clip.segment_id.clone());
            view.library = library;
            view.search_index = search_index;
            view.selected = retain.and_then(|id| {
              view
                .library
                .clips
                .iter()
                .position(|clip| clip.segment_id == id)
            });
            view.point_index = None;
            view.filter(cx, true);
          }
          Err(error) => {
            view.load_error = Some(format!("Could not load clips: {error}"));
            view.search_index.clear();
            view.library = Library {
              clips: Vec::new(),
              errors: Vec::new(),
            };
            view.filter(cx, true);
          }
        }
      });
    })
    .detach();
  }

  fn filter(&mut self, cx: &mut Context<Self>, reload_media: bool) {
    let query = self.search.read(cx).query().trim().to_lowercase();
    let terms: Vec<_> = query.split_whitespace().collect();
    self.visible = self
      .library
      .clips
      .iter()
      .enumerate()
      .filter_map(|(index, clip)| {
        (self.usage.matches(clip)
          && self
            .score
            .is_none_or(|score| clip.image_quality.score == score)
          && terms
            .iter()
            .all(|term| self.search_index[index].contains(term)))
        .then_some(index)
      })
      .collect();
    let previous = self.selected;
    self.selected = self
      .selected
      .filter(|value| self.visible.contains(value))
      .or_else(|| self.visible.first().copied());
    if reload_media || self.selected != previous {
      self.point_index = None;
      self.load_media(cx);
    }
    if let Some(position) = self
      .selected
      .and_then(|selected| self.visible.iter().position(|index| *index == selected))
    {
      self
        .scroll
        .scroll_to_item(position, ScrollStrategy::Nearest);
    }
    cx.notify();
  }

  fn choose_dir(&self, kind: Directory, cx: &mut Context<Self>) {
    let pick = cx.prompt_for_paths(PathPromptOptions {
      files: false,
      directories: true,
      multiple: false,
      prompt: Some(
        match kind {
          Directory::Clips => "Choose clip JSON folder",
          Directory::Source => "Choose source video folder",
        }
        .into(),
      ),
    });
    cx.spawn(async move |view, cx| {
      let result = pick.await;
      let _ = view.update(cx, |view, cx| match result {
        Ok(Ok(Some(paths))) => {
          if let Some(path) = paths.into_iter().next() {
            view.status = None;
            match kind {
              Directory::Clips => {
                view.clips_dir = path;
                view.reload(cx);
              }
              Directory::Source => {
                view.source_dir = Some(path);
                view.load_media(cx);
              }
            }
          }
        }
        Ok(Err(error)) => {
          view.status = Some(format!("Could not open the folder picker: {error}"));
          cx.notify();
        }
        _ => {}
      });
    })
    .detach();
  }

  fn select(&mut self, index: usize, cx: &mut Context<Self>) {
    if self.selected != Some(index) {
      self.selected = Some(index);
      self.point_index = None;
      self.status = None;
      self.load_media(cx);
    }
  }

  fn move_selection(&mut self, direction: isize, cx: &mut Context<Self>) {
    let Some(position) = self
      .selected
      .and_then(|selected| self.visible.iter().position(|index| *index == selected))
    else {
      return;
    };
    let Some(target) = position.checked_add_signed(direction) else {
      return;
    };
    if let Some(&index) = self.visible.get(target) {
      self.select(index, cx);
      self.scroll.scroll_to_item(target, ScrollStrategy::Nearest);
    }
  }

  fn set_point(&mut self, index: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
    self.focus.focus(window, cx);
    self.point_index = index;
    self.status = None;
    let source_ms = self.current().map(|clip| self.selected_time(clip));
    if let (Ok(player), Some(source_ms)) = (&mut self.player, source_ms)
      && matches!(self.media, MediaState::Loaded)
    {
      self.scrub = None;
      player.pause();
      player.seek(source_ms);
      self.refresh_player(cx);
    }
    cx.notify();
  }

  fn selected_time(&self, clip: &Clip) -> u64 {
    self
      .point(clip)
      .map_or(clip.start_ms, |point| point.time_ms)
  }

  fn load_media(&mut self, cx: &mut Context<Self>) {
    self.media_generation += 1;
    let generation = self.media_generation;
    self.snapshot = Snapshot::default();
    self.scrub = None;
    self.media = MediaState::Empty;
    let Ok(player) = &mut self.player else {
      cx.notify();
      return;
    };
    player.unload();
    let Some((path, clip)) = self.source_dir.clone().zip(self.current().cloned()) else {
      cx.notify();
      return;
    };
    self.media = MediaState::Loading;
    cx.notify();
    let task = cx.background_spawn(async move { media::prepare_media(&path, &clip) });
    cx.spawn(async move |view, cx| {
      let result = task.await;
      let _ = view.update(cx, |view, cx| {
        if view.media_generation != generation {
          return;
        }
        let Some(at_ms) = view.current().map(|clip| view.selected_time(clip)) else {
          return;
        };
        let Ok(player) = &mut view.player else { return };
        view.media = match result.and_then(|asset| player.load(asset, at_ms)) {
          Ok(()) => MediaState::Loaded,
          Err(error) => MediaState::Failed(error),
        };
        view.refresh_player(cx);
        cx.notify();
      });
    })
    .detach();
  }

  fn refresh_player(&mut self, cx: &mut Context<Self>) {
    if matches!(self.media, MediaState::Loaded)
      && let Ok(player) = &mut self.player
    {
      let snapshot = player.snapshot();
      if self.snapshot != snapshot {
        self.snapshot = snapshot;
        cx.notify();
      }
    }
  }

  fn toggle_playback(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if self.snapshot.ready
      && self.scrub.is_none()
      && let Ok(player) = &mut self.player
    {
      self.focus.focus(window, cx);
      if self.snapshot.playing {
        player.pause();
      } else {
        player.play();
      }
      self.refresh_player(cx);
    }
  }

  fn toggle_mute(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if self.snapshot.ready
      && let Ok(player) = &mut self.player
    {
      self.focus.focus(window, cx);
      self.muted = !self.muted;
      player.set_muted(self.muted);
      cx.notify();
    }
  }

  fn scrub_time(&self, bounds: Bounds<Pixels>, x: Pixels) -> Option<u64> {
    if bounds.size.width <= px(0.) {
      return None;
    }
    let Snapshot {
      start_ms, end_ms, ..
    } = self.snapshot;
    let fraction = ((x - bounds.left()) / bounds.size.width).clamp(0., 1.);
    Some(start_ms + (f64::from(fraction) * (end_ms - start_ms) as f64).round() as u64)
  }

  fn start_scrub(
    &mut self,
    bounds: Bounds<Pixels>,
    x: Pixels,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if !self.snapshot.ready || self.scrub.is_some() {
      return;
    }
    let Some(source_ms) = self.scrub_time(bounds, x) else {
      return;
    };
    let Ok(player) = &mut self.player else { return };
    self.focus.focus(window, cx);
    self.scrub = Some(Scrub {
      source_ms,
      resume: self.snapshot.playing,
    });
    player.pause();
    player.seek(source_ms);
    self.refresh_player(cx);
    cx.notify();
  }

  fn drag_scrub(&mut self, bounds: Bounds<Pixels>, x: Pixels, cx: &mut Context<Self>) {
    if self.scrub.is_none() {
      return;
    }
    let Some(source_ms) = self.scrub_time(bounds, x) else {
      return;
    };
    if let (Some(scrub), Ok(player)) = (&mut self.scrub, &mut self.player)
      && scrub.source_ms != source_ms
    {
      scrub.source_ms = source_ms;
      player.seek(source_ms);
      cx.notify();
    }
  }

  fn end_scrub(&mut self, bounds: Bounds<Pixels>, x: Pixels, cx: &mut Context<Self>) {
    self.drag_scrub(bounds, x, cx);
    let Some(scrub) = self.scrub.take() else {
      return;
    };
    if scrub.resume
      && scrub.source_ms < self.snapshot.end_ms
      && let Ok(player) = &mut self.player
    {
      player.play();
    }
    self.refresh_player(cx);
    cx.notify();
  }

  fn copy_reference(&mut self, cx: &mut Context<Self>) {
    let Some(clip) = self.current() else { return };
    let mut reference = format!(
      "{} {}–{} [clip: {}]",
      clip.source_file,
      format_time(clip.start_ms),
      format_time(clip.end_ms),
      clip.segment_id
    );
    if let Some(point) = self.point(clip) {
      reference.push_str(&format!(
        "\nAt {}: {}",
        format_time(point.time_ms),
        point.description
      ));
    }
    cx.write_to_clipboard(ClipboardItem::new_string(reference));
    self.status = Some("Reference copied.".into());
    cx.notify();
  }

  fn render_toolbar(&self, cx: &mut Context<Self>) -> Div {
    let clip_folder = folder_name(&self.clips_dir);
    let source_label = self.source_dir.as_ref().map_or_else(
      || "Choose source media".into(),
      |path| format!("Media: {}", folder_name(path)),
    );
    div()
      .flex()
      .items_center()
      .gap_3()
      .h(px(62.))
      .px_5()
      .flex_none()
      .border_b_1()
      .border_color(rgb(BORDER))
      .bg(rgb(PANEL))
      .child(
        div().flex_1().child(
          div()
            .text_lg()
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .child("Clip Review"),
        ),
      )
      .child(
        button("change-clips", format!("Clips: {clip_folder}"), false)
          .on_click(cx.listener(|view, _, _, cx| view.choose_dir(Directory::Clips, cx))),
      )
      .child(
        button("change-source", source_label, self.source_dir.is_none())
          .on_click(cx.listener(|view, _, _, cx| view.choose_dir(Directory::Source, cx))),
      )
      .child(
        button("refresh", "Refresh", false).on_click(cx.listener(|view, _, _, cx| view.reload(cx))),
      )
  }

  fn sidebar(&self, cx: &mut Context<Self>) -> Div {
    let view = cx.entity();
    let rows = uniform_list("clips", self.visible.len(), move |range, _, cx| {
      let state = view.read(cx);
      range
        .filter_map(|row| {
          let &index = state.visible.get(row)?;
          let clip = &state.library.clips[index];
          let selected = state.selected == Some(index);
          let weak = view.downgrade();
          Some(clip_row(clip, selected).on_click(move |_, _, cx| {
            let _ = weak.update(cx, |view, cx| view.select(index, cx));
          }))
        })
        .collect()
    })
    .track_scroll(&self.scroll)
    .flex_1()
    .min_h(px(0.));

    let status_filters = Usage::OPTIONS
      .into_iter()
      .enumerate()
      .map(|(index, (usage, label))| {
        button(("usage", index), label, self.usage == usage).on_click(cx.listener(
          move |view, _, _, cx| {
            view.usage = usage;
            view.filter(cx, false);
          },
        ))
      });
    let score_filters = (0..=5u8).map(|score| {
      let choice = (score != 0).then_some(score);
      let label = if score == 0 {
        String::from("Any")
      } else {
        score.to_string()
      };
      button(("quality", score as usize), label, self.score == choice).on_click(cx.listener(
        move |view, _, _, cx| {
          view.score = choice;
          view.filter(cx, false);
        },
      ))
    });
    let total = self.library.clips.len();
    let shown = self.visible.len();
    let count = if self.loading {
      "Loading clips…".into()
    } else if total == shown {
      format!("{total} clips")
    } else {
      format!("{shown} of {total} clips")
    };
    let errors = self.library.errors.len();
    div()
      .flex()
      .flex_col()
      .w(px(360.))
      .flex_none()
      .min_h(px(0.))
      .border_r_1()
      .border_color(rgb(BORDER))
      .bg(rgb(PANEL))
      .child(
        div()
          .flex()
          .flex_col()
          .gap_3()
          .p_4()
          .flex_none()
          .border_b_1()
          .border_color(rgb(BORDER))
          .child(self.search.clone())
          .child(div().flex().gap_2().children(status_filters))
          .child(
            div()
              .flex()
              .items_center()
              .gap_2()
              .child(div().text_xs().text_color(rgb(MUTED)).child("Quality"))
              .children(score_filters),
          )
          .child(
            div()
              .flex()
              .items_center()
              .justify_between()
              .text_sm()
              .text_color(rgb(MUTED))
              .child(count)
              .when(errors > 0, |this| {
                this.child(
                  div()
                    .text_color(rgb(0xf2ba8d))
                    .child(format!("{errors} unreadable")),
                )
              }),
          ),
      )
      .child(rows)
  }

  fn scrubber(&self, fraction: f32, cx: &mut Context<Self>) -> Stateful<Div> {
    let bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
    let read_bounds = bounds.clone();
    let down_bounds = bounds.clone();
    let move_bounds = bounds.clone();
    let up_bounds = bounds.clone();
    let enabled = self.snapshot.ready;
    div()
      .id("player-scrubber")
      .relative()
      .w_full()
      .h(px(24.))
      .when(enabled, |track| track.cursor_pointer())
      .child(
        canvas(
          move |geometry, _, _| bounds.set(Some(geometry)),
          |_, (), _, _| {},
        )
        .absolute()
        .size_full(),
      )
      .child(
        div()
          .absolute()
          .left_0()
          .right_0()
          .top(px(10.))
          .h(px(4.))
          .rounded_full()
          .bg(rgb(BORDER))
          .child(
            div()
              .w(relative(fraction))
              .h_full()
              .rounded_full()
              .bg(rgb(ACCENT)),
          ),
      )
      .when(enabled, |track| {
        track.child(
          div()
            .absolute()
            .top(px(7.))
            .left(relative(fraction))
            .ml(px(-5.))
            .size(px(10.))
            .rounded_full()
            .bg(rgb(ACCENT)),
        )
      })
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |view, event: &gpui::MouseDownEvent, window, cx| {
          if let Some(bounds) = down_bounds.get() {
            view.start_scrub(bounds, event.position.x, window, cx);
          }
        }),
      )
      .on_mouse_move(
        cx.listener(move |view, event: &gpui::MouseMoveEvent, _, cx| {
          if let Some(bounds) = move_bounds.get() {
            view.drag_scrub(bounds, event.position.x, cx);
          }
        }),
      )
      .on_mouse_up(
        MouseButton::Left,
        cx.listener(move |view, event: &gpui::MouseUpEvent, _, cx| {
          if let Some(bounds) = up_bounds.get() {
            view.end_scrub(bounds, event.position.x, cx);
          }
        }),
      )
      .on_mouse_up_out(
        MouseButton::Left,
        cx.listener(move |view, event: &gpui::MouseUpEvent, _, cx| {
          if let Some(bounds) = read_bounds.get() {
            view.end_scrub(bounds, event.position.x, cx);
          }
        }),
      )
  }

  fn player_panel(&self, clip: &Clip, height: Pixels, cx: &mut Context<Self>) -> Div {
    let ready = self.snapshot.ready;
    let (start_ms, end_ms) = if ready {
      (self.snapshot.start_ms, self.snapshot.end_ms)
    } else {
      (clip.start_ms, clip.end_ms)
    };
    let source_ms = self
      .scrub
      .as_ref()
      .map_or(self.snapshot.source_ms, |scrub| scrub.source_ms)
      .clamp(start_ms, end_ms);
    let elapsed_ms = source_ms - start_ms;
    let duration_ms = end_ms - start_ms;
    let unavailable = self
      .player
      .as_ref()
      .err()
      .or(self.snapshot.error.as_ref())
      .map(String::as_str)
      .unwrap_or_else(|| match &self.media {
        MediaState::Empty => "Choose the folder containing the original videos.",
        MediaState::Loading | MediaState::Loaded => "Loading video…",
        MediaState::Failed(error) => error,
      });
    let play_label = if self.snapshot.playing {
      "Pause"
    } else if source_ms == end_ms {
      "Replay"
    } else {
      "Play"
    };
    let stage = div()
      .relative()
      .flex_none()
      .w_full()
      .h(height)
      .bg(rgb(0x090d0f))
      .map(|stage| {
        if let Ok(player) = &self.player
          && ready
        {
          stage.child(player.view()).child(
            div()
              .id("player-surface")
              .absolute()
              .inset_0()
              .occlude()
              .cursor_pointer()
              .on_click(cx.listener(|view, _, window, cx| view.toggle_playback(window, cx))),
          )
        } else {
          stage.child(player_message(unavailable.to_owned()))
        }
      });
    let range_label = format!("{} / {}", format_time(elapsed_ms), format_time(duration_ms));
    div()
      .flex()
      .flex_col()
      .flex_none()
      .border_1()
      .border_color(rgb(BORDER))
      .bg(rgb(PANEL))
      .child(stage)
      .child(
        div()
          .flex()
          .flex_col()
          .px_3()
          .pb_2()
          .pt_1()
          .child(self.scrubber(elapsed_ms as f32 / duration_ms as f32, cx))
          .child(
            div()
              .flex()
              .items_center()
              .justify_between()
              .gap_2()
              .text_xs()
              .font_family("Menlo")
              .text_color(rgb(MUTED))
              .child(range_label)
              .child(format!("Source {}", format_time(source_ms))),
          )
          .child(
            div()
              .mt_2()
              .flex()
              .items_center()
              .gap_2()
              .map(|controls| {
                if self.source_dir.is_none() && self.player.is_ok() {
                  controls.child(
                    button("choose-media", "Choose source", true).on_click(
                      cx.listener(|view, _, _, cx| view.choose_dir(Directory::Source, cx)),
                    ),
                  )
                } else {
                  controls
                    .child(
                      transport_button("toggle-playback", play_label, true, ready).on_click(
                        cx.listener(|view, _, window, cx| view.toggle_playback(window, cx)),
                      ),
                    )
                    .child(
                      transport_button(
                        "toggle-mute",
                        if self.muted { "Unmute" } else { "Mute" },
                        false,
                        ready,
                      )
                      .on_click(cx.listener(|view, _, window, cx| view.toggle_mute(window, cx))),
                    )
                }
              })
              .child(
                div()
                  .flex_1()
                  .min_w(px(0.))
                  .truncate()
                  .text_xs()
                  .text_color(rgb(MUTED))
                  .when_some(self.status.clone(), |this, status| this.child(status)),
              )
              .child(
                button("copy-reference", "Copy reference", false)
                  .on_click(cx.listener(|view, _, _, cx| view.copy_reference(cx))),
              ),
          ),
      )
  }

  fn detail(&self, clip: &Clip, height: Pixels, cx: &mut Context<Self>) -> Div {
    let usage = if clip.used_in.is_empty() {
      "Unused".into()
    } else {
      clip
        .used_in
        .iter()
        .map(|edit| edit.replace('_', " "))
        .collect::<Vec<_>>()
        .join(" · ")
    };
    div()
      .flex()
      .flex_col()
      .gap_3()
      .px_5()
      .pt_4()
      .flex_1()
      .min_h(px(0.))
      .min_w(px(0.))
      .child(
        div()
          .flex()
          .items_center()
          .gap_3()
          .text_sm()
          .flex_none()
          .child(
            div()
              .font_family("Menlo")
              .text_color(rgb(ACCENT))
              .child(clip.source_file.clone()),
          )
          .child(
            div()
              .min_w(px(0.))
              .truncate()
              .text_color(rgb(MUTED))
              .child(usage),
          )
          .child(div().flex_1())
          .child(
            button("show-json", "Show JSON", false).on_click(cx.listener(|view, _, _, cx| {
              if let Some(clip) = view.current() {
                cx.reveal_path(&clip.metadata_path);
              }
            })),
          )
          .child(
            button("previous", "Previous", false)
              .on_click(cx.listener(|view, _, _, cx| view.move_selection(-1, cx))),
          )
          .child(
            button("next", "Next", false)
              .on_click(cx.listener(|view, _, _, cx| view.move_selection(1, cx))),
          ),
      )
      .child(self.player_panel(clip, height, cx))
      .child(self.clip_notes(clip, cx))
  }

  fn clip_notes(&self, clip: &Clip, cx: &mut Context<Self>) -> Stateful<Div> {
    let quality = clip.image_quality.score;
    let time_points = clip.time_points.iter().enumerate().map(|(index, point)| {
      let selected = self.point_index == Some(index);
      let time = match point.end_ms {
        Some(end) => format!("{}–{}", format_time(point.time_ms), format_time(end)),
        None => format_time(point.time_ms),
      };
      div()
        .id(("time-point", index))
        .cursor_pointer()
        .flex()
        .items_start()
        .gap_4()
        .px_3()
        .py_2()
        .rounded_md()
        .bg(rgb(if selected { SELECTED } else { PANEL }))
        .hover(|style| style.bg(rgb(0x2b383c)))
        .child(
          div()
            .flex_none()
            .text_sm()
            .font_family("Menlo")
            .text_color(rgb(ACCENT))
            .child(time),
        )
        .child(
          div()
            .flex_1()
            .min_w(px(0.))
            .text_sm()
            .child(point.description.clone()),
        )
        .on_click(cx.listener(move |view, _, window, cx| {
          view.set_point(if selected { None } else { Some(index) }, window, cx)
        }))
    });

    div()
      .id(SharedString::from(format!("notes-{}", clip.segment_id)))
      .flex_1()
      .min_h(px(0.))
      .overflow_y_scroll()
      .flex()
      .flex_col()
      .gap_3()
      .pb_4()
      .child(
        div()
          .flex_none()
          .text_lg()
          .line_height(px(25.))
          .child(clip.description.clone()),
      )
      .child(
        div()
          .flex()
          .gap_3()
          .flex_none()
          .items_start()
          .rounded_md()
          .border_1()
          .border_color(rgb(BORDER))
          .bg(rgb(PANEL))
          .px_3()
          .py_3()
          .child(
            div()
              .flex_none()
              .text_sm()
              .text_color(rgb(ACCENT))
              .child(format!("Image quality {quality}/5")),
          )
          .child(
            div()
              .min_w(px(0.))
              .text_sm()
              .text_color(rgb(MUTED))
              .child(clip.image_quality.reason.clone()),
          ),
      )
      .when(!clip.time_points.is_empty(), |this| {
        this.child(
          div()
            .flex()
            .flex_col()
            .flex_none()
            .gap_2()
            .child(
              div()
                .text_sm()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child("Time points"),
            )
            .children(time_points),
        )
      })
      .when_some(clip.editorial_note.clone(), |this, note| {
        this.child(
          div()
            .flex()
            .flex_col()
            .flex_none()
            .gap_1()
            .child(
              div()
                .text_sm()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child("Editorial note"),
            )
            .child(div().text_sm().text_color(rgb(MUTED)).child(note)),
        )
      })
      .when(!self.library.errors.is_empty(), |this| {
        this.child(self.clip_errors())
      })
  }

  fn clip_errors(&self) -> Div {
    div()
      .flex()
      .flex_none()
      .flex_col()
      .gap_1()
      .text_xs()
      .text_color(rgb(0xf2ba8d))
      .child("Unreadable clip files")
      .children(
        self
          .library
          .errors
          .iter()
          .map(|error| format!("{}: {}", error.file, error.message)),
      )
  }

  fn empty_detail(&self, cx: &mut Context<Self>) -> Div {
    let message = if self.loading {
      "Loading clips…".into()
    } else if let Some(error) = &self.load_error {
      error.clone()
    } else if self.library.clips.is_empty() {
      "No clip JSON files loaded.".into()
    } else {
      "No clips match these filters.".into()
    };
    div()
      .flex()
      .flex_col()
      .gap_3()
      .p_6()
      .items_start()
      .text_color(rgb(MUTED))
      .child(message)
      .when(!self.loading && self.library.clips.is_empty(), |this| {
        this.child(
          button("open-empty", "Choose clip folder", false)
            .on_click(cx.listener(|view, _, _, cx| view.choose_dir(Directory::Clips, cx))),
        )
      })
      .when(!self.library.errors.is_empty(), |this| {
        this.child(self.clip_errors())
      })
  }
}

impl Render for Review {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let viewport = window.viewport_size();
    let player_height = ((viewport.width - px(402.)) * (9. / 16.))
      .min(viewport.height * 0.48)
      .min(px(440.))
      .max(px(160.));
    div()
      .id("clip-review")
      .track_focus(&self.focus)
      .key_context("ClipReview")
      .on_action(cx.listener(|view, _: &FocusSearch, window, cx| {
        view.focus_search(window, cx);
      }))
      .on_action(cx.listener(|view, _: &ReloadClips, _, cx| view.reload(cx)))
      .on_action(cx.listener(|view, _: &TogglePlayback, window, cx| {
        view.toggle_playback(window, cx);
      }))
      .size_full()
      .min_h(px(0.))
      .flex()
      .flex_col()
      .bg(rgb(BASE))
      .text_color(rgb(TEXT))
      .child(self.render_toolbar(cx))
      .child(
        div()
          .flex_1()
          .min_h(px(0.))
          .flex()
          .overflow_hidden()
          .child(self.sidebar(cx))
          .child(
            div()
              .id("review-detail")
              .flex_1()
              .min_w(px(0.))
              .min_h(px(0.))
              .flex()
              .flex_col()
              .child(match self.current() {
                Some(clip) => self.detail(clip, player_height, cx),
                None => self.empty_detail(cx),
              }),
          ),
      )
  }
}

fn folder_name(path: &std::path::Path) -> String {
  path
    .file_name()
    .unwrap_or(path.as_os_str())
    .to_string_lossy()
    .into_owned()
}

fn search_text(clip: &Clip) -> String {
  let mut search = format!(
    "{} {} {} {} {}",
    clip.source_file,
    clip.segment_id,
    clip.source_collection,
    clip.description,
    clip.image_quality.reason
  );
  if let Some(note) = &clip.editorial_note {
    search.push(' ');
    search.push_str(note);
  }
  for point in &clip.time_points {
    search.push(' ');
    search.push_str(&point.description);
  }
  search.to_lowercase()
}

fn player_message(text: impl Into<SharedString>) -> Div {
  div()
    .size_full()
    .p_5()
    .flex()
    .items_center()
    .justify_center()
    .text_sm()
    .text_color(rgb(MUTED))
    .child(text.into())
}

fn button(
  id: impl Into<gpui::ElementId>,
  label: impl Into<SharedString>,
  active: bool,
) -> Stateful<Div> {
  transport_button(id, label, active, true)
}

fn transport_button(
  id: impl Into<gpui::ElementId>,
  label: impl Into<SharedString>,
  active: bool,
  enabled: bool,
) -> Stateful<Div> {
  let active = active && enabled;
  div()
    .id(id)
    .flex_none()
    .when(enabled, |button| {
      button
        .cursor_pointer()
        .hover(|style| style.bg(rgb(0x35473d)))
    })
    .flex()
    .items_center()
    .justify_center()
    .h(px(30.))
    .px_2()
    .rounded_md()
    .border_1()
    .border_color(rgb(if active { 0x4d6954 } else { BORDER }))
    .bg(rgb(if active { SELECTED } else { PANEL }))
    .text_xs()
    .text_color(rgb(if active {
      ACCENT
    } else if enabled {
      TEXT
    } else {
      MUTED
    }))
    .child(label.into())
}

fn clip_row(clip: &Clip, selected: bool) -> Stateful<Div> {
  div()
    .id(SharedString::from(clip.segment_id.clone()))
    .w_full()
    .cursor_pointer()
    .flex()
    .flex_col()
    .justify_center()
    .gap_1()
    .px_4()
    .h(px(74.))
    .border_b_1()
    .border_color(rgb(BORDER))
    .bg(rgb(if selected { SELECTED } else { PANEL }))
    .hover(|style| style.bg(rgb(0x263337)))
    .child(
      div()
        .flex()
        .justify_between()
        .gap_2()
        .text_xs()
        .child(
          div()
            .min_w(px(0.))
            .truncate()
            .font_family("Menlo")
            .text_color(rgb(ACCENT))
            .child(clip.source_file.clone()),
        )
        .child(
          div()
            .text_color(rgb(MUTED))
            .child(format!("{}/5", clip.image_quality.score)),
        ),
    )
    .child(
      div()
        .text_sm()
        .min_w(px(0.))
        .truncate()
        .child(clip.description.clone()),
    )
    .child(
      div()
        .font_family("Menlo")
        .text_xs()
        .text_color(rgb(MUTED))
        .child(format!(
          "{}–{}    {}",
          format_time(clip.start_ms),
          format_time(clip.end_ms),
          if clip.used_in.is_empty() {
            "Unused"
          } else {
            "Used"
          }
        )),
    )
}
