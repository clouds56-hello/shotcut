//! A picture edit previews its value at the playhead. A transition follows
//! the selected boundary, midpoint or curve handle without moving the playhead.
//! One worker owns both source decoders for the gesture. Keep at most one
//! request in flight and send the most recent value after it returns.
use super::*;
use std::sync::{
  Arc,
  atomic::{AtomicBool, Ordering},
  mpsc::{self, Receiver, SyncSender, TryRecvError},
};

type Image = Arc<gpui::RenderImage>;

#[derive(Clone, PartialEq)]
enum Target {
  Scene(scene::Trial),
  Opacity {
    time: u64,
    row: usize,
    opacity: f64,
  },
  Transition {
    edit: crate::timing::EditPoint,
    trim: bool,
    time: u64,
  },
}

impl Target {
  fn same_gesture(&self, other: &Self) -> bool {
    match (self, other) {
      (Self::Scene(a), Self::Scene(b)) => a.same_gesture(b),
      (
        Self::Opacity {
          time: a, row: r, ..
        },
        Self::Opacity {
          time: b, row: s, ..
        },
      ) => a == b && r == s,
      (Self::Transition { edit: a, .. }, Self::Transition { edit: b, .. }) => a.row == b.row,
      _ => false,
    }
  }
}

pub(super) struct Preview {
  sent: Target,
  requests: SyncSender<Target>,
  frames: Receiver<Result<Image, String>>,
  cancelled: Arc<AtomicBool>,
  pub(super) image: Option<Image>,
  pending: bool,
  error: Option<String>,
}

impl Drop for Preview {
  fn drop(&mut self) {
    self.cancelled.store(true, Ordering::Release);
  }
}

impl Preview {
  fn start(plan: Result<render::Plan, String>, target: Target, width: u32) -> Self {
    let cancelled = Arc::new(AtomicBool::new(false));
    let cancel = cancelled.clone();
    let (requests, values) = mpsc::sync_channel(1);
    let (output, frames) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
      let run = || -> Result<(), String> {
        let plan = plan?;
        let mut renderer = render::Renderer::preview(&plan, width)?;
        let mut trial_scene = None;
        while let Ok(value) = values.recv() {
          let frame = match value {
            Target::Scene(trial) => {
              let frame_ms = trial.frame_ms;
              let stage = trial_scene
                .get_or_insert_with(|| plan.recipe.scene.as_deref().cloned().unwrap_or_default());
              trial.apply(stage, plan.timeline.duration_ms())?;
              renderer.preview_scene(frame_ms, stage, &cancel)?
            }
            Target::Opacity { time, row, opacity } => {
              renderer.preview_opacity(time, row, opacity, &cancel)?
            }
            Target::Transition { edit, time, trim } => {
              renderer.preview_transition(edit, time, trim, &cancel)?
            }
          };
          if output.send(monitor::display_image(frame)).is_err() {
            break;
          }
        }
        Ok(())
      };
      if let Err(error) = run() {
        let _ = output.send(Err(error));
      }
    });
    let mut preview = Self {
      sent: target.clone(),
      requests,
      frames,
      cancelled,
      image: None,
      pending: false,
      error: None,
    };
    preview.submit(target);
    preview
  }

  fn submit(&mut self, target: Target) {
    if self.pending || self.error.is_some() {
      return;
    }
    self.sent = target.clone();
    self.pending = self.requests.try_send(target).is_ok();
    if !self.pending {
      self.error = Some("The picture preview stopped.".into());
    }
  }

  fn clear(&mut self, cx: &mut App) {
    if let Some(image) = self.image.take() {
      cx.drop_image(image, None);
    }
  }
}

impl Review {
  // Borrow Program for a curve gesture or trim trial, then restore the
  // reviewer's original input and framing view without changing its lock.
  pub(super) fn program_transition_preview(&self) -> Option<crate::timing::EditPoint> {
    if self.studio.view == View::Program
      || self.transition_trim.is_some()
      || self.preview_curve_position().is_some()
    {
      self.proposed_transition()
    } else {
      None
    }
  }

  fn video_preview_target(&self) -> Option<Target> {
    if self.comparing_versions() {
      return None;
    }
    if let Some(point) = self.program_transition_preview() {
      return Some(Target::Transition {
        edit: point,
        trim: self.transition_trim_plan().is_some(),
        time: self.transition_preview_time(point),
      });
    }
    if self.studio.view != View::Program {
      return None;
    }
    if let Some(trial) = self.scene_trial() {
      return Some(Target::Scene(trial));
    }
    let (key, video) = self.proposed_video()?;
    let (time, sample) = self.playhead_sample()?;
    let row = std::iter::once(sample.first)
      .chain(sample.second)
      .find(|p| self.tape.shot_key(p.row) == key)?
      .row;
    let span = video.fades(self.tape.timing(), row);
    let opacity = video.opacity(span, time);
    let original = self.tape.recipe.video(self.shot_id(key));
    let current = original.opacity(original.fades(self.tape.timing(), row), time);
    (opacity != current).then_some(Target::Opacity { time, row, opacity })
  }

  pub(in crate::review) fn scene_preview_state(&self) -> Option<&'static str> {
    if self.studio.view != View::Program || self.comparing_versions() {
      return None;
    }
    let target = Target::Scene(self.scene_trial()?);
    Some(match &self.studio.video_preview {
      Some(p) if p.error.is_some() && p.sent.same_gesture(&target) => "error",
      Some(p) if p.sent == target && !p.pending && p.image.is_some() => "ready",
      _ => "pending",
    })
  }

  pub(in crate::review) fn scene_preview_label(&self) -> Option<&'static str> {
    Some(match self.scene_preview_state()? {
      "ready" => "Edit preview",
      "error" => "Preview unavailable",
      _ => "Updating preview…",
    })
  }

  pub(in crate::review) fn video_preview_pending(&self) -> bool {
    self.video_preview_target().is_some_and(|target| {
      self
        .studio
        .video_preview
        .as_ref()
        .is_none_or(|p| p.error.is_none() && (p.pending || p.sent != target))
    })
  }

  pub(in crate::review) fn update_video_preview(&mut self, cx: &mut App) {
    let target = self.video_preview_target();
    if let Some(preview) = &mut self.studio.video_preview {
      if let Some(ref t) = target
        && t.same_gesture(&preview.sent)
      {
        if t != &preview.sent {
          preview.submit(t.clone());
        }
        return;
      }
      preview.clear(cx);
      self.studio.video_preview = None;
    }
    if let Some(t) = target {
      self.studio.video_preview = Some(Preview::start(
        self.render_plan(None, false),
        t,
        self.timeline_resolution().still_width(),
      ));
    }
  }

  pub(in crate::review) fn poll_video_preview(&mut self, cx: &mut Context<Self>) {
    self.update_video_preview(cx);
    let Some(preview) = self.studio.video_preview.as_mut().filter(|p| p.pending) else {
      return;
    };
    let result = match preview.frames.try_recv() {
      Ok(result) => result,
      Err(TryRecvError::Empty) => return,
      Err(TryRecvError::Disconnected) => Err("The picture preview stopped.".into()),
    };
    preview.pending = false;
    preview.clear(cx);
    match result {
      Ok(image) => preview.image = Some(image),
      Err(error) => {
        preview.error = Some(error.clone());
        self.status = Some(error);
      }
    }
    self.update_video_preview(cx);
    cx.notify();
  }
}
