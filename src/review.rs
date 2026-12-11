use crate::{
  library::{self, Clip, Library, TimePoint, format_time},
  media::{self, Playback},
  search::{SearchChanged, SearchInput},
};
use gpui::{
  App, ClipboardItem, Context, Div, Entity, Image, ImageFormat, KeyBinding, ObjectFit,
  PathPromptOptions, ScrollStrategy, SharedString, Stateful, Subscription, UniformListScrollHandle,
  Window, actions, div, img, prelude::*, px, rgb, uniform_list,
};
use std::{path::PathBuf, sync::Arc};

const BASE: u32 = 0x14181b;
const PANEL: u32 = 0x1a2024;
const BORDER: u32 = 0x303b41;
const TEXT: u32 = 0xf0f2ed;
const MUTED: u32 = 0xa4b0b3;
const ACCENT: u32 = 0xc1e8aa;
const SELECTED: u32 = 0x27372e;

actions!(clip_review, [FocusSearch, ReloadClips]);

pub fn install_key_bindings(cx: &mut App) {
  cx.bind_keys([
    KeyBinding::new("cmd-f", FocusSearch, Some("ClipReview")),
    KeyBinding::new("cmd-r", ReloadClips, Some("ClipReview")),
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

enum Preview {
  Empty,
  Loading,
  Ready(Arc<Image>),
  Error(String),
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
  scroll: UniformListScrollHandle,
  load_generation: u64,
  preview_generation: u64,
  playback_generation: u64,
  loading: bool,
  load_error: Option<String>,
  status: Option<String>,
  preview: Preview,
  playback: Option<Playback>,
  _search_subscription: Subscription,
}

impl Review {
  pub fn new(clips_dir: PathBuf, source_dir: Option<PathBuf>, cx: &mut Context<Self>) -> Self {
    let search = cx.new(SearchInput::new);
    let subscription = cx.subscribe(&search, |view, _, _: &SearchChanged, cx| {
      view.filter(cx, false);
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
      scroll: UniformListScrollHandle::new(),
      load_generation: 0,
      preview_generation: 0,
      playback_generation: 0,
      loading: false,
      load_error: None,
      status: None,
      preview: Preview::Empty,
      playback: None,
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

  fn filter(&mut self, cx: &mut Context<Self>, force_preview: bool) {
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
    if force_preview || self.selected != previous {
      self.point_index = None;
      self.stop_playback();
      self.request_preview(cx);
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
                view.stop_playback();
                view.request_preview(cx);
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
      self.stop_playback();
      self.request_preview(cx);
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

  fn set_point(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
    self.point_index = index;
    self.status = None;
    self.stop_playback();
    self.request_preview(cx);
  }

  fn request_preview(&mut self, cx: &mut Context<Self>) {
    self.preview_generation += 1;
    let generation = self.preview_generation;
    let Some((path, clip)) = self.source_dir.clone().zip(self.current().cloned()) else {
      self.preview = Preview::Empty;
      cx.notify();
      return;
    };
    let at_ms = self.point(&clip).map(|point| point.time_ms);
    self.preview = Preview::Loading;
    cx.notify();
    let task = cx.background_spawn(async move { media::preview_frame(&path, &clip, at_ms) });
    cx.spawn(async move |view, cx| {
      let result = task.await;
      let _ = view.update(cx, |view, cx| {
        if view.preview_generation == generation {
          view.preview = match result {
            Ok(bytes) => Preview::Ready(Arc::new(Image::from_bytes(ImageFormat::Jpeg, bytes))),
            Err(error) => Preview::Error(error),
          };
          cx.notify();
        }
      });
    })
    .detach();
  }

  fn stop_playback(&mut self) {
    self.playback_generation += 1;
    self.playback = None;
  }

  fn play(&mut self, from_point: bool, cx: &mut Context<Self>) {
    let Some((path, clip)) = self.source_dir.clone().zip(self.current().cloned()) else {
      self.choose_dir(Directory::Source, cx);
      return;
    };
    let start = if from_point {
      self.point(&clip).map(|point| point.time_ms)
    } else {
      None
    };
    self.stop_playback();
    let generation = self.playback_generation;
    self.status = Some("Opening playback…".into());
    cx.notify();
    let task = cx.background_spawn(async move { media::play_clip(&path, &clip, start) });
    cx.spawn(async move |view, cx| {
      let result = task.await;
      let _ = view.update(cx, |view, cx| {
        if view.playback_generation == generation {
          match result {
            Ok(player) => {
              view.playback = Some(player);
              view.status = Some("Playback opened in FFplay.".into());
            }
            Err(error) => view.status = Some(error),
          }
          cx.notify();
        }
      });
    })
    .detach();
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

  fn detail(&self, clip: &Clip, cx: &mut Context<Self>) -> Div {
    let quality = clip.image_quality.score;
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
    let playing_at = self.point(clip);
    let preview = match &self.preview {
      Preview::Ready(image) => img(image.clone())
        .w_full()
        .h_full()
        .object_fit(ObjectFit::Contain)
        .into_any_element(),
      Preview::Loading => preview_text("Loading frame…").into_any_element(),
      Preview::Error(error) => preview_text(error.clone()).into_any_element(),
      Preview::Empty => {
        preview_text("Choose the folder containing the original videos to preview this clip.")
          .into_any_element()
      }
    };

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
        .on_click(cx.listener(move |view, _, _, cx| {
          view.set_point(if selected { None } else { Some(index) }, cx)
        }))
    });

    div()
      .flex()
      .flex_col()
      .gap_4()
      .p_5()
      .min_w(px(0.))
      .child(
        div()
          .flex()
          .items_center()
          .gap_3()
          .text_sm()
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
      .child(
        div()
          .text_xl()
          .line_height(px(30.))
          .child(clip.description.clone()),
      )
      .child(
        div()
          .flex()
          .flex_col()
          .overflow_hidden()
          .rounded_lg()
          .border_1()
          .border_color(rgb(BORDER))
          .bg(rgb(PANEL))
          .child(
            div()
              .w_full()
              .aspect_ratio(16. / 9.)
              .max_h(px(378.))
              .bg(rgb(0x090d0f))
              .flex()
              .items_center()
              .justify_center()
              .child(div().w_full().max_w(px(672.)).h_full().child(preview)),
          )
          .child(
            div()
              .flex()
              .items_center()
              .gap_2()
              .px_3()
              .py_2()
              .child(
                button("play-clip", "Play clip", true)
                  .on_click(cx.listener(|view, _, _, cx| view.play(false, cx))),
              )
              .when(playing_at.is_some(), |this| {
                this.child(
                  button("play-point", "Play from point", false)
                    .on_click(cx.listener(|view, _, _, cx| view.play(true, cx))),
                )
              })
              .child(
                button("copy-reference", "Copy reference", false)
                  .on_click(cx.listener(|view, _, _, cx| view.copy_reference(cx))),
              )
              .child(div().flex_1())
              .child(
                div()
                  .font_family("Menlo")
                  .text_xs()
                  .text_color(rgb(MUTED))
                  .child(format!(
                    "{}–{}",
                    format_time(clip.start_ms),
                    format_time(clip.end_ms)
                  )),
              ),
          ),
      )
      .when_some(self.status.clone(), |this, status| {
        this.child(div().text_sm().text_color(rgb(MUTED)).child(status))
      })
      .child(
        div()
          .flex()
          .gap_3()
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
  }
}

impl Render for Review {
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    div()
      .id("clip-review")
      .key_context("ClipReview")
      .on_action(cx.listener(|view, _: &FocusSearch, window, cx| {
        view.focus_search(window, cx);
      }))
      .on_action(cx.listener(|view, _: &ReloadClips, _, cx| view.reload(cx)))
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
              .overflow_y_scroll()
              .child(match self.current() {
                Some(clip) => self.detail(clip, cx),
                None => self.empty_detail(cx),
              })
              .when(!self.library.errors.is_empty(), |this| {
                this.child(
                  div()
                    .px_5()
                    .pb_5()
                    .flex()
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
                    ),
                )
              }),
          ),
      )
  }
}

fn folder_name(path: &std::path::Path) -> String {
  path
    .file_name()
    .unwrap_or_else(|| path.as_os_str())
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

fn preview_text(text: impl Into<SharedString>) -> Div {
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
  div()
    .id(id)
    .flex_none()
    .cursor_pointer()
    .flex()
    .items_center()
    .justify_center()
    .h(px(30.))
    .px_2()
    .rounded_md()
    .border_1()
    .border_color(rgb(if active { 0x4d6954 } else { BORDER }))
    .bg(rgb(if active { SELECTED } else { PANEL }))
    .hover(|style| style.bg(rgb(0x35473d)))
    .text_xs()
    .text_color(rgb(if active { ACCENT } else { TEXT }))
    .child(label.into())
}

fn clip_row(clip: &Clip, selected: bool) -> Stateful<Div> {
  div()
    .id(SharedString::from(clip.segment_id.clone()))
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
