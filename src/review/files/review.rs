//! A temporary Source Tape for the recordings the reviewer chose in Files.
//! Keep the file set fixed even when a working cut changes the usage filter.
use super::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum ReviewScope {
  #[default]
  Visible,
  Current,
}

struct ParkedClips {
  position: preview::ReturnPoint,
  query: String,
  score: Option<u8>,
  usage: Usage,
  decision: flags::Filter,
}

pub(super) struct FileReview {
  pub(super) scope: ReviewScope,
  pub(super) files: BTreeSet<String>,
  pub(super) id: String,
  pub(super) clip_count: usize,
  previous: Box<ParkedClips>,
}

impl FileReview {
  pub(super) fn relink_sources(&mut self, names: &HashMap<String, String>, clips: &[Clip]) {
    self.files = self
      .files
      .iter()
      .map(|old| names.get(old).unwrap_or(old).clone())
      .collect();
    self.previous.position.relink_sources(clips);
  }

  pub(super) fn contains(&self, clip: &Clip) -> bool {
    self.files.contains(clip.recording_name())
  }
}

impl Browser {
  pub(in crate::review) fn before_review(&self) -> Option<&preview::ReturnPoint> {
    self.review.as_ref().map(|r| &r.previous.position)
  }

  pub(in crate::review) fn includes_clip(&self, clip: &Clip) -> bool {
    self.review.as_ref().is_none_or(|r| r.contains(clip))
  }
}

impl Review {
  pub(super) fn review_file_clips(
    &mut self,
    scope: ReviewScope,
    cx: &mut Context<Self>,
  ) -> Result<(), String> {
    self.can_navigate_project()?;
    if !self.files.active() {
      return Err("Open Files before reviewing saved clips.".into());
    }
    let (indices, anchor) = match scope {
      ReviewScope::Visible => (&self.files.visible[..], None),
      ReviewScope::Current => {
        let index = self
          .files
          .selected
          .as_ref()
          .ok_or("Open a recording first.")?;
        let anchor = self.active_file_clip().map(|i| (i, self.file_time()));
        (std::slice::from_ref(index), anchor)
      }
    };
    let mut files = BTreeSet::new();
    let mut clip_count = 0;
    for &index in indices {
      let file = &self.files.sources.items[index];
      if !file.clips.is_empty() {
        files.insert(file.name.clone());
        clip_count += file.clips.len();
      }
    }
    if files.is_empty() {
      return Err("No saved clips in these recordings.".into());
    }

    // Replacing a group always returns to the same unscoped Clips view.
    // Take its parked state directly, without opening an intermediate decoder.
    let position = self.take_file_return(cx).expect("Files is active");
    let previous = match self.files.review.take() {
      Some(review) => review.previous,
      None => Box::new(ParkedClips {
        position,
        query: self.search.read(cx).query().to_owned(),
        score: self.score,
        usage: self.usage,
        decision: self.flag_filter,
      }),
    };
    self.files.review = Some(FileReview {
      scope,
      id: control::fingerprint(&files),
      files,
      clip_count,
      previous,
    });
    self.reset_library_filters(cx);
    self.panels.show_pool();
    self.notes.open = false;
    self.tape.enabled = true;
    self.filter_near(cx, true, anchor.map(|(i, _)| i));
    if let Some((_, time)) = anchor {
      self.tape.restore_paused(time);
    }
    Ok(())
  }

  pub(super) fn end_file_review(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
    self.can_navigate_project()?;
    if self.files.review.is_none() || self.preview.is_some() || self.files.active() {
      return Err("Return to the recording group in Clips first.".into());
    }
    self.restore_before_file_review(cx);
    Ok(())
  }

  pub(in crate::review) fn restore_before_file_review(&mut self, cx: &mut Context<Self>) {
    let Some(review) = self.files.review.take() else {
      return;
    };
    let mut saved = *review.previous;
    self.search.update(cx, |s, cx| s.set_text(saved.query, cx));
    self.usage = saved.usage;
    self.score = saved.score;
    self.flag_filter = saved.decision;
    // Flags, placements and even the set of saved clips may have changed.
    saved.position.refilter = true;
    self.restore_review(saved.position, cx);
  }
}

impl Review {
  pub(super) fn review_clips_button(
    &self,
    scope: ReviewScope,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let (id, count, from) = match scope {
      ReviewScope::Visible => (
        "review-visible",
        self.files.visible_clip_count,
        "matching files",
      ),
      ReviewScope::Current => (
        "review-current",
        self.files.selected().map_or(0, |f| f.clips.len()),
        "this file",
      ),
    };
    let enabled = count > 0 && self.can_navigate_project().is_ok();
    let label = count_label(count);
    let tip = if count == 0 {
      format!("No saved clips from {from}")
    } else {
      format!("Open {label} from {from} as a Source Tape")
    };
    let button = icon_button(id, Icon::SourceTape, false, tip)
      .w_auto()
      .gap_1()
      .px(px(6.))
      .text_size(px(11.))
      .bg(rgb(0x2d343a))
      .child(label)
      .when_else(
        enabled,
        |b| {
          b.on_click(cx.listener(move |v, _, w, cx| {
            let result = v.review_file_clips(scope, cx);
            v.finish_navigation(result, w, cx);
          }))
        },
        |b| b.opacity(0.45).cursor_default(),
      );
    #[cfg(feature = "visual-tests")]
    let button = button.when(self.offscreen && enabled, |b| {
      let control = match scope {
        ReviewScope::Visible => control::FileButton::ReviewVisible,
        ReviewScope::Current => control::FileButton::ReviewCurrent,
      };
      b.child(self.measure_file_button(control, 0))
    });
    button
  }

  pub(in crate::review) fn file_review_header(&self, cx: &Context<Self>) -> Option<Div> {
    let review = self.files.review.as_ref()?;
    let files = if review.files.len() == 1 {
      let file = review.files.first()?;
      source_label(file)
        .id("review-source")
        .tooltip(hint(file.clone()))
    } else {
      div()
        .id("review-files")
        .flex_none()
        .child(format!("{} files", review.files.len()))
    };
    let count = if self.visible.len() == review.clip_count {
      count_label(review.clip_count)
    } else {
      format!("{} / {}", self.visible.len(), review.clip_count)
    };
    let close = icon_button(
      "end-file-review",
      Icon::Close,
      false,
      "Return to the previous Clips filters and playhead",
    )
    .w(px(24.))
    .on_click(cx.listener(|v, _, w, cx| {
      let result = v.end_file_review(cx);
      v.finish_navigation(result, w, cx);
    }));
    #[cfg(feature = "visual-tests")]
    let close = close.when(self.offscreen, |b| {
      b.child(self.measure_file_button(control::FileButton::EndReview, 0))
    });
    Some(
      section_header_row()
        .gap_1()
        .px_2()
        .child(
          div()
            .flex()
            .items_center()
            .flex_1()
            .min_w(px(0.))
            .gap_1()
            .text_color(rgb(ACCENT))
            .child(Icon::MatchFile.glyph(ACCENT).size(px(16.)).flex_none())
            .child(files)
            .child(Icon::Next.glyph(MUTED).size(px(12.)).flex_none())
            .child(div().flex_none().text_color(rgb(TEXT)).child(count)),
        )
        .child(close),
    )
  }
}
