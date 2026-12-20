use crate::workspace::{self, Document, Preferences};
use crate::{
  control::{self, Action},
  model::{self, Model, Scope, Watcher},
  preview::{Preview, Waveform},
  transport::{Subject, Transport},
};
#[cfg(feature = "visual-tests")]
use anyhow::{Context as _, bail};
use anyhow::{Result, ensure};
use gpui::{Context, FocusHandle, Window};
use review_agent::transport::Server;
use review_core::{Id, Object, Time};
use review_media::MediaRoot;
use review_render::Observer;
use serde_json::{Value, json};
use std::{
  path::PathBuf,
  sync::mpsc::Receiver,
  time::{Duration, Instant},
};

pub struct Review {
  pub model: Model,
  pub preview: Preview,
  pub transport: Transport,
  pub waveform: Waveform,
  pub source_wave: Waveform,
  root: MediaRoot,
  watcher: Watcher,
  pub server: Option<Server>,
  sessions: control::Sessions,
  workspace: Option<PathBuf>,
  pub opening: bool,
  commands: Option<Receiver<control::Pending>>,
  #[cfg(feature = "visual-tests")]
  socket: Option<PathBuf>,
  pub offscreen: bool,
  pub focus: Option<FocusHandle>,
  pub show_library: bool,
  pub show_inspector: bool,
  pub show_history: bool,
  pub error: Option<String>,
  pub document_error: Option<String>,
  pub orbit_drag: Option<(gpui::Point<gpui::Pixels>, Observer)>,
  pub scrub: Option<(f32, f32, bool)>,
  pub viewport: crate::timeline::Viewport,
  pub layout: crate::timeline::Layout,
  pub sequence_menu: bool,
}

impl Review {
  pub fn new(
    document: Document,
    prefs: Preferences,
    workspace: Option<PathBuf>,
    socket: Option<PathBuf>,
    offscreen: bool,
  ) -> Result<Self> {
    let Document {
      session,
      model,
      work,
      media: root,
    } = document;
    let sessions = std::sync::Arc::new(std::sync::RwLock::new(session));
    let (server, commands) = control::listen(socket.as_deref(), sessions.clone())?;
    let watcher = model::watch(work, model.history.clone(), model.status.token)?;
    let mut preview = Preview::new(root.clone())?;
    preview.request(&model, true, false);
    let waveform = Waveform::request(
      root.clone(),
      &model,
      model.sequence.clone().map(Subject::Sequence),
    );
    let source_wave = Waveform::request(
      root.clone(),
      &model,
      model.source.clone().map(Subject::Source),
    );
    let mut transport = Transport::new(root.clone(), offscreen)?;
    transport.muted = prefs.muted;
    transport.looping = prefs.looping;
    let [show_library, show_inspector, show_history] = prefs.panels.unwrap_or([true, true, false]);
    let mut view = Self {
      model,
      preview,
      transport,
      waveform,
      source_wave,
      root,
      watcher,
      server,
      sessions,
      workspace,
      opening: false,
      commands: Some(commands),
      #[cfg(feature = "visual-tests")]
      socket,
      offscreen,
      focus: None,
      show_library,
      show_inspector,
      show_history,
      error: None,
      document_error: None,
      orbit_drag: None,
      scrub: None,
      viewport: prefs.viewport,
      layout: Default::default(),
      sequence_menu: false,
    };
    view.thumbnails(None);
    Ok(view)
  }

  pub fn attach(mut self, window: &mut Window, cx: &mut Context<Self>) -> Self {
    self.layout = crate::timeline::Layout::from_window(window);
    self.layout.view = self.viewport;
    cx.on_app_quit(|v, _| {
      v.flush_preferences();
      async {}
    })
    .detach();
    cx.on_release(|v, _| v.flush_preferences()).detach();
    self.thumbnails(None);
    let focus = cx.focus_handle();
    window.focus(&focus, cx);
    self.focus = Some(focus);
    let commands = self.commands.take().unwrap();
    let hidden = self.offscreen;
    cx.spawn_in(window, async move |view, cx| {
      let mut delay = 6;
      loop {
        cx.background_executor()
          .timer(Duration::from_millis(delay))
          .await;
        let result = cx.update(|window, cx| {
          if hidden && (window.is_window_active() || window.is_visible()) {
            eprintln!("A hidden review window became visible or active.");
            cx.quit();
            return false;
          }
          let Ok((changed, playing, busy)) = view.update(cx, |review, cx| {
            let changed = review.tick(window);
            if changed {
              cx.notify();
            }
            (
              changed,
              review.transport.playing(),
              !review.preview.ready(&review.model),
            )
          }) else {
            return false;
          };
          delay = if playing {
            6
          } else if busy {
            10
          } else {
            28
          };
          if hidden && playing && changed {
            window.refresh();
            window.draw(cx).clear(cx);
          }
          for command in commands.try_iter().take(16) {
            if Instant::now() > command.deadline {
              let _ = command.reply.send(control::error("request expired"));
              continue;
            }
            #[cfg(feature = "visual-tests")]
            if hidden && matches!(command.action, Action::WindowFrame {}) {
              window.refresh();
              window.draw(cx).clear(cx);
            }
            #[cfg(feature = "visual-tests")]
            if hidden
              && matches!(
                command.action,
                Action::PointerTest { .. } | Action::KeyTest { .. }
              )
            {
              let answer = control::result(control::test_input(&command.action, window, cx));
              let _ = command.reply.send(answer);
              continue;
            }
            let result = view.update(cx, |review, cx| review.handle(command.action, window, cx));
            let response = match result {
              Ok(data) => control::result(data),
              Err(_) => control::error("window closed"),
            };
            let _ = command.reply.send(response);
          }
          true
        });
        if !matches!(result, Ok(true)) {
          break;
        }
      }
    })
    .detach();
    self
  }

  fn flush_preferences(&mut self) {
    if self.offscreen {
      return;
    }
    let Some(path) = self.workspace.take() else {
      return;
    };
    let prefs = Preferences {
      viewport: self.viewport,
      panels: Some([self.show_library, self.show_inspector, self.show_history]),
      muted: self.transport.muted,
      looping: self.transport.looping,
    };
    if let Ok(session) = self.sessions.read()
      && let Err(e) = workspace::save(&path, &session, &self.model, prefs)
    {
      eprintln!("Could not save local workspace: {e:#}");
    }
  }

  fn switch_document(&mut self, doc: Document) -> Result<()> {
    let mut next = Self::new(doc, Preferences::default(), None, None, self.offscreen)?;
    let session = next
      .sessions
      .read()
      .map_err(|_| anyhow::anyhow!("session unavailable"))?
      .clone();
    *self
      .sessions
      .write()
      .map_err(|_| anyhow::anyhow!("session unavailable"))? = session;
    next.sessions = self.sessions.clone();
    next.server = self.server.take();
    next.focus = self.focus.take();
    next.workspace = self.workspace.take();
    #[cfg(feature = "visual-tests")]
    {
      next.socket = self.socket.take();
    }
    next.layout = self.layout;
    next.layout.view = next.viewport;
    next.thumbnails(None);
    *self = next;
    Ok(())
  }

  pub fn choose_working(&mut self, cx: &mut Context<Self>) {
    if self.offscreen || self.opening {
      return;
    }
    self.opening = true;
    cx.notify();
    let pick = cx.prompt_for_paths(gpui::PathPromptOptions {
      files: true,
      directories: false,
      multiple: false,
      prompt: Some("Open working file (.changes)".into()),
    });
    cx.spawn(async move |view, cx| {
      let result = match pick.await {
        Ok(Ok(Some(paths))) if !paths.is_empty() => {
          let path = paths[0].clone();
          Some(
            cx.background_executor()
              .spawn(async move { Document::discover(&path) })
              .await,
          )
        }
        Ok(Ok(_)) => None,
        Ok(Err(e)) => Some(Err(e)),
        Err(_) => None,
      };
      let _ = view.update(cx, |v, cx| {
        v.opening = false;
        if let Some(result) = result
          && let Err(err) = result.and_then(|doc| v.switch_document(doc))
        {
          v.error = Some(format!("Could not open working file · {err:#}"));
        }
        cx.notify();
      });
    })
    .detach();
  }

  pub fn library(&self) -> Vec<Id> {
    let mut items = self
      .model
      .project
      .entries()
      .filter_map(|(id, e)| {
        let group = match &e.object {
          Object::Media(_) => 1,
          Object::Scene2D(_) => 0,
          Object::Animation(_) => 2,
          Object::Clip(_) => 3,
          _ => return None,
        };
        ((group == 3) == (self.model.scope == Scope::Clips))
          .then(|| (group, e.name.to_lowercase(), id.clone()))
      })
      .collect::<Vec<_>>();
    items.sort();
    items.into_iter().map(|(_, _, id)| id).collect()
  }
  pub fn thumbnails(&mut self, previous: Option<&review_core::Project>) {
    let samples = self.layout.tiles(&self.model);
    let mut ids = self.layout.shots(&self.model);
    ids.extend(self.library().into_iter().take(160));
    if let Some(c) = self.model.cut() {
      ids.push(c.shot.clone());
    }
    if let Some(id) = &self.model.source {
      ids.push(id.clone());
    }
    self.preview.thumbnails(&self.model, ids, samples, previous);
  }
  fn update_waveforms(&mut self, sequence: bool) {
    let m = &self.model;
    if sequence {
      self.waveform = Waveform::request(
        self.root.clone(),
        m,
        m.sequence.clone().map(Subject::Sequence),
      );
    }
    self.source_wave =
      Waveform::request(self.root.clone(), m, m.source.clone().map(Subject::Source));
  }

  pub fn play(&mut self) {
    let m = &mut self.model;
    if m.duration() == Time::ZERO {
      self.transport.stop();
      return;
    }
    if let Some(subject) = m.subject() {
      self
        .transport
        .play(m.project.clone(), subject, m.current(), m.duration());
    }
  }

  fn tick(&mut self, window: &Window) -> bool {
    let mut changed = false;
    for update in self.watcher.arrivals.try_iter().collect::<Vec<_>>() {
      let previous = self.model.project.clone();
      let result = update.and_then(|(state, info)| self.model.refresh(state, info));
      self.document_error = result.err().map(|e| format!("Cannot follow edits · {e:#}"));
      if self.document_error.is_none() {
        self.thumbnails(Some(&previous));
        self
          .preview
          .request(&self.model, true, self.transport.playing());
        self.update_waveforms(true);
        if self.transport.playing() {
          self.play();
        }
      }
      changed = true;
    }
    if let Some(at) = self.transport.position() {
      let end = self.model.duration();
      let old = self.model.current();
      if at >= end {
        if self.transport.looping {
          self.model.seek(Time::ZERO);
          self.play();
        } else {
          self.transport.stop();
          self.model.seek(end);
        }
        changed = true;
        self
          .preview
          .request(&self.model, false, self.transport.playing());
      } else {
        let next = self.model.frame_start(at);
        if next > old {
          self.model.seek(next);
          self
            .preview
            .request(&self.model, false, self.transport.playing());
          changed = true;
        }
      }
    }
    let mut layout = crate::timeline::Layout::from_window(window);
    if self.transport.playing() {
      self.viewport.follow(&self.model);
    }
    layout.view = self.viewport;
    if layout != self.layout {
      self.layout = layout;
      self.thumbnails(None);
      changed = true;
    }
    changed |= self.preview.poll(self.transport.playing());
    changed |= self.waveform.poll();
    changed |= self.source_wave.poll();
    changed
  }

  pub fn status(&self, window: &Window) -> Value {
    let m = &self.model;
    let t = &self.transport;
    let p = &self.preview;
    let cut = m.cut();
    let error = p
      .image(false)
      .and_then(|i| i.as_ref().err())
      .or(p.error.as_ref());
    json!({
      "version":crate::VERSION, "build":crate::BUILD,"process_id":std::process::id(),
      "working_id":m.status.id, "project_id":m.status.project,
      "token":m.status.token,"generation":m.status.generation,"base":m.status.base,"dirty":m.status.dirty,
      "offscreen":self.offscreen,"active":window.is_window_active(),"visible":window.is_visible(),
      "width":f32::from(window.viewport_size().width),"height":f32::from(window.viewport_size().height),
      "sequence":m.sequence,"placement":cut.map(|c|&c.placement),"shot":cut.map(|c|&c.shot),
      "at":m.current(),"sequence_at":m.at,"duration":m.duration(),"mode":m.mode,"scope":m.scope,"source":m.source,
      "local":cut.and_then(|c|m.at.minus(c.span.start).ok()),"compare":m.reference.as_ref().map(|r|r.revision),
      "hidden":m.visibility.hidden,"solo":m.visibility.solo,
      "observer":{"yaw":m.observer.yaw,"pitch":m.observer.pitch,"zoom":m.observer.zoom},
      "ready":p.ready(m),"shown_at":p.at(),"latency_ms":p.latency_ms(),"presented":p.presented,"prefetched":p.hits,"buffered":p.buffered(),"pending":p.pending,
      "tiles":p.thumbs.len(),"strip":p.strip.len(),"zoom":self.viewport.zoom,"timeline_start":self.viewport.start,"waveform":self.waveform.data.len(),"waveform_pending":self.waveform.pending()||self.source_wave.pending(),
      "playing":t.playing(),"audio_clock":t.uses_audio(),"muted":t.muted,"audio_peak":t.peak,
      "audio_warning":t.warning,"error":error.or(self.document_error.as_ref()).or(self.error.as_ref()),
      "comparison_error":p.image(true).and_then(|i|i.as_ref().err()),"sides":if p.image(true).is_some(){2}else{1},
      "library":self.show_library,"inspector":self.show_inspector,"history_panel":self.show_history,
    })
  }

  pub fn apply(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
    if let Err(e) = self.handle(action, window, cx) {
      self.error = Some(format!("{e:#}"));
      cx.notify();
    }
  }
  fn handle(
    &mut self,
    action: Action,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<Value> {
    use Action::*;
    let mut reframe = false;
    let mut reposition = false;
    let mut sources = false;
    let mut sequence = false;
    let mut thumbs = false;
    match action {
      View {} => return Ok(self.status(window)),
      Play {} => {
        ensure!(
          self.model.duration() > Time::ZERO,
          "no timed input selected"
        );
        if self.model.current() >= self.model.last_frame() {
          self.model.seek(Time::ZERO);
          reframe = true;
        }
        self.play();
        if !reframe {
          self.preview.request(&self.model, false, true);
        }
      }
      Pause {} => {
        self.transport.stop();
        self
          .preview
          .request(&self.model, false, self.transport.playing());
      }
      Step { forward } => {
        self.transport.stop();
        self.model.step_by(forward);
        reposition = true;
      }
      Seek { at } => {
        self.model.seek(at);
        reposition = true;
      }
      SelectShot { placement } => {
        self.model.select_shot(&placement)?;
        sources = true;
        reposition = true;
      }
      SelectSequence { id } => {
        self.model.select_sequence(id)?;
        sources = true;
        sequence = true;
        reposition = true;
        self.sequence_menu = false;
      }
      SelectSource { id } => {
        self.model.select_source(id)?;
        sources = true;
        reposition = true;
      }
      Timeline { zoom, start } => {
        self.viewport = crate::timeline::Viewport::new(zoom, start)?;
        self.layout.view = self.viewport;
        thumbs = true;
      }
      Scope { scope } => {
        self.model.scope = scope;
        thumbs = true;
      }
      Mode { mode } => {
        ensure!(
          self.model.source.is_none(),
          "return to the sequence to change the viewpoint"
        );
        self.model.mode = mode;
        reframe = true;
      }
      Orbit { yaw, pitch, zoom } => {
        ensure!(
          self.model.mode == model::Mode::Scene && self.model.source.is_none(),
          "select the scene view first"
        );
        ensure!(
          yaw.abs() <= 85. && pitch.abs() <= 80. && (0.1..=8.).contains(&zoom),
          "observer outside supported range"
        );
        self.model.observer = Observer { yaw, pitch, zoom };
        reframe = true;
      }
      PreviewLayer { scene, layer, mode } => {
        self.model.preview_layer(scene, layer, mode)?;
        reframe = true;
      }
      ResetPreview {} => {
        self.model.visibility = Default::default();
        self.model.observer = Default::default();
        reframe = true;
      }
      Compare { revision } => {
        self.model.compare(revision)?;
        reframe = true;
      }
      Mute { muted } => {
        self.transport.muted = muted;
        if self.transport.playing() {
          self.play();
        }
      }
      Loop { enabled } => self.transport.looping = enabled,
      HistoryPanel { open } => {
        self.show_history = open;
        self.show_inspector = true;
      }
      LibraryPanel { open } => self.show_library = open,
      InspectorPanel { open } => self.show_inspector = open,
      Focus {} => {
        if !self.offscreen {
          window.activate_window();
        }
      }
      #[cfg(feature = "visual-tests")]
      PointerTest { .. } | KeyTest { .. } => bail!("gestures require a hidden test window"),
      #[cfg(feature = "visual-tests")]
      OpenTest { file } => {
        ensure!(
          self.offscreen,
          "opening a test fixture requires a hidden window"
        );
        let name = std::path::Path::new(&file);
        ensure!(
          name.file_name() == Some(name.as_os_str())
            && name.extension().is_some_and(|e| e == "changes"),
          "choose a sibling test working file"
        );
        let parent = self
          .sessions
          .read()
          .map_err(|_| anyhow::anyhow!("session unavailable"))?
          .working
          .as_ref()
          .and_then(|p| p.parent())
          .context("missing fixture directory")?
          .to_owned();
        let target = parent.join(file);
        ensure!(
          target.symlink_metadata()?.file_type().is_file(),
          "expected a regular fixture"
        );
        self.switch_document(Document::discover(&target)?)?;
      }
      #[cfg(feature = "visual-tests")]
      WindowFrame {} => {
        ensure!(self.offscreen, "readback requires a hidden test window");
        return control::capture(
          window,
          self.socket.as_deref().context("test socket missing")?,
        );
      }
      #[cfg(feature = "visual-tests")]
      QuitTest {} => {
        if !self.offscreen {
          bail!("only hidden tests can quit remotely")
        }
        cx.quit();
      }
    }
    self.error = None;
    if reposition && self.scrub.is_none() {
      self.viewport.follow(&self.model);
      self.layout.view = self.viewport;
      thumbs = true;
    }
    if sources || thumbs {
      self.thumbnails(None);
    }
    if sources {
      self.update_waveforms(sequence);
    }
    if reposition && self.transport.playing() {
      self.play();
    }
    if reposition || reframe {
      self
        .preview
        .request(&self.model, self.scrub.is_none(), self.transport.playing());
    }
    cx.notify();
    Ok(self.status(window))
  }
}
