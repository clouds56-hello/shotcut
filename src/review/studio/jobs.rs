//! A job owns a frozen edit and its own worker. The GPUI thread only samples
//! progress and joins after completion, even while the reviewer changes shots.
use super::{Context, Review, View, render};
use crate::{
  review::{control::EditView, music::MusicSettings},
  timing::Timeline,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::{
  Arc,
  atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
};
use std::thread::JoinHandle;
use std::time::{SystemTime, UNIX_EPOCH};
use std::{cell::RefCell, ops::Range};

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Command {
  Frame {
    time_ms: Option<u64>,
    width: Option<u32>,
    view: Option<View>,
    output: Option<String>,
  },
  Range {
    start_ms: u64,
    end_ms: u64,
    width: Option<u32>,
    view: Option<View>,
    output: Option<String>,
    hardware: Option<bool>,
  },
  Export {
    #[serde(default)]
    audio: render::AudioMode,
    width: Option<u32>,
    view: Option<View>,
    output: Option<String>,
    hardware: Option<bool>,
  },
  Status {
    id: Option<u64>,
  },
  Cancel {
    id: Option<u64>,
  },
}

fn parse(mut command: Value) -> Result<Command, String> {
  let fields = command
    .as_object_mut()
    .ok_or("Expected a render command.")?;
  if fields.remove("op").as_ref().and_then(Value::as_str) != Some("render")
    || fields.values().any(Value::is_null)
  {
    return Err("Use a render command and omit unused fields.".into());
  }
  serde_json::from_value(command).map_err(|_| "Invalid render action or fields.".into())
}

fn basename(output: Option<String>, id: u64, extension: &str) -> Result<String, String> {
  let name = output.unwrap_or_else(|| {
    let now = SystemTime::now()
      .duration_since(UNIX_EPOCH)
      .unwrap_or_default();
    format!("render-{}-{id}.{extension}", now.as_millis())
  });
  render::output::check_output_name(&name, extension)?;
  Ok(name)
}

#[derive(Default)]
pub(super) struct Jobs(Option<Job>);

#[derive(Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Kind {
  Frame,
  Range,
  Export,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Changes {
  pub(super) timeline: bool,
  pub(super) music: bool,
}

impl Changes {
  pub(super) fn any(self) -> bool {
    self.timeline || self.music
  }

  fn inputs(self) -> Vec<&'static str> {
    [
      self.timeline.then_some("timeline"),
      self.music.then_some("music"),
    ]
    .into_iter()
    .flatten()
    .collect()
  }
}

pub(super) struct Job {
  pub(super) id: u64,
  pub(super) sequence_id: Option<String>,
  pub(super) revision: Option<u64>,
  output_id: Option<u64>,
  pub(super) kind: Kind,
  pub(super) audio: Option<render::AudioMode>,
  pub(super) range: Range<u64>,
  pub(super) width: u32,
  pub(super) height: u32,
  pub(super) view: View,
  pub(super) output: String,
  pub(super) status: &'static str,
  working: bool,
  timeline_id: String,
  picture_id: Option<String>,
  music: Option<MusicSettings>,
  timeline_match: RefCell<(Timeline, bool)>,
  progress: Arc<AtomicU32>,
  displayed: u32,
  cancel: Arc<AtomicBool>,
  worker: Option<JoinHandle<Result<Option<u64>, String>>>,
  pub(super) error: Option<String>,
}

impl Drop for Job {
  fn drop(&mut self) {
    self.cancel.store(true, Ordering::Relaxed);
  }
}

fn rendered_music(target: &EditView<'_>) -> Option<MusicSettings> {
  target
    .music
    .history_settings()
    .filter(|m| target.tape.enabled && m.enabled)
}

impl Job {
  pub(super) fn clock(&self) -> render::clock::Output {
    render::clock::Output::new(&self.range)
  }

  pub(super) fn progress(&self) -> f64 {
    f64::from(self.progress.load(Ordering::Relaxed)) / 1000.
  }

  pub(super) fn changes(&self, review: &Review) -> Option<Changes> {
    let target = if self.working
      && let Some(tab) = self
        .sequence_id
        .as_deref()
        .and_then(|id| review.parked_head(id))
    {
      EditView::from_tab(tab, &review.library.clips)
    } else if review.preview.is_some() && self.sequence_id == review.tape.sequence_id {
      review.edit_view(None)
    } else {
      let id = self.sequence_id.as_deref()?;
      review
        .tabs
        .contains_key(id)
        .then(|| review.edit_view(Some(id)))?
    };

    // The placement map is rebuilt on each recipe edit. Hash only on a
    // map change so scrubbing and meter refreshes stay cheap. Undo may
    // recreate the same edit with a fresh map.
    let timing = target.tape.timing();
    let mut cached = self.timeline_match.borrow_mut();
    if !cached.0.same_instance(timing) {
      let matches = match &self.picture_id {
        Some(id) => target.picture_id() == *id,
        None => target.timeline_id() == self.timeline_id,
      };
      *cached = (timing.clone(), matches);
    }
    // A2 has its own history and does not change the timeline guard.
    let check_music = self.kind != Kind::Frame && target.tape.enabled;
    if check_music && !target.music.ready_to_save() {
      return None;
    }
    Some(Changes {
      timeline: !cached.1,
      music: self.kind != Kind::Frame && self.music != rendered_music(&target),
    })
  }

  fn poll(&mut self) -> bool {
    if !self.worker.as_ref().is_some_and(JoinHandle::is_finished) {
      let progress = self.progress.load(Ordering::Relaxed) / 10;
      return std::mem::replace(&mut self.displayed, progress) != progress;
    }
    let result = self
      .worker
      .take()
      .unwrap()
      .join()
      .unwrap_or_else(|_| Err("The render worker stopped unexpectedly.".into()));
    match result {
      Ok(output_id) => {
        self.output_id = output_id;
        self.status = "completed";
        self.progress.store(1000, Ordering::Relaxed);
      }
      Err(_) if self.cancel.load(Ordering::Relaxed) => self.status = "cancelled",
      Err(error) => {
        self.status = "failed";
        self.error = Some(error);
      }
    }
    true
  }
}

impl Review {
  pub(super) fn latest_render(&self) -> Option<&Job> {
    self.studio.jobs.0.as_ref()
  }

  pub(in crate::review) fn render_state(&self) -> Value {
    let job = self.latest_render();
    let changes = job.and_then(|j| j.changes(self));
    json!({
      "id":job.map(|j|j.id),
      "timeline_id":job.map(|j|&j.timeline_id),
      "sequence_id":job.and_then(|j|j.sequence_id.as_deref()),
      "revision":job.and_then(|j|j.revision),
      "output_id":job.and_then(|j|j.output_id),
      "kind":job.map(|j|j.kind),
      "audio":job.and_then(|j|j.audio),
      "view":job.map(|j|j.view),
      "width":job.map(|j|j.width),
      "height":job.map(|j|j.height),
      "range":job.map(|j|json!({"start_ms":j.range.start,"end_ms":j.range.end})),
      "frame_grid":job.map(|j|j.clock().sampling),
      "frame_count":job.map(|j|j.clock().frame_count()),
      "is_current":changes.map(|c| !c.any()),
      "changed_inputs":changes.map(Changes::inputs),
      "status":job.map_or("idle", |j|j.status),
      "progress":job.map_or(0.,Job::progress),
      "output":job.map(|j|&j.output),
      "error":job.and_then(|j|j.error.as_deref()),
    })
  }

  pub(in crate::review) fn poll_render(&mut self, cx: &mut Context<Self>) {
    if self.studio.jobs.0.as_mut().is_some_and(Job::poll) {
      if let Some(job) = self.latest_render()
        && job.status == "completed"
        && let Some(id) = job.sequence_id.clone()
      {
        self.refresh_open_outputs(&id, cx);
      }
      cx.notify();
    }
  }

  pub(in crate::review) fn agent_render(
    &mut self,
    command: Value,
    cx: &mut Context<Self>,
  ) -> Result<Value, String> {
    self.render_target(None, command, cx)
  }

  pub(in crate::review) fn render_target(
    &mut self,
    parked: Option<&str>,
    command: Value,
    cx: &mut Context<Self>,
  ) -> Result<Value, String> {
    let action = parse(command)?;
    self.poll_render(cx);
    if let Command::Status { id } | Command::Cancel { id } = action {
      let job = self.studio.jobs.0.as_mut();
      if id.is_some_and(|id| job.as_ref().is_none_or(|j| j.id != id)) {
        return Err("Unknown render job.".into());
      }
      if matches!(action, Command::Cancel { .. }) {
        let job = job
          .filter(|j| j.worker.is_some())
          .ok_or("No active render.")?;
        job.status = "cancelling";
        job.cancel.store(true, Ordering::Relaxed);
        cx.notify();
      }
      return Ok(self.render_state());
    }
    if self
      .studio
      .jobs
      .0
      .as_ref()
      .is_some_and(|j| j.worker.is_some())
    {
      return Err("Wait for the current render or cancel it first.".into());
    }
    if parked.is_none() && self.preview.is_none() {
      return Err("Open a sequence before rendering.".into());
    }
    let target = self.edit_view(parked);
    let kind = match action {
      Command::Frame { .. } => Kind::Frame,
      Command::Range { .. } => Kind::Range,
      Command::Export { .. } => Kind::Export,
      _ => unreachable!(),
    };
    let audio = match action {
      Command::Export { audio, .. } => audio,
      _ => render::AudioMode::Mix,
    };
    let frame = kind == Kind::Frame;
    let plan = self.render_plan(parked, !frame)?;
    if audio == render::AudioMode::CopyMusic {
      render::check_music_copy(&plan)?;
      // The resolved region is clipped to the picture duration. Check
      // the saved out point too, even for a trim shorter than one frame.
      let music = rendered_music(&target).ok_or("Enable the music track first.")?;
      if music.start_ms != 0 || !music.clip.is_default() {
        return Err("Use the whole song without offset, trims or fades, or export the mix.".into());
      }
    }
    let duration = plan.timeline.duration_ms();
    let (range, width, view, output, hardware) = match action {
      Command::Frame {
        time_ms,
        width,
        view,
        output,
      } => {
        let time = time_ms.unwrap_or_else(|| target.position.min(duration.saturating_sub(1)));
        (
          time..time.saturating_add(1),
          width.unwrap_or(960),
          view,
          output,
          None,
        )
      }
      Command::Range {
        start_ms,
        end_ms,
        width,
        view,
        output,
        hardware,
      } => (
        start_ms..end_ms,
        width.unwrap_or(960),
        view,
        output,
        hardware,
      ),
      Command::Export {
        audio: _,
        width,
        view,
        output,
        hardware,
      } => (
        0..duration,
        width.unwrap_or(render::DEFAULT_EXPORT_WIDTH),
        view,
        output,
        hardware,
      ),
      _ => unreachable!(),
    };
    let (width, height) = render::dimensions(width)?;
    if range.is_empty() || range.end > duration {
      return Err("Choose a frame or nonempty range inside the sequence.".into());
    }
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let name = basename(output, id, if frame { "png" } else { "mp4" })?;
    let output = self.studio_dir("renders")?.join(&name);
    if output.symlink_metadata().is_ok() {
      return Err("Choose a new render filename. The destination already exists.".into());
    }
    let cache_dir = self.studio_dir("cache")?;
    let view = view.unwrap_or_default();
    // Both sides of an A/B comparison are immutable. A background edit
    // may have advanced the head since the comparison was opened.
    let archive = target.tape.sequence_id.as_deref().and_then(|id| {
      let revision = if parked.is_none() && self.comparing_versions() {
        Some(self.comparison_revision()?)
      } else {
        target.tape.historical
      };
      self.drafts.book.location(id, revision)
    });
    let mut job = Job {
      audio: (!frame).then_some(audio),
      revision: archive.as_ref().map(|(_, revision)| *revision),
      output_id: None,
      id,
      kind,
      range: range.clone(),
      width,
      height,
      view,
      working: target.tape.historical.is_none() && (parked.is_some() || !self.comparing_versions()),
      timeline_id: target.timeline_id(),
      picture_id: frame.then(|| target.picture_id()),
      music: if frame { None } else { rendered_music(&target) },
      timeline_match: RefCell::new((target.tape.timing().clone(), true)),
      sequence_id: target.tape.sequence_id.clone(),
      output: name,
      status: "running",
      progress: Arc::default(),
      displayed: 0,
      cancel: Arc::default(),
      worker: None,
      error: None,
    };
    let actor = self.drafts.book.actor();
    let render = json!({
      "audio":job.audio,"timeline_id":job.timeline_id,"output":job.output,"start_ms":range.start,
      "end_ms":range.end,"width":width,"height":height,"view":view,"kind":kind,"frame":frame,
      "frame_grid":job.clock().sampling
    });
    let progress = job.progress.clone();
    let cancel = job.cancel.clone();
    let worker = std::thread::Builder::new()
      .name("render".into())
      .spawn(move || {
        if frame {
          render::png(&plan, range.start, width, view, &output, &cancel)
        } else {
          let request = render::Video {
            audio,
            range,
            width,
            view,
            output: output.clone(),
            cache_dir,
            hardware: hardware.unwrap_or(true),
          };
          render::video(&plan, &request, &cancel, |fraction| {
            progress.store(((fraction * 1000.) as u32).min(999), Ordering::Relaxed);
          })
        }?;
        archive
          .map(|(path, rev)| {
            crate::review::cut::record_render(&path, rev, actor, render, &output).map_err(|_| {
              "Rendered the output but could not save its revision reference.".to_owned()
            })
          })
          .transpose()
      })
      .map_err(|_| "Cannot start the render worker.")?;
    job.worker = Some(worker);
    self.studio.jobs = Jobs(Some(job));
    cx.notify();
    Ok(self.render_state())
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn only_accepts_local_output_names_with_matching_extension() {
    for name in [
      "../bad.png",
      "a/b.png",
      "a\\b.png",
      ".hidden.png",
      "file:bad.png",
      "bad.mp4",
      "bad\n.png",
    ] {
      assert!(basename(Some(name.into()), 1, "png").is_err());
    }
    assert_eq!(
      basename(Some("my frame.png".into()), 1, "png").unwrap(),
      "my frame.png"
    );
  }

  #[test]
  fn action_fields_are_strict() {
    assert!(parse(json!({"op":"render","action":"frame","view":"framing_incoming"})).is_ok());
    assert!(parse(json!({"op":"render","action":"export","time_ms":12})).is_err());
    assert!(parse(json!({"op":"render","action":"range","start_ms":0})).is_err());
    assert!(parse(json!({"op":"render","action":"cancel","id":null})).is_err());
  }
}
