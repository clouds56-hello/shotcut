//! Preparing an immutable source can outlive a tab or a history preview.
//! Keep the import in the project, never apply an edit on completion.
use super::*;
use crate::agent::Request;
use std::sync::{
  Arc,
  atomic::{AtomicUsize, Ordering},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Import {
  paths: Vec<PathBuf>,
  fps: u32,
}

impl Import {
  pub(super) fn parse(mut command: Value) -> Result<Self, String> {
    let fields = command.as_object_mut().ok_or("Invalid command.")?;
    fields.remove("op");
    fields.remove("action");
    serde_json::from_value(command).map_err(|e| format!("Invalid frame import. {e}"))
  }
}

pub(super) struct Progress {
  done: Arc<AtomicUsize>,
  total: usize,
}

impl Progress {
  pub(super) fn state(&self) -> Value {
    json!({"completed": self.done.load(Ordering::Relaxed), "total": self.total})
  }
}

impl Review {
  pub(super) fn start_frame_import(
    &mut self,
    import: Import,
    request: Request,
    binding: Option<String>,
    window: &Window,
    cx: &mut Context<Self>,
  ) {
    if self.control.frame_import.is_some() {
      request.respond(
        json!({"ok":false,"error":"Another PNG import is in progress.",
        "state":self.agent_state(window,cx)}),
      );
      return;
    }
    let Some(deadline) = request.begin_frame_import() else {
      return;
    };
    let revision = self.control.revision;
    let progress = Progress {
      done: Arc::new(AtomicUsize::new(0)),
      total: import.paths.len(),
    };
    let counter = Arc::downgrade(&progress.done);
    self.control.frame_import = Some(progress);
    let folder = self.clips_dir.clone();
    let root = folder.clone();
    let task = cx.background_executor().spawn(async move {
      let source = crate::scene::assets::import_frames(&root, &import.paths, import.fps, |done| {
        let Some(count) = counter.upgrade() else {
          return false;
        };
        count.store(done, Ordering::Relaxed);
        Instant::now() < deadline
      })
      .map_err(|e| format!("Cannot import artwork. {e:#}"))?;
      let duration = source.duration(&Default::default())?;
      Ok::<_, String>(json!({"duration_ms":duration,"source":source}))
    });
    cx.spawn_in(window, async move |view, cx| {
      let result = task.await;
      let _ = cx.update(|window, cx| {
        view.update(cx, |v, cx| {
          v.control.frame_import = None;
          if v.clips_dir != folder {
            request.respond(json!({"ok":false, "error":"The window switched clip folders."}));
            return;
          }
          if result.is_ok() {
            // Preserve a newer command's target if the agent kept working.
            if v.control.revision == revision && binding.is_some() {
              v.control.agent_sequence = binding;
            }
            v.control.revision += 1;
            window.refresh();
            cx.notify();
          }
          let state = v.agent_state(window, cx);
          request.respond(match result {
            Ok(data) => json!({"ok":true,"data":data,"state":state}),
            Err(error) => json!({"ok":false,"error":error,"state":state}),
          });
        })
      });
    })
    .detach();
  }
}
