//! A job owns a frozen edit and its own worker. The GPUI thread only samples
//! progress and joins after completion, even while the reviewer changes shots.
use super::{Context, Review, View, render};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::{
  Arc,
  atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
};
use std::thread::JoinHandle;
use std::time::{SystemTime, UNIX_EPOCH};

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
  if name.len() > 240
    || name.starts_with('.')
    || name.trim() != name
    || name.contains(['/', '\\', ':'])
    || name.chars().any(char::is_control)
    || !Path::new(&name)
      .extension()
      .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
  {
    return Err(format!(
      "Use a plain .{extension} filename without a directory."
    ));
  }
  Ok(name)
}

#[derive(Default)]
pub(super) struct Jobs(Option<Job>);

struct Job {
  id: u64,
  timeline_id: String,
  sequence_id: Option<String>,
  output: String,
  status: &'static str,
  progress: Arc<AtomicU32>,
  displayed: u32,
  cancel: Arc<AtomicBool>,
  worker: Option<JoinHandle<Result<(), String>>>,
  error: Option<String>,
}

impl Drop for Job {
  fn drop(&mut self) {
    self.cancel.store(true, Ordering::Relaxed);
  }
}

impl Job {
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
      Ok(()) => {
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
  pub(in crate::review) fn render_state(&self) -> Value {
    let job = self.studio.jobs.0.as_ref();
    json!({
      "id":job.map(|j|j.id),
      "timeline_id":job.map(|j|&j.timeline_id),
      "sequence_id":job.and_then(|j|j.sequence_id.as_deref()),
      "status":job.map_or("idle", |j|j.status),
      "progress":job.map_or(0.,|j|f64::from(j.progress.load(Ordering::Relaxed))/1000.),
      "output":job.map(|j|&j.output),
      "error":job.and_then(|j|j.error.as_deref()),
    })
  }

  pub(in crate::review) fn poll_render(&mut self, cx: &mut Context<Self>) {
    if self.studio.jobs.0.as_mut().is_some_and(Job::poll) {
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
    let plan = self.render_plan(parked, true)?;
    let duration = plan.timeline.duration_ms();
    let frame = matches!(action, Command::Frame { .. });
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
        width,
        view,
        output,
        hardware,
      } => (0..duration, width.unwrap_or(1920), view, output, hardware),
      _ => unreachable!(),
    };
    render::dimensions(width)?;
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
    let mut job = Job {
      id,
      timeline_id: target.timeline_id(),
      sequence_id: target.tape.sequence_id.clone(),
      output: name,
      status: "running",
      progress: Arc::default(),
      displayed: 0,
      cancel: Arc::default(),
      worker: None,
      error: None,
    };
    let archive = target
      .tape
      .sequence_id
      .as_deref()
      .and_then(|id| self.drafts.book.location(id, target.tape.historical));
    let actor = self.drafts.book.actor();
    let render = json!({"timeline_id":job.timeline_id,"output":job.output,"start_ms":range.start,"end_ms":range.end,"width":width,"view":view,"frame":frame});
    let progress = job.progress.clone();
    let cancel = job.cancel.clone();
    let worker = std::thread::Builder::new()
      .name("render".into())
      .spawn(move || {
        if frame {
          render::png(&plan, range.start, width, view, &output, &cancel)
        } else {
          let request = render::Video {
            range,
            width,
            view,
            output,
            cache_dir,
            hardware: hardware.unwrap_or(true),
          };
          render::video(&plan, &request, &cancel, |fraction| {
            progress.store(((fraction * 1000.) as u32).min(999), Ordering::Relaxed);
          })
        }?;
        if let Some((path, rev)) = archive {
          crate::review::cut::record_render(&path, rev, actor, render).map_err(|_| {
            "Rendered the output but could not save its revision reference.".to_owned()
          })?;
        }
        Ok(())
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
