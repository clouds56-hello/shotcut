use crate::workspace::{self, Document, Preferences};
use crate::{
  alternatives::Alternatives,
  control::{self, Action},
  library::{BrowserPage, Library, ShotList, ShotSide},
  media_files::MediaFiles,
  model::{self, Model, Watcher},
  preview::{FrameChange, Preview, Tile, Waveform},
  transport::{Subject, Transport},
};
#[cfg(feature = "visual-tests")]
use anyhow::bail;
use anyhow::{Context as _, Result, ensure};
use gpui::{Context, FocusHandle, Window};
use review_agent::transport::Server;
use review_core::Time;
use review_media::MediaRoot;
use review_render::Observer;
use serde_json::{Value, json};
use std::{
  path::PathBuf,
  sync::mpsc::Receiver,
  time::{Duration, Instant},
};

pub(crate) mod color;
pub(crate) mod crossings;
pub mod discussion;
mod exports;
mod framing;
pub(crate) mod handoff;
mod mix;
mod open;
mod proxies;
mod scan;
mod sources;
pub use exports::MovieSearch;
pub use proxies::Proxies;
mod versions;
pub use mix::{MixSelection, MixView};

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Panel {
  Picture,
  History,
  Mixer,
  Color,
  Comments,
}

#[derive(Clone, Copy, PartialEq)]
enum Origin {
  Requested,
  Displayed,
}

#[cfg(feature = "visual-tests")]
pub(crate) type MonitorBounds = std::rc::Rc<std::cell::Cell<Option<[u32; 4]>>>;

pub struct Review {
  work: review_store::WorkingCopy,
  pub versions: crate::versions::Versions,
  pub comments: discussion::Comments,
  pub model: Model,
  pub alternatives: Alternatives,
  pub library: Library,
  pub files: MediaFiles,
  pub folders: crate::folders::Panel,
  pub find: Option<gpui::Entity<crate::ui::field::Field>>,
  pub inspector_thumbnails: crate::ui::VisibleThumbnails,
  #[cfg(feature = "visual-tests")]
  pub monitor_bounds: [MonitorBounds; 2],
  pub overlay_thumbnails: crate::ui::VisibleThumbnails,
  pub overlay_scroll: gpui::UniformListScrollHandle,
  pub scene_scroll: gpui::UniformListScrollHandle,
  pub preview: Preview,
  pub trails: crate::preview::Trails,
  pub framing: framing::FramingReview,
  pub crossings: crossings::Crossings,
  pub proxies: Proxies,
  pub transport: Transport,
  pub waveform: Waveform,
  pub source_wave: Waveform,
  pub reference_wave: Waveform,
  pub audition: model::Audition,
  pub graph_scroll: gpui::ScrollHandle,
  pub inspector_scrolls: crate::ui::InspectorScrolls,
  root: MediaRoot,
  watcher: Watcher,
  pub server: Option<Server>,
  sessions: control::Sessions,
  workspace: Option<PathBuf>,
  pub(crate) update_instance: Option<uuid::Uuid>,
  pub opening: bool,
  pending_steps: i32,
  commands: Option<Receiver<control::Pending>>,
  #[cfg(feature = "visual-tests")]
  socket: Option<PathBuf>,
  pub offscreen: bool,
  pub focus: Option<FocusHandle>,
  /// Cinema temporarily covers the edit layout. Its panel choices,
  /// scroll anchors and the timeline viewport remain independent.
  pub cinema: bool,
  resume_tiles: bool,
  pub show_library: bool,
  pub show_inspector: bool,
  pub panel: Panel,
  pub sound: MixSelection,
  pub show_warnings: bool,
  pub scopes_open: bool,
  pub expanded_grade: Option<control::GradeTarget>,
  pub grade_page: color::GradePage,
  pub adding_grade: Option<review_core::Id>,
  pub error: Option<String>,
  pub document_error: Option<String>,
  pub drag: Option<crate::ui::Drag>,
  pub pending_layer_pick: Option<std::rc::Rc<()>>,
  pub curve_x: Option<gpui::Pixels>,
  pub layout: crate::timeline::Layout,
  pub sequence_menu: bool,
  pub tab_strip: crate::ui::TabStrip,
  pub quality_menu: bool,
  pub people_menu: Option<crate::ui::PeopleMenu>,
  pub image_zoom: crate::magnify::Zoom,
}

impl Review {
  pub(crate) fn reveal_editor(&mut self) {
    if self.cinema {
      self.cinema = false;
      // Wait for GPUI to lay out the restored lists before scheduling
      // them. The first frame can reuse their last complete images.
      self.resume_tiles = true;
    }
  }

  pub(crate) fn library_visible(&self) -> bool {
    self.show_library && !self.cinema
  }

  pub(crate) fn inspector_visible(&self) -> bool {
    self.show_inspector && !self.cinema
  }

  fn following_inspected_layer(&self) -> bool {
    self.inspector_visible()
      && self.active_panel() == Panel::Picture
      && self.preview.inspected_part(&self.model).is_some()
      && self.detail_scroll().following_selection()
  }

  pub fn history_open(&self) -> bool {
    self.panel == Panel::History
  }

  /// Keep the previous inspection task parked when drilling into an input.
  pub fn active_panel(&self) -> Panel {
    match self.panel {
      Panel::Mixer if self.model.source.is_some() => Panel::Picture,
      Panel::Color
        if !self.model.can_inspect_color() || self.model.view_mode() != model::Mode::Camera =>
      {
        Panel::Picture
      }
      panel => panel,
    }
  }

  pub fn new(
    document: Document,
    prefs: Preferences,
    workspace: Option<PathBuf>,
    socket: Option<PathBuf>,
    installation: Option<PathBuf>,
    offscreen: bool,
  ) -> Result<Self> {
    let Document {
      session,
      resumed,
      mut model,
      work,
      media: root,
    } = document;
    model.viewport = prefs.viewport;
    let mut alternatives = Alternatives::new(
      session
        .working
        .clone()
        .ok_or_else(|| anyhow::anyhow!("Missing working file"))?,
      model.status.project,
    );
    let proxies = Proxies::new(session.proxy_store(model.status.project))?;
    let store = session.folder_store(model.status.project);
    let locations = store.load()?;
    let generation = locations.generation;
    let root = locations.bind(root);
    let folders = crate::folders::Panel::new(locations, &model.project);
    let files = MediaFiles::new(&session, model.status.id);
    let sessions = std::sync::Arc::new(std::sync::RwLock::new(session));
    let installation =
      installation.filter(|_| !offscreen && workspace.is_some() && socket.is_some());
    let update_instance = installation.as_ref().map(|_| uuid::Uuid::new_v4());
    let (server, commands) = control::listen(socket.as_deref(), sessions.clone(), installation)?;
    let watcher = model::watch(
      work.clone(),
      model.history.clone(),
      &model.status,
      store,
      generation,
    )?;
    let mut preview = Preview::new(root.clone())?;
    preview.quality = prefs.quality;
    let waveform = Waveform::request(
      root.clone(),
      &model.project,
      model.sequence.clone().map(Subject::Sequence),
    );
    let source_wave = Waveform::request(
      root.clone(),
      &model.project,
      model.source.clone().map(Subject::Source),
    );
    let mut transport = Transport::new(root.clone(), offscreen)?;
    transport.muted = prefs.muted;
    transport.looping = prefs.looping;
    let [show_library, show_inspector, show_history] = prefs.panels.unwrap_or([true, true, false]);
    if show_inspector && show_history {
      alternatives.scan();
    }
    let mut view = Self {
      work,
      versions: Default::default(),
      comments: Default::default(),
      library: Library::open(&model, &root),
      files,
      folders,
      find: None,
      alternatives,
      inspector_thumbnails: Default::default(),
      #[cfg(feature = "visual-tests")]
      monitor_bounds: Default::default(),
      overlay_thumbnails: Default::default(),
      overlay_scroll: Default::default(),
      scene_scroll: Default::default(),
      model,
      preview,
      trails: Default::default(),
      framing: Default::default(),
      crossings: Default::default(),
      proxies,
      transport,
      waveform,
      source_wave,
      reference_wave: Waveform::default(),
      audition: Default::default(),
      graph_scroll: Default::default(),
      inspector_scrolls: Default::default(),
      root,
      watcher,
      server,
      sessions,
      workspace,
      update_instance,
      opening: false,
      pending_steps: 0,
      commands: Some(commands),
      #[cfg(feature = "visual-tests")]
      socket,
      offscreen,
      focus: None,
      cinema: false,
      resume_tiles: false,
      show_library,
      show_inspector,
      panel: if show_history {
        Panel::History
      } else {
        Panel::Picture
      },
      sound: Default::default(),
      scopes_open: false,
      show_warnings: false,
      expanded_grade: None,
      grade_page: Default::default(),
      adding_grade: None,
      error: None,
      document_error: None,
      drag: None,
      pending_layer_pick: None,
      curve_x: None,
      layout: Default::default(),
      sequence_menu: false,
      tab_strip: Default::default(),
      quality_menu: false,
      people_menu: None,
      image_zoom: Default::default(),
    };
    if let Some((settings, proposal)) = resumed {
      view.versions.proposal = proposal;
      view.panel = settings.panel;
      view.expanded_grade = settings
        .expanded_grade
        .filter(|target| view.validate_grade(target).is_ok());
      view.grade_page = settings.grade_page;
      if view.coloring()
        && let Some(target) = &view.expanded_grade
      {
        view.reveal_grade(&target.owner, &target.pass);
      }
      view.cinema = settings.cinema;
      view.library.resume(settings.browsing);
      view.library.reconcile(&mut view.model);
      view.comments.restore(settings.discussion, &view.model);
      view.audition = settings.audition;
      view.image_zoom = settings.zoom;
      view.proxies.enabled = settings.proxies;
      view.scopes_open = settings.scopes;
      view.show_warnings = settings.warnings;
      view.sync_scopes();
      view.update_reference_wave();
      if view.mixing() {
        view.change_solo(settings.solo)?;
        view.open_mix(true, settings.sound)?;
      }
    }
    view.error = view.model.lane_notice.take();
    view.reveal_selected_lane();
    view
      .preview
      .request(&view.model, FrameChange::Replace, false);
    view.thumbnails(None);
    Ok(view)
  }

  pub fn attach(mut self, window: &mut Window, cx: &mut Context<Self>) -> Self {
    self.layout = crate::timeline::Layout::from_window(window);
    self.layout.view = self.model.viewport;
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
    if self.comments.composing() && self.reading_comments() {
      self.focus_comment(window, cx);
      self.leave_comment(window, cx);
    }
    let commands = self.commands.take().unwrap();
    let (signal, completions) = async_channel::bounded(1);
    self.preview.interactive_ready = Some(signal);
    let hidden = self.offscreen;
    // An async picker, verification or child event can update a paused
    // view between ticks. Offscreen windows get no platform frames. Fold
    // all such notifications into the next draw, including after a switch
    // of documents in this same entity.
    let repaint = std::rc::Rc::new(std::cell::Cell::new(false));
    if hidden {
      let requested = repaint.clone();
      cx.observe_self(move |_, _| requested.set(true)).detach();
    }
    cx.spawn_in(window, async move |view, cx| {
      let mut deadline = Instant::now() + Duration::from_millis(6);
      loop {
        // Take time spent dispatching and drawing out of the wait. A
        // timer still yields to other work after a missed deadline.
        let wait = deadline
          .saturating_duration_since(Instant::now())
          .max(Duration::from_micros(500));
        // A pointer gesture can start just after a paused tick. Wake on
        // an interactive result even if the idle timer is still pending.
        let timer = cx.background_executor().timer(wait);
        let wake = futures_lite::future::or(async { completions.recv().await.ok() }, async {
          timer.await;
          None
        })
        .await;
        let mut draw_hidden = false;
        let result = cx.update(|window, cx| {
          if hidden && (window.is_window_active() || window.is_visible()) {
            eprintln!("A hidden review window became visible or active.");
            cx.quit();
            return false;
          }
          let Ok(changed) = view.update(cx, |review, cx| {
            if review.server.as_ref().is_some_and(Server::drained) {
              cx.quit();
              return false;
            }
            let started = Instant::now();
            let changed = review.tick(window);
            review
              .preview
              .trace_tick(deadline, started, review.transport.timing, wake);
            if changed {
              cx.notify();
            }
            changed
          }) else {
            return false;
          };
          // Invisible windows do not receive regular platform frames.
          // Lay out changed views even when paused so virtual lists can
          // request their visible rows without a capture or a play command.
          draw_hidden = hidden && changed;
          for command in commands.try_iter().take(16) {
            if Instant::now() > command.deadline {
              let _ = command.reply.send(Err(anyhow::anyhow!("request expired")));
              continue;
            }
            draw_hidden |= hidden
              && !matches!(
                command.action,
                Action::View {} | Action::ImportStatus { .. } | Action::Focus {}
              );
            #[cfg(feature = "visual-tests")]
            if hidden && matches!(command.action, Action::WindowFrame {} | Action::QuitTest {}) {
              draw_hidden = false;
              repaint.set(false);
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
                Action::PointerTest { .. }
                  | Action::ScrollTest { .. }
                  | Action::PinchTest { .. }
                  | Action::KeyTest { .. }
              )
            {
              let answer = control::test_input(&command.action, window, cx, |app, key| {
                view
                  .read_with(app, |v, _| v.inspector_thumbnails.center(key))
                  .ok()
                  .flatten()
              })
              .map(control::Reply::Data);
              let _ = command.reply.send(answer);
              continue;
            }
            let response = view
              .update(cx, |review, cx| {
                let result = review.handle(command.action, window, cx)?;
                Ok(result.unwrap_or_else(|| control::Reply::Data(review.status(window))))
              })
              .unwrap_or_else(|_| Err(anyhow::anyhow!("window closed")));
            let _ = command.reply.send(response);
          }
          // A queued play can turn an idle viewer into a running one in
          // this dispatch. Use the new state, even on the first frame.
          let Ok(next) = view.read_with(cx, |v, _| v.next_tick(Instant::now())) else {
            return false;
          };
          deadline = next;
          true
        });
        if !matches!(result, Ok(true)) {
          break;
        }
        // Flush child events before layout. Text services can update the
        // search results after the input handler has returned.
        if hidden
          && (repaint.replace(false) || draw_hidden)
          && cx
            .update(|window, cx| {
              window.refresh();
              window.draw(cx).clear(cx);
              #[cfg(windows)]
              crate::hidden::request_paint(window);
            })
            .is_err()
        {
          break;
        }
      }
    })
    .detach();
    self
  }

  fn next_tick(&self, now: Instant) -> Instant {
    let m = &self.model;
    let ready = self.preview.ready(m);
    // A gesture can receive another move before the next paused tick.
    let inspecting = self.preview.interacting();
    if inspecting && !ready {
      return now + Duration::from_millis(4);
    }
    if !self.transport.playing() && inspecting {
      return now + Duration::from_millis(8);
    }
    if !self.transport.playing() {
      return now + Duration::from_millis(if ready { 28 } else { 10 });
    }
    if self.transport.preparing() {
      return now + Duration::from_millis(3);
    }
    // Wake at the next picture boundary. An audio clock keeps polling
    // for actual device readings even between distant pictures.
    if ready
      && !self.transport.video_buffering
      && let Ok(next) = m.frame_start(m.current()).sample_plus(m.step())
    {
      let wake = self.transport.wake_for(next.min(m.playback_end()), now);
      return if inspecting {
        wake.min(now + Duration::from_millis(8))
      } else {
        wake
      };
    }
    now + Duration::from_millis(6)
  }

  fn flush_preferences(&mut self) {
    if self.offscreen {
      return;
    }
    let Some(path) = self.workspace.take() else {
      return;
    };
    if let Err(e) = self
      .active_session()
      .and_then(|session| workspace::save(&path, &session, &self.model, self.preferences()))
    {
      eprintln!("Could not save local workspace: {e:#}");
    }
  }

  fn preferences(&self) -> Preferences {
    Preferences {
      viewport: self.model.viewport,
      panels: Some([self.show_library, self.show_inspector, self.history_open()]),
      quality: self.preview.quality,
      muted: self.transport.muted,
      looping: self.transport.looping,
    }
  }

  fn switch_document(&mut self, mut doc: Document) -> Result<()> {
    ensure!(
      !self.comments.busy(),
      "Finishing a comment in the current project. Try again after it saves."
    );
    doc.session.locations = self.active_session()?.locations;
    let mut next = Self::new(
      doc,
      Preferences::default(),
      None,
      None,
      None,
      self.offscreen,
    )?;
    let session = next
      .sessions
      .read()
      .map_err(|_| anyhow::anyhow!("session unavailable"))?
      .clone();
    *self
      .sessions
      .write()
      .map_err(|_| anyhow::anyhow!("session unavailable"))? = session;
    next.files.continue_imports(&mut self.files);
    next.sessions = self.sessions.clone();
    next.server = self.server.take();
    next.preview.interactive_ready = self.preview.interactive_ready.take();
    next.focus = self.focus.take();
    next.workspace = self.workspace.take();
    next.update_instance = self.update_instance;
    #[cfg(feature = "visual-tests")]
    {
      next.socket = self.socket.take();
    }
    next
      .comments
      .switch_from(&mut self.comments, &self.model, &next.model);
    next.layout = self.layout;
    next.layout.view = next.model.viewport;
    next.thumbnails(None);
    *self = next;
    Ok(())
  }

  pub fn active_session(&self) -> Result<review_agent::Session> {
    self
      .sessions
      .read()
      .map(|s| s.clone())
      .map_err(|_| anyhow::anyhow!("Session unavailable"))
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

  pub fn thumbnails(&mut self, invalid: Option<&std::collections::BTreeSet<review_core::Id>>) {
    let mut samples = vec![];
    self.inspector_thumbnails.schedule(&mut samples);
    if self.cinema || self.resume_tiles {
      self.preview.park_thumbnails(&self.model, invalid, samples);
      return;
    }
    samples.extend(self.layout.tiles(&self.model));
    self.overlay_thumbnails.schedule(&mut samples);
    // Shots are already sampled at their displayed times. Only request
    // a separate midpoint when a library or inspector row needs one.
    let mut ids = Vec::new();
    if self.show_library && !self.files.open && self.library.page == BrowserPage::Collections {
      self.library.schedule(self.model.scope, &mut ids);
      if !self.library.cues.is_empty() {
        ids.retain(|id| {
          if let Some(cue) = self.library.cues.get(id) {
            samples.push(Tile::live(id.clone(), Some(cue.at)));
            false
          } else {
            true
          }
        });
      }
    }
    if let Some(id) = &self.model.source {
      ids.push(id.clone());
    }
    self.preview.thumbnails(
      &self.model,
      ids,
      samples,
      |tile| self.inspector_thumbnails.needs_artwork(tile),
      invalid,
    );
  }
  fn update_live_waveforms(&mut self, sequence: bool, source: bool) {
    let m = &self.model;
    if sequence {
      self.waveform = Waveform::request(
        self.root.clone(),
        &m.project,
        m.sequence.clone().map(Subject::Sequence),
      );
    }
    if source {
      self.source_wave = Waveform::request(
        self.root.clone(),
        &m.project,
        m.source.clone().map(Subject::Source),
      );
    }
  }
  fn update_waveforms(&mut self, sequence: bool, source: bool) {
    self.update_live_waveforms(sequence, source);
    if source || (sequence && self.model.source.is_none()) {
      self.update_reference_wave();
    }
  }

  pub(crate) fn folder_label(&self, id: &review_core::Id) -> String {
    self
      .root
      .folder_label(id)
      .unwrap_or_else(|| id.as_str())
      .to_owned()
  }

  /// Always rebuild a camera comparison from the working graph.
  fn open_camera_pair(&mut self, source: model::ReferenceSource) {
    self.alternatives.cancel();
    self.versions.reset_pair();
    self.model.alignment = model::Alignment::Placement;
    self.model.alignment_pinned = false;
    self.model.reference = Some(model::Reference {
      source,
      project: self.model.project.clone(),
    });
    self.comparison_changed();
  }

  fn comparison_changed(&mut self) {
    self.drag = None;
    self.folders.follow_comparison(&self.model);
    let auditioning_a = self.audition == model::Audition::A;
    let restored = self.model.constrain_comparison().unwrap_or_else(|e| {
      self.document_error = Some(format!("Could not restore the overlay tracks · {e:#}"));
      true
    });
    self.model.follow_playhead();
    self.layout.view = self.model.viewport;
    if restored {
      self.audition = model::Audition::B;
      self.update_waveforms(true, true);
    } else {
      self.update_reference_wave();
    }
    let changed_mix = self.sync_sounds();
    if self.transport.playing()
      && (changed_mix
        || restored
        || auditioning_a
        || self.transport.end != self.model.playback_end())
    {
      self.play();
    }
    self.pending_steps = 0;
    self
      .preview
      .request(&self.model, FrameChange::Replace, self.transport.playing());
    self.thumbnails(None);
  }

  fn close_match(&mut self) {
    if self.model.candidate().is_some() {
      self.model.reference = None;
      self.comparison_changed();
    }
  }

  fn changed_locations(&mut self, next: review_agent::Folders) {
    self.folders.settings_error = None;
    let previous = &self.folders.locations;
    if &next == previous {
      return;
    }
    let changed = |p: &review_core::Project| {
      p.entries()
        .filter_map(|(id, entry)| {
          let review_core::Object::Media(media) = &entry.object else {
            return None;
          };
          let folder = media.folder.as_ref()?;
          (previous.directory(folder) != next.directory(folder)).then(|| id.clone())
        })
        .collect::<Vec<_>>()
    };
    let sources = changed(&self.model.project);
    let reference_changed = self
      .model
      .reference
      .as_ref()
      .is_some_and(|r| !changed(&r.project).is_empty());
    self.files.folders_changed(previous, &next);
    self.root = next.bind(self.root.clone());
    self.library.refresh(&self.model.project, &self.root, false);
    self.transport.root = self.root.clone();
    self.preview.update_root(self.root.clone());
    self.folders.locations = next;
    self.folders.refresh(&self.model.project);
    if self.folders.proposal.is_some() || self.folders.forget.is_some() {
      self.folders.reset();
      self.folders.error = Some("Folder settings changed. Check the folder again.".into());
    }
    self.close_match();
    self.refresh_files(sources, reference_changed);
  }

  fn browse_folder(&mut self, browse: crate::folders::Browse) -> Result<()> {
    ensure!(
      !self.files.editing() && self.folders.progress().is_none(),
      "A media operation is in progress"
    );
    ensure!(
      browse
        .folder
        .as_ref()
        .is_none_or(|id| self.folders.locations.directory(id).is_some()),
      "Reconnect this folder first"
    );
    self.close_match();
    self.files.browse(browse.folder, browse.files);
    self.files.show(browse.group);
    self.folders.reset();
    self.folders.open = false;
    Ok(())
  }

  fn poll_folders(&mut self) -> bool {
    use crate::folders::Change;
    let Some(result) = self.folders.poll() else {
      return false;
    };
    let return_to_files = self.show_library && self.files.open && self.folders.open;
    let result = result.and_then(|change| {
      let browse = match change {
        Change::Confirm(proposal) => {
          ensure!(
            proposal.check.generation == self.folders.locations.generation
              && proposal.check.token == self.model.status.token
              && self.folders.matches_proposal(&proposal),
            "The project or folder settings changed. Check the folder again."
          );
          if return_to_files {
            self.folders.reset();
            self.folders.proposal = Some(proposal);
          }
          None
        }
        Change::Browse(browse) => Some(browse),
        Change::Saved {
          prior,
          locations,
          browse,
        } => {
          ensure!(
            prior == self.folders.locations.generation
              || locations.generation == self.folders.locations.generation,
            "The folder changed again. Review its current location."
          );
          if locations.generation == prior {
            // Reattaching the same disk can restore a failed sample
            // without changing its mapping. The working browser scans
            // on entry, but no scan covers files exclusive to A.
            self.refresh_files(vec![], self.model.reference.is_some());
          } else {
            self.changed_locations(locations);
          }
          browse
        }
      };
      if return_to_files && let Some(browse) = browse {
        self.browse_folder(browse)?;
      }
      Ok(())
    });
    if let Err(e) = result {
      self.folders.error = Some(e.to_string());
    }
    true
  }

  fn refresh_files(&mut self, mut changed: Vec<review_core::Id>, reference_changed: bool) {
    // A source can return to its existing path without changing the graph.
    // Retire failed pictures and waveforms when the folder is checked again.
    changed.extend(
      self
        .preview
        .thumbs
        .iter()
        .filter(|(_, value)| value.is_err())
        .map(|(id, _)| id.clone()),
    );
    let affected = self.model.project.affected_by(changed);
    if reference_changed {
      self.preview.invalidate_reference();
    }
    let m = &self.model;
    let failed = [true, false]
      .iter()
      .any(|&a| self.preview.image(a).is_some_and(|i| i.is_err()));
    if failed || reference_changed || m.subject().is_some_and(|s| affected.contains(s.id())) {
      self.pending_steps = 0;
      self
        .preview
        .request(m, FrameChange::Replace, self.transport.playing());
    }
    let sequence = self.waveform.error.is_some()
      || m
        .sequence
        .as_ref()
        .and_then(|id| m.project.sequence(id).ok())
        .is_some_and(|seq| {
          seq
            .audio
            .iter()
            .any(|track| affected.contains(&track.source))
        });
    let source = (reference_changed && m.audio_pair())
      || self.source_wave.error.is_some()
      || self.reference_wave.error.is_some()
      || m.source.as_ref().is_some_and(|id| {
        affected.contains(id) && m.project.source_sound(id).ok().flatten().is_some()
      });
    let audible = match m.source.as_ref() {
      _ if self.audition == model::Audition::A => {
        reference_changed || self.reference_wave.error.is_some()
      }
      Some(id) => source && m.project.source_sound(id).ok().flatten().is_some(),
      None => sequence,
    };
    if !affected.is_empty() || reference_changed {
      self.thumbnails(Some(&affected));
    }
    self.update_waveforms(sequence, source);
    if audible || self.transport.warning.is_some() {
      self.transport.warning = None;
      if self.transport.playing() {
        self.play();
      }
    }
  }

  fn update_reference_wave(&mut self) {
    let m = &self.model;
    self.reference_wave = match &m.reference {
      Some(a) if m.audio_pair() => Waveform::request(self.root.clone(), &a.project, m.subject()),
      _ => {
        self.audition = model::Audition::B;
        Waveform::default()
      }
    };
  }

  pub fn play(&mut self) {
    let solo = self.solo_sound().cloned();
    let m = &self.model;
    if m.duration() == Time::ZERO {
      self.transport.stop();
      return;
    }
    if let Some(subject) = m.subject() {
      let project = match (&m.reference, self.audition) {
        (Some(earlier), model::Audition::A) if m.audio_pair() => &earlier.project,
        _ => &m.project,
      };
      self.transport.play(
        project.clone(),
        subject,
        m.current(),
        m.playback_end(),
        solo,
      );
    }
  }

  fn step(&mut self, forward: bool) -> bool {
    let old = self.model.current();
    if let Some(times) = self.preview.source_times(&self.model) {
      let at = if forward {
        times
          .next
          .filter(|t| *t < self.model.duration())
          .unwrap_or(old)
      } else {
        times.previous.unwrap_or_default()
      };
      self.model.seek(at);
    } else {
      self.model.step_by(forward);
    }
    old != self.model.current()
  }

  fn tick(&mut self, window: &Window) -> bool {
    let mut changed = self.sync_scopes();
    if changed {
      self
        .preview
        .request(&self.model, FrameChange::Replace, self.transport.playing());
    }
    if let Some(result) = self.alternatives.poll() {
      if let crate::alternatives::Update::Compare(reference) = result {
        self.versions.reset_pair();
        self.model.reference = Some(reference);
        self.model.choose_alignment();
        self.comparison_changed();
      }
      changed = true;
    }
    for update in self.watcher.arrivals.try_iter().collect::<Vec<_>>() {
      match update {
        model::Arrival::Locations(Ok(next)) => self.changed_locations(next),
        model::Arrival::Locations(Err(e)) => {
          self.folders.settings_error = Some(format!("Cannot load folder settings · {e}"))
        }
        model::Arrival::History { info, working } => {
          if let Some(state) = working {
            self.incoming(Ok(*state));
          }
          let matched = info.filter(|h| {
            h.project == self.model.status.project
              && h.revisions.iter().any(|r| r.id == self.model.status.base)
          });
          if matched != self.model.info && self.history_open() && self.show_inspector {
            self.alternatives.scan();
          }
          if let Some(info) = &matched
            && self
              .model
              .info
              .as_ref()
              .is_none_or(|previous| previous.deliveries != info.deliveries)
          {
            self.versions.movie.sync(info);
          }
          self.model.info = matched;
        }
        model::Arrival::Working(update) => self.incoming(update),
      }
      changed = true;
    }
    changed |= self.poll_versions();
    changed |= self.library.poll(&self.model);
    changed |= self.poll_comments();
    changed |= self.folders.follow_comparison(&self.model);
    changed |= self.poll_folders();
    changed |= self.poll_proxies();
    if let Some(update) = self.files.poll(
      &self.model.project,
      self.model.status.generation,
      &self.root,
    ) {
      if let crate::media_files::Update::Checked(sources) = update {
        self.preview.file_tiles(None, std::iter::empty(), true);
        self.refresh_files(sources, false);
      }
      changed = true;
    }
    // Receive both sides before making a playback decision on this tick.
    changed |= self.preview.poll(&self.model, self.transport.playing());
    changed |= self.poll_grade_drag(window);
    let was_buffering = (self.transport.buffering, self.transport.video_buffering);
    if let Some(at) = self.transport.position(
      self.model.current(),
      self.preview.time_ready(&self.model),
      self.preview.current_slot(),
      !self.transport.preparing() || self.preview.first_motion_ready(),
    ) {
      let end = self.model.playback_end();
      let old = self.model.current();
      if at >= end {
        if self.transport.looping || self.model.shot_loop().is_some() {
          self.model.seek(self.model.playback_start());
          self.play();
        } else {
          self.transport.stop();
          self.model.seek(end);
        }
        changed = true;
        self
          .preview
          .request(&self.model, FrameChange::Continue, self.transport.playing());
      } else {
        let next = self.model.frame_start(at);
        if next > old {
          self.model.seek(next);
          self
            .preview
            .request(&self.model, FrameChange::Continue, self.transport.playing());
          changed = true;
        }
      }
    }
    changed |= was_buffering != (self.transport.buffering, self.transport.video_buffering);
    let mut layout = crate::timeline::Layout::from_window(window);
    if self.transport.playing() {
      self.model.follow_playhead();
    }
    layout.view = self.model.viewport;
    let restore = !self.cinema && std::mem::take(&mut self.resume_tiles);
    if layout != self.layout
      || restore
      || self.inspector_thumbnails.changed()
      || (!self.cinema
        && (self.overlay_thumbnails.changed()
          || (self.show_library
            && !self.files.open
            && self.library.page == BrowserPage::Collections
            && self.library.needs_thumbnails(self.model.scope))))
    {
      self.layout = layout;
      self.thumbnails(None);
      changed = true;
    }
    self.preview.file_tiles(
      self.files.folder_id.as_ref(),
      self
        .files
        .visible_files(self.library_visible() && !self.folders.open),
      false,
    );
    if let Some(timing) = self.preview.source_times(&self.model) {
      self.model.cadence = timing.cadence;
    }
    if self.pending_steps != 0 && self.preview.ready(&self.model) {
      let direction = self.pending_steps.signum();
      self.pending_steps -= direction;
      if self.step(direction > 0) {
        self.preview.request(&self.model, FrameChange::Seek, false);
      } else {
        self.pending_steps = 0;
      }
      changed = true;
    }
    changed |= self
      .trails
      .poll(&self.model, &mut self.preview, self.transport.playing());
    changed |= self.framing.poll(&self.model);
    changed |= self.crossings.poll(&self.model);
    changed |= self.model.poll_lens_curves();
    changed |= self.waveform.poll();
    changed |= self.source_wave.poll();
    changed |= self.reference_wave.poll();
    changed
  }

  /// Resolve the link from the picture the reviewer can see. A pending
  /// seek may already have moved the requested clock to a different shot.
  pub(crate) fn compare_input(&self) -> Option<(&review_core::Id, Time)> {
    let m = &self.model;
    m.source.as_ref()?;
    let shown = self.preview.shown_time(m, false)?;
    match self.preview.shown_gap(m, true)? {
      crate::model::Gap::NoSource | crate::model::Gap::End => m.shared_input(shown),
      _ => None,
    }
  }

  /// A missing stage may still be comparable through the parent shot.
  /// A direct shared input is the shorter route when both are available.
  pub(crate) fn compare_shot_return(&self) -> Option<crate::model::ShotReturn<'_>> {
    let m = &self.model;
    m.source.as_ref()?;
    let shown = self.preview.shown_time(m, false)?;
    if self.preview.shown_gap(m, true) != Some(crate::model::Gap::NoSource)
      || m.shared_input(shown).is_some()
    {
      return None;
    }
    m.shared_shot_return()
  }

  /// Use the failed sample on its own side. Looking up a selected source
  /// in B can suggest the wrong card after a replacement in the edit.
  pub(crate) fn missing_original(&self, reference: bool) -> Option<&review_media::MissingOriginal> {
    let m = &self.model;
    if (reference && m.reference.is_none()) || self.preview.shown_gap(m, reference).is_some() {
      return None;
    }
    if m.plot_source().is_some() {
      if reference {
        m.plot_error()
          .is_none()
          .then_some(self.reference_wave.missing.as_ref())
          .flatten()
      } else {
        self.source_wave.missing.as_ref()
      }
    } else {
      self
        .preview
        .image(reference)?
        .as_ref()
        .err()?
        .missing
        .as_ref()
    }
  }

  pub(crate) fn showing_frame_inputs(&self) -> bool {
    self.library_visible() && !self.files.open && self.library.page.inputs()
  }

  pub(crate) fn showing_order(&self) -> Option<ShotSide> {
    if self.library_visible()
      && !self.files.open
      && let BrowserPage::Order(side) = self.library.page
    {
      return Some(side);
    }
    None
  }

  pub(crate) fn order_guide(
    &self,
    sequence: &review_core::Id,
    placement: &review_core::Id,
  ) -> Option<framing::Outside<'_>> {
    if self.model.source.is_some() || self.model.sequence.as_ref() != Some(sequence) {
      return None;
    }
    self.framing.report(&self.model)?.worst(placement)
  }

  fn seek_guide_peak(&mut self, at: Time, placement: Option<review_core::Id>) -> Result<()> {
    self.transport.stop();
    self.model.seek(at);
    if let Some(placement) = placement
      && self.model.overlap().is_some()
    {
      self.model.inspect_side(placement)?;
    }
    self.reveal_camera_comparison();
    Ok(())
  }

  fn order_status(&self) -> Option<Value> {
    let list = ShotList::open(&self.model, self.showing_order()?)?;
    let order = &self.library.order;
    let selected = list.rows(order.feature);
    let visible = if order.choosing {
      0..0
    } else {
      order.visible.clone()
    };
    let rows: Vec<_> = visible
      .filter_map(|row| selected.index(row))
      .filter_map(|i| list.card(i))
      .map(|card| {
        let mut row = json!(card);
        if list.side == ShotSide::B
          && let Some(outside) = self.order_guide(list.sequence, card.placement)
        {
          row["outside"] = json!(outside);
        }
        row
      })
      .collect();
    Some(json!({
      "side":list.side, "sequence":list.sequence, "count":list.cuts.len(),
      "following":!order.manual,
      "feature":order.feature,"choosing":order.choosing,
      "matches":selected.len(),"counts":list.overview.counts(),
      "active_matches":list.active.map(|i|selected.row(i).is_some()),
      "active":list.active.and_then(|i|list.cuts.get(i)).map(|c|&c.placement),
      "rows":rows
    }))
  }

  fn show_browser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if self.find.is_some() {
      self.finish_find(false, window, cx);
    }
    if self.files.open {
      self.close_match();
      self.files.set_open(false);
      self.folders.open = false;
    }
    self.show_library = true;
  }

  fn frame_input_status(&self) -> Option<serde_json::Value> {
    if !self.showing_frame_inputs() {
      return None;
    }
    let p = &self.preview;
    let m = &self.model;
    let rows = p.frame_inputs(m);
    let at = p.monitor_slot(m);
    let outline = self
      .library
      .frame_tree
      .outline(m, p.inspected_cut(m), &rows);
    let layers = (0..rows.len())
      .filter_map(|index| self.frame_layer(&rows, index))
      .collect::<Vec<_>>();
    let changes=self.frame_changes().map(|pair|{
      outline.items.iter().filter_map(|item|{
        let (level,field)=pair.link(&rows,item.row)?;
        Some(json!({"row":item.row,"level":level,"at":field.at,"label":field.label,"components":field.components}))
      }).collect::<Vec<_>>()
    });
    Some(json!({
      "at":at,
      "held":at!=m.current(),
      "back":m.back_target().map(|(id,at)|json!({"id":id,"at":at})),
      "offset":self.library.frame_scroll.offset(),
      "rows":rows.as_ref(),
      "outline":outline,"changes":changes,"layers":layers,
    }))
  }
  pub fn status(&self, window: &Window) -> Value {
    let m = &self.model;
    let t = &self.transport;
    let p = &self.preview;
    let cut = m.cut();
    let transition = m.timeline_overlap().filter(|_|m.source.is_none()).map(|pair|{
      let samples_ready = [pair.outgoing, pair.incoming].iter().all(|cut| {
        m.at.sample_since(cut.span.start).is_ok_and(|at| {
          let tile=Tile {reference:m.reference_only(), ..Tile::live(cut.shot.clone(),Some(at))};
          matches!(p.tile(&tile),Some(Ok(_)))
        })
      });
      json!({
        "from":pair.outgoing.placement,"to":pair.incoming.placement,
        "outgoing":pair.outgoing.shot,"incoming":pair.incoming.shot,
        "outgoing_at":m.at.sample_since(pair.outgoing.span.start).ok(),"incoming_at":m.at.sample_since(pair.incoming.span.start).ok(),
        "duration":pair.transition.duration,"progress":pair.progress,"blend":pair.transition.blend,
        "inspecting":m.timeline_cut().map(|cut|&cut.placement),"samples_ready":samples_ready
      })
    });
    let plot = m.plot_source().is_some();
    let a_gap = m.gap(true);
    let b_gap = m.gap(false);
    let reference = m.position(true).and_then(Result::ok);
    let comparison_error = if a_gap.is_some() {
      None
    } else if plot {
      m.plot_error().or(self.reference_wave.error.as_deref())
    } else {
      p.image(true)
        .and_then(|i| i.as_ref().err())
        .map(|e| e.message.as_str())
    };
    let error = p
      .image(false)
      .filter(|_| b_gap.is_none())
      .and_then(|i| i.as_ref().err())
      .map(|e| &e.message)
      .or(p.error.as_ref());
    let filming = |a| {
      p.shown_filming(m, a)
        .map(|(shot, at)| json!({"shot":shot,"at":at}))
    };
    let mut status = json!({
      "shown_filming":{"a":filming(true),"b":filming(false)},
      "version":crate::VERSION, "build":crate::BUILD,"process_id":std::process::id(),
      "update_supported":self.update_instance.is_some() && self.workspace.is_some(),
      "update_instance":self.update_instance,
      "working_id":m.status.id, "project_id":m.status.project, "opening":self.opening,
      "occurrences":m.occurrences.as_ref().ok().map(|v|v.len()),
      "source_shots":m.source_shots,
      "base_label":m.revision_name(m.status.base), "history_connected":m.info.is_some(),
      "revision_count":m.info.as_ref().map(|i|i.revisions.len()),
      "revision_numbers":{
        "reference":m.reference.as_ref().and_then(|r|r.source.revision_number(m)),
        "working_base":m.revision_number(m.status.base),
      },
      "delivery_count":m.info.as_ref().map(|i|i.deliveries.len()),
      "discussion": self.comments.status(m,self.reading_comments()),
      "movie_match":self.versions.movie.status(),
      "exports_panel":self.history_open() && self.versions.exports_open && m.reference.is_none(),
      "checkpoint_count":m.info.as_ref().map(|i|i.checkpoints.len()),
      "branch_count":m.info.as_ref().map(|i|i.branches.len()),
      "token":m.status.token,"generation":m.status.generation,"base":m.status.base,"dirty":m.status.dirty,
      "offscreen":self.offscreen,"active":window.is_window_active(),"visible":window.is_visible(),
      "width":f32::from(window.viewport_size().width),"height":f32::from(window.viewport_size().height),
      "input_timing":m.inspected_timing(),"speed_rows":m.speed_track.rows.len(),
      "inspected_picture":p.inspection_status(m),
      "transition":transition,"sequence":m.sequence,"placement":cut.map(|c|&c.placement),"shot":cut.map(|c|&c.shot),
      "scene_lanes":m.scene_lanes.as_ref().map(|lanes|json!({
        "scene":lanes.tracks.scene,"branch":lanes.tracks.branch,"selection_outside":lanes.selection_outside(m),"routes":lanes.tracks.routes.len(),
        "layers":lanes.tracks.layers.len(),"rows":lanes.rows.len(),
        "selected_row":self.selected_lane(),"selection_in_view":self.following_lane(),
        "visible":!self.mixing() && m.source.is_none()
      })),
      "at":m.current(),"sequence_at":m.at,"duration":m.duration(),"mode":(!plot).then(|| m.view_mode()),"view_modes":m.viewpoints().modes(),"sequence_mode":m.mode,"scope":m.scope,"source":m.source,"source_path":m.source_path(),
      "performance":m.performance(),
      "shown_performance_at":m.sample_performance(p.shown_project(m),p.monitor_slot(m)).map(|s|s.local()),
      "source_context":self.source_context(),
      "local":cut.and_then(|c|m.at.sample_since(c.span.start).ok()),"compare":m.reference.as_ref().and_then(|r|r.revision()),
      "reference":m.reference.as_ref().map(|r|&r.source),
      "reference_only":m.reference_only(),
      "shown_compare_input":self.compare_input().map(|(id,at)|json!({"id":id,"at":at})),
      "shown_shot_return":self.compare_shot_return(),
      "alignment":m.reference.as_ref().filter(|_|m.source.is_none()).map(|_|m.alignment),
      "a_at":m.monitor_time(true),"a_placement":reference.as_ref().map(|p|&p.cut.placement),
      "a_shot":reference.as_ref().map(|p|&p.cut.shot),"a_local":reference.as_ref().map(|p|p.local),
      "a_duration":m.monitor_duration(true),"b_duration":m.monitor_duration(false),"a_gap":a_gap,"b_gap":b_gap,
      "changes":self.versions.status(m),
      "alternatives":self.alternatives.files,"alternatives_pending":self.alternatives.busy(),
      "alternatives_error":self.alternatives.error,
      "motion_trails":self.trails.status(m,p),
      "frame_layer":m.frame_layer && m.selected_part().is_some() && m.observing(),
      "layer_pick_pending":self.pending_layer_pick.is_some(),"layer_browser":m.part_status(),"expanded_layer":m.expanded_layer,"hidden":m.visibility.hidden,"bypassed_grades":m.visibility.bypassed,"disabled_lights":m.visibility.unlit,"hidden_branches":m.visibility.hidden_branches,
      "solo":m.visibility.solo.as_ref().map(|s|s.key()),
      "solo_scope":m.visibility.solo.as_ref().map(|s|s.scope()),
      "solo_frame":{"a":p.solo_frame(true),"b":p.solo_frame(false)},
    });
    let input = m.timeline_timing();
    let framing = json!({
      "timeline_speed":input.as_ref().map(|i|i.timing.speed),
      "timeline_holding":input.is_some_and(|i|i.timing.holding),
      "speed_scale_max":(!m.speed_track.rows.is_empty()).then_some(m.speed_track.peak),
      "camera_keys":m.camera_track.zoom.count,
      "camera_zoom":m.camera_zoom(),
      "camera_zoom_range":m.camera_track.zoom.range,
      "lens_curves":m.lens_status(),
      "marked_focus":self.trails.marked_focus(m,p),
      "suggested_shots":m.suggested_shots(),
      "shown_zoom":{"a":p.shown_zoom(true),"b":p.shown_zoom(false)},
      "shown_optics":{"a":p.shown_optics(true),"b":p.shown_optics(false)},
      "shown_motion_point":{"a":p.shown_motion_point(m,true),"b":p.shown_motion_point(m,false)},
      "point_follow":p.point_follow(m),
      "point_sampling":{"a":p.point_sampling(m,true),"b":p.point_sampling(m,false)},
      "shown_transition":{"a":p.shown_transition(true),"b":p.shown_transition(false)},
      "shown_shot_cameras":p.shown_cameras(),
      "can_compare_shot_original":m.can_compare_shot_original(),
      "shown_original":p.shown_original(),
      "panorama_override":m.look,"shown_panorama":p.shown_panorama(m),
      "panorama_inspecting":p.shown_inspection(m).is_some(),
      "can_compare_panorama":p.can_compare_panorama(m),
      "panorama_reference":m.panorama_pair().then(|| p.shown_optics(true)),
      "panorama_targets":p.shown_targets(m),
      "people_menu":self.people_menu.is_some() && self.people_menu==self.people_at_frame(),
      "panorama_framing":p.shown_panorama_framing(m),
      "shown_guide":p.guide_status(m),
      "framing_review":self.framing.status(m),
      "panorama_crossings":self.crossings.status(m),
      "guides":m.visible_guides(),"observing":m.observing(),"observer":crate::preview::ViewAngle::from(m.pose()),"shown_observer":p.shown_observer(),
      "shown_stack_slots":{"a":p.stack_slots(true),"b":p.stack_slots(false)},
      "shown_layer_depth":{"a":p.layer_depth(m,true),"b":p.layer_depth(m,false)},
      "suggested_frame":m.source.as_ref().and_then(|id|m.project.camera_suggestion_at(id,m.current(),None).ok()),
    });
    let playback = json!({
      "proxy":self.proxies.status(m), "a_inputs":p.inputs(true), "b_inputs":p.inputs(false),
      "trace":p.trace_status(),"preview_quality":p.quality,
      "monitor_zoom":self.image_zoom,"display_scale":window.scale_factor(),
      "preview_edge":p.quality.limit(m.reference.is_some()),
      "monitor_size":p.monitor_size(false),"reference_size":p.monitor_size(true),
      "quality_menu":self.quality_menu && self.can_choose_quality(),
      "frame_member":p.shown_member(m,false),"reference_member":p.shown_member(m,true),
      "sample_at":p.source_times(m).map(|s|s.current),"pending_steps":self.pending_steps,
      "held_token":p.held_token(),
      "ready":p.ready(m) && self.pending_steps==0 && !self.versions.busy() && !self.grade_drag().is_some_and(color::GradeDrag::pending),"shown_at":p.at(),"shown_a_at":p.shown_time(m,true),"shown_b_at":p.shown_time(m,false),"latency_ms":p.latency_ms(),"presented":p.presented,"prefetched":p.hits,"buffered":p.buffered(),"pending":p.pending,
      "tiles":p.thumbs.len(),"strip":p.strip.len(),"reference_strip":p.strip.keys().filter(|t|t.reference).count(),"zoom":self.model.viewport.zoom,"timeline_start":self.model.viewport.start,"waveform":self.waveform.data.len(),"waveform_pending":self.waveform.pending()||self.source_wave.pending()||self.reference_wave.pending(),
      "source_waveform":self.source_wave.data.len(),"reference_waveform":self.reference_wave.data.len(),
      "audition":m.audio_pair().then_some(self.audition),
      "looping":t.looping && m.shot_loop().is_none(),
      "shot_loop":m.shot_loop().map(|c|json!({"sequence":m.sequence,"placement":c.placement,"shot":c.shot,"span":c.span})),
      "playing":t.playing(),"clock_generation":t.generation(),"audio_clock":t.uses_audio(),"audio_queued":t.queued,
      "preparing_playback":t.preparing(),
      "video_buffering":t.video_buffering,"video_rebuffers":t.video_rebuffers,
      "audio_buffering":t.buffering,"audio_rebuffers":t.rebuffers,"muted":t.muted,"audio_peak":t.peak,
      "table_space":m.source.as_ref().filter(|id|m.is_table(id)).map(|_|m.table_space),
      "clip_view":m.suggestion().map(|_|m.clip_view),
      "color_warnings":p.warnings,
      "color_scopes":{"enabled":p.scopes,"a":self.scope_status(true),"b":self.scope_status(false)},
      "color_panel":!self.cinema&&self.coloring(),"expanded_grade":self.expanded_grade.as_ref().map(|g|(&g.owner,&g.pass)),
      "color_adjustment":self.grade_drag().map(|drag|json!({"control":drag.name,"value":drag.value})),
      "grade_page":self.grade_page,"grade_uses":self.shown_grades(),
      "mixer":self.mix_status(),"audio_warning":t.warning,"error":error.or(self.document_error.as_ref()).or(self.error.as_ref()),
      "comparison_error":comparison_error,"sides":if m.reference.is_some() && (plot || p.at().is_some() || a_gap.is_some()){2}else{1},
    });
    let browsing = json!({
      "library_size":self.library.group(m.scope).ids.len(),
      "shot_order":self.order_status(),
      "frame_inputs":self.frame_input_status(),
      "library_query":self.library.query,
      "library_filter":self.library.group(m.scope).selection,
      "library_drawer":self.library.group(m.scope).drawer,
      "library_counting":self.library.group(m.scope).loading,
      "library_problem":self.library.group(m.scope).error,
      "library_first":self.library.group(m.scope).ids.get(self.library.group(m.scope).visible.start),
      "find_open":self.find.is_some(),
      "media_files":self.files.status(), "folder_panel":self.folders.status(),
      "offline_folder":{"a":self.missing_original(true).map(|m|&m.folder),"b":self.missing_original(false).map(|m|&m.folder)},
      "file_tiles":p.files.samples.len(), "file_tiles_pending":p.files.pending,
      "file_tile_errors":p.files.samples.values().filter(|v|v.is_err()).count(),
      "file_start":self.files.visible.start, "file_end":self.files.visible.end,
      "library_start":self.library.group(m.scope).visible.start,
      "library_offset":self.library.group(m.scope).scroll_top(),
      "sequences":self.library.sequences,
      "library_totals":model::Scope::ALL.into_iter().map(|scope|
        (scope,self.library.group(scope).total)
      ).collect::<std::collections::BTreeMap<_,_>>(),
      "library_counts":model::Scope::ALL.into_iter().map(|scope|{
        let g=self.library.group(scope);
        (scope,(!g.loading && g.error.is_none()).then_some(g.ids.len()))
      }).collect::<std::collections::BTreeMap<_,_>>(),
      "library_end":self.library.group(m.scope).visible.end,
      "cinema":self.cinema,"library":self.library_visible(),"inspector":self.inspector_visible(),"history_panel":!self.cinema && self.history_open(),
    });
    for section in [framing, playback, browsing] {
      if let Value::Object(fields) = section {
        status.as_object_mut().unwrap().extend(fields);
      }
    }
    #[cfg(feature = "visual-tests")]
    if self.offscreen {
      status["monitor_bounds"] = json!(self.monitor_bounds.each_ref().map(|bounds| bounds.get()));
      status["inspector_rows"] = self.inspector_thumbnails.status(p);
      status["curve_reading"] = json!(self.curve_reading());
      status["overlay_rows"] = self.overlay_thumbnails.status(p);
      if m.scene_lanes.is_some() && !self.mixing() && m.source.is_none() {
        status["scene_lanes"]["thumbnails"] = status["overlay_rows"].take();
      } else {
        status["overlay_rows"]["total"] = json!(m.overlay_rows.len());
      }
      status["tile_ids"] = json!(p.thumbs.keys().collect::<Vec<_>>());
    }
    status
  }

  fn selected_lane(&self) -> Option<usize> {
    self.model.scene_lanes.as_ref()?.selected_row(&self.model)
  }

  /// Read the last actual list viewport, independent of overscan used
  /// for thumbnails. Explicit scrolling takes precedence over selection.
  fn following_lane(&self) -> bool {
    let Some(lanes) = self.model.scene_lanes.as_ref().filter(|_| !self.mixing()) else {
      return false;
    };
    let Some(row) = lanes.selected_row(&self.model) else {
      return false;
    };
    let state = self.scene_scroll.0.borrow();
    if let Some(request) = state.deferred_scroll_to_item {
      return request.item_index == row;
    }
    let Some(size) = state.last_item_size else {
      return false;
    };
    // GPUI reports the viewport in item and the complete list in contents.
    let height = size.contents.height / lanes.rows.len() as f32;
    let y = state.base_handle.offset().y + height * (row as f32 + 0.5);
    y >= gpui::px(0.) && y < size.item.height
  }

  /// Reveal both directions of a selection without changing the preview mask.
  fn reveal_layer_inspector(&mut self) {
    self.panel = Panel::Picture;
    self.show_inspector = true;
    self.requested_detail_scroll().reveal();
    self.reveal_selected_lane();
  }

  fn reveal_selected_lane(&self) {
    if let Some(index) = self.selected_lane() {
      self
        .scene_scroll
        .scroll_to_item(index, gpui::ScrollStrategy::Nearest);
    }
  }

  pub fn apply(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
    self.apply_from(Origin::Requested, action, window, cx)
  }

  pub(crate) fn apply_displayed(
    &mut self,
    action: Action,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if self.preview.held_token().is_none() {
      self.apply_from(Origin::Displayed, action, window, cx)
    }
  }

  fn apply_from(
    &mut self,
    origin: Origin,
    action: Action,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if let Err(e) = self.dispatch(origin, action, window, cx) {
      self.error = Some(format!("{e:#}"));
      cx.notify();
    }
  }

  /// Follow a visible sample and preserve its side of a dissolve for Back.
  fn park_picture(&mut self) -> Result<bool> {
    let at = self.preview.monitor_slot(&self.model);
    let placement = self
      .preview
      .inspected_cut(&self.model)
      .map(|c| c.placement.clone());
    let reposition = self.transport.playing()
      || at != self.model.current()
      || matches!(self.drag, Some(crate::ui::Drag::Scrub { .. }));
    self.transport.stop();
    self.cancel_scrub();
    self.pending_steps = 0;
    if reposition {
      self.model.seek(at);
    }
    if let Some(placement) = placement
      && self.model.timeline_overlap().is_some()
      && self
        .model
        .timeline_cut()
        .is_none_or(|cut| cut.placement != placement)
    {
      self.model.inspect_side(placement)?;
      return Ok(true);
    }
    Ok(reposition)
  }

  fn handle(
    &mut self,
    action: Action,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<Option<control::Reply>> {
    self.dispatch(Origin::Requested, action, window, cx)
  }

  /// Ordinary navigation returns no payload. Only a socket caller needs
  /// the full current status, which can include a large inspector tree.
  fn dispatch(
    &mut self,
    origin: Origin,
    action: Action,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Result<Option<control::Reply>> {
    use Action::*;
    let payload = |data| Some(control::Reply::Data(data));
    if matches!(
      action,
      Seek { .. }
        | Step { .. }
        | Play {}
        | Mode { .. }
        | SelectShot { .. }
        | SelectSequence { .. }
        | SelectSource { .. }
        | InspectTransition { .. }
        | ColorPanel { .. }
        | PreviewGrade { .. }
        | CompareGrade { .. }
        | ResetPreview {}
    ) && self.cancel_grade_drag()
    {
      cx.notify();
    }
    if matches!(
      action,
      LayerDetails { .. }
        | MotionPoint { .. }
        | ClearMotionPoint {}
        | MotionTrails { .. }
        | Guides { .. }
        | ResetPreview {}
        | InspectTransition { .. }
        | Orbit { .. }
        | LookAround { .. }
        | SpreadLayers { .. }
        | Seek { .. }
        | StepFocus { .. }
        | VisitFocus { .. }
        | Mode { .. }
        | FrameLayer { .. }
    ) {
      self.pending_layer_pick = None;
    }
    let mut reframe = false;
    let mut reposition = false;
    let mut sources = false;
    let mut sequence = false;
    let mut thumbs = false;
    let browsing_timeline = matches!(action, Timeline { .. } | FitShot {});
    let scrubbing = matches!(
      action,
      Seek {
        scrubbing: true,
        ..
      }
    );
    let linked_input = matches!(
      action,
      InspectFrameInput { .. }
        | InspectFrameLayer { .. }
        | InspectInput { .. }
        | InspectPerformance { .. }
    );
    let inspecting_side = matches!(action, InspectTransition { .. });
    // Only an explicit selection can ask to reveal a frame input.
    // Playback, a return link and a saved session keep the reader's place.
    let reveal_input = matches!(
      action,
      FrameInputs { open: true }
        | InspectFrameLayer { .. }
        | LayerDetails { layer: Some(_), .. }
        | MotionPoint { .. }
        | SelectSource { layer: Some(_), .. }
        | Visit { layer: Some(_), .. }
        | VisitPoint { .. }
        | InspectTransition { .. }
    );
    let returning = self.model.source.is_some()
      && (matches!(action, SourceBack {} | SelectSource { id: None, .. })
        || matches!(&action,SelectSequence{id} if self.model.sequence.as_ref()==Some(id)));
    let time_only = origin == Origin::Displayed
      || matches!(
        action,
        Seek {
          scrubbing: false,
          ..
        } | Step { .. }
          | InspectFrameLayer { .. }
          | StepFocus { .. }
          | VisitFocus { .. }
          | SelectShot { .. }
          | StepFramingRange { .. }
          | VisitFramingPeak { .. }
      );
    let prior_overlap = self.model.inspect_outgoing.clone();
    let prior_mode = self.model.view_mode();
    let prior_subject = self.model.subject();
    let prior_pair = self.model.audio_pair();
    if origin == Origin::Displayed {
      let m = &self.model;
      // A source opens paused at its own input clock. Changing selection
      // within the same playing shot can leave transport running.
      let crossed = m.source.is_none() && self.preview.inspected_cut(m) != m.timeline_cut();
      if matches!(action, InspectInput { .. } | InspectPerformance { .. })
        || crossed
        || !self.transport.playing() && self.preview.monitor_slot(m) != m.current()
      {
        reposition = self.park_picture()?;
      }
    }
    let mut visiting_a = false;
    let needs_panel = matches!(
      action,
      LibraryPanel { open: true }
        | InspectorPanel { open: true }
        | HistoryPanel { open: true }
        | FrameInputs { open: true }
        | ShotOrder { open: true, .. }
        | MediaPanel { open: true }
        | FolderPanel { open: true }
        | CommentsPanel { open: true }
        | ColorPanel { open: true, .. }
        | MixerPanel { open: true, .. }
        | ExportsPanel { open: true }
        | InspectChange { at: Some(_) }
    );
    match action {
      View {} => return Ok(None),
      OpenWorking(request) => {
        let target = request.target;
        self.open_working(request, cx)?;
        return Ok(payload(json!({"opening":true,"target":target})));
      }
      HandoffUpdate {
        process_id,
        build,
        replacement,
        token,
      } => {
        return self
          .handoff(process_id, &build, &replacement, token)
          .map(payload);
      }
      StartImport {
        job,
        token,
        folder_generation,
        full,
        items,
      } => {
        self.files.poll_imports(self.model.status.generation);
        let options = review_agent::MediaWrite {
          actor: review_store::Actor::Agent,
          token,
          folder_generation: folder_generation.or(Some(self.folders.locations.generation)),
          full,
        };
        let report = self.files.start_import(
          self.active_session()?,
          job.unwrap_or_else(uuid::Uuid::new_v4),
          options,
          items,
        )?;
        cx.notify();
        return Ok(payload(json!(report)));
      }
      ImportStatus { job } => return Ok(payload(json!(self.files.import_status(job)?))),
      CancelImport { job } => {
        let response = self.files.stop_import(job)?;
        cx.notify();
        return Ok(payload(response));
      }
      StartProxies { token, ids } => {
        self.prepare_selected(token, ids)?;
      }
      CancelProxies { job } => self.proxies.cancel(job)?,
      UseProxies { enabled } => self.set_proxies(enabled),
      DiscardInterruptedProxies { generation, jobs } => {
        self.discard_interrupted(generation, jobs)?;
      }
      RemoveProxies { generation, ids } => {
        self.clear_selected(generation, ids)?;
      }
      StartTrace { capacity } => return self.preview.start_trace(capacity).map(payload),
      FinishTrace {} => {
        return self
          .preview
          .finish_trace()
          .map(|log| Some(control::Reply::Trace(log)));
      }
      Play {} => {
        self.cancel_scrub();
        self.pending_steps = 0;
        ensure!(
          self.model.duration() > Time::ZERO,
          "no timed input selected"
        );
        if self.model.at_last_picture() {
          self.model.seek(self.model.playback_start());
          reframe = true;
        }
        self.play();
        if !reframe {
          self
            .preview
            .request(&self.model, FrameChange::Continue, true);
        }
      }
      Pause {} => {
        self.cancel_scrub();
        self.transport.stop();
        self
          .preview
          .request(&self.model, FrameChange::Continue, self.transport.playing());
      }
      Step { forward } => {
        self.cancel_scrub();
        self.transport.stop();
        if self.model.source.is_some() && !self.preview.ready(&self.model) {
          self.pending_steps = self
            .pending_steps
            .saturating_add(if forward { 1 } else { -1 });
        } else {
          reposition = self.step(forward);
        }
      }
      Seek { at, .. } => {
        self.model.seek(at);
        reposition = true;
      }
      StepFocus { .. } | VisitFocus { .. } => {
        let guide = self
          .trails
          .marked_focus(&self.model, &self.preview)
          .context("Open the lens curves and mark a visible point in the shot")?;
        let cue = match action {
          StepFocus { forward } => guide.cue(self.model.at, forward),
          VisitFocus { at } => guide.cues.iter().find(|c| c.at == at).copied(),
          _ => unreachable!(),
        }
        .context("Choose a visible focus sample with an open aperture")?;
        let placement = guide.placement.clone();
        self.transport.stop();
        self.model.seek(cue.at);
        if self.model.overlap().is_some() {
          self.model.inspect_side(placement)?;
        }
        reposition = true;
      }
      InspectTransition { placement } => {
        self.model.inspect_side(placement)?;
        reframe = self.model.inspection_changes_picture();
      }
      SelectShot { placement } => {
        self.model.select_shot(&placement)?;
        sources = true;
        reposition = true;
      }
      VisitReference { sequence: id, at } => {
        self.model.visit_reference(id, at)?;
        visiting_a = true;
        sources = true;
        sequence = true;
        reposition = true;
        self.sequence_menu = false;
      }
      Visit {
        sequence: id,
        scene_lanes,
        scene_branch,
        at,
        placement,
        layer,
        grade,
      } => {
        if let Some(target) = &grade {
          self.validate_grade(target)?;
        }
        ensure!(
          self
            .model
            .project
            .duration(&id)?
            .is_some_and(|end| at < end),
          "no picture at the destination"
        );
        // Verify the exact usage before leaving the source. A concurrent
        // edit can change the active scene without removing the shot.
        ensure!(
          scene_lanes.is_some() || scene_branch.is_none(),
          "a branch requires scene lanes"
        );
        let pin = if let Some(scene) = scene_lanes {
          let lanes = crate::timeline::SceneLanes::projected(
            &self.model.project,
            &id,
            &scene,
            scene_branch.as_ref(),
          )?;
          ensure!(
            lanes
              .tracks
              .routes
              .iter()
              .any(|r| r.span.local(at).ok().flatten().is_some()
                && placement.as_ref().is_none_or(|p| p == &r.placement)
                && layer
                  .as_ref()
                  .is_none_or(|l| r.layers.is_empty() || r.layers.first() == Some(l))),
            "the scene is not used at this position"
          );
          Some(lanes)
        } else {
          None
        };
        let anchor = if let Some(placement) = placement {
          let span = self.model.project.placement(&id, &placement)?.span;
          let Some(local) = span.local(at)? else {
            anyhow::bail!("the selected placement is not active at the destination")
          };
          Some((placement, local))
        } else {
          None
        };
        let selection = if let Some(layer) = layer {
          let cut = if let Some((key, _)) = &anchor {
            self.model.project.placement(&id, key)?
          } else {
            self.model.project.cut_at(&id, at)?
          };
          let scene = &self.model.project.shot(&cut.shot)?.source;
          let owner = &self.model.project.get(scene)?.object;
          ensure!(
            owner.stage().is_some() && owner.layer(&layer).is_some(),
            "layer is not in the selected shot"
          );
          Some((scene.clone(), layer))
        } else {
          None
        };
        self.model.select_sequence(id)?;
        self.model.restore_anchor(anchor, at);
        if let Some(lanes) = pin {
          self.model.scene_lanes = Some(lanes);
          self.scene_scroll = Default::default();
          self.panel = Panel::Picture;
        }
        if let Some(target) = grade {
          self.open_color(Some(target))?;
        }
        if let Some(selection) = selection {
          self.model.select_part(selection);
          self.requested_detail_scroll().reveal();
          self.reveal_selected_lane();
        }
        sources = true;
        sequence = true;
        reposition = true;
        self.sequence_menu = false;
      }
      SelectSequence { id } => {
        self.model.select_sequence(id)?;
        self.versions.follow_tab(&self.model);
        sources = true;
        sequence = true;
        reposition = true;
        self.sequence_menu = false;
      }
      InspectFrameLayer {
        row,
        path,
        at,
        token,
      } => {
        ensure!(self.showing_frame_inputs(), "open the frame inputs first");
        ensure!(
          self.model.status.token == token,
          "the working document changed"
        );
        ensure!(
          self.preview.monitor_slot(&self.model) == at,
          "the displayed time changed"
        );
        let target = self
          .frame_layer(&self.preview.frame_inputs(&self.model), row)
          .filter(|link| link.path == path)
          .context("the displayed layer changed")?;
        // Resolve everything before interrupting playback. The presented
        // slot may belong to an earlier cut than the requested clock.
        self.pending_layer_pick = None;
        reposition = self.park_picture()?;
        if let Some(container) = target.open {
          self
            .library
            .follow(&mut self.model, container.id, container.at)?;
          if let Some(link) = container.performance {
            self.model.follow_performance(link);
          }
          sources = true;
          reposition = true;
        } else {
          if let Some(placement) = target.placement
            && self.model.overlap().is_some()
            && self
              .model
              .inspected_cut()
              .is_none_or(|cut| cut.placement != placement)
          {
            self.model.inspect_side(placement)?;
            reframe = self.model.inspection_changes_picture();
          }
          reframe |= self.model.frame_layer
            && self.model.observing()
            && self
              .model
              .selected_part()
              .is_none_or(|(s, l)| s != &target.scene || l != &target.layer);
        }
        self.model.select_part((target.scene, target.layer));
        self.reveal_layer_inspector();
      }
      InspectFrameInput { row, id, at } => {
        ensure!(self.showing_frame_inputs(), "open the frame inputs first");
        let slot = self.preview.monitor_slot(&self.model);
        ensure!(at.is_none_or(|t| t == slot), "the displayed time changed");
        let rows = self.preview.frame_inputs(&self.model);
        let input = rows
          .get(row)
          .filter(|r| r.id == id)
          .context("the displayed input changed")?;
        let local = input.at;
        let performance = input.performance(&self.model, slot, &rows);
        ensure!(
          self.model.source.as_ref() != Some(&id),
          "this input is already open"
        );
        self.park_picture()?;
        self
          .library
          .follow(&mut self.model, id, local.unwrap_or_default())?;
        if let Some(link) = performance {
          self.model.follow_performance(link);
        }
        sources = true;
        reposition = true;
      }
      InspectPerformance {
        owner,
        layer,
        source,
        inside,
        at,
      } => {
        let link = review_core::PerformanceLink::new(&self.model.project, &owner, &layer, at)?;
        ensure!(link.source == source, "the layer input changed");
        let at = link
          .input_time(&self.model.project)
          .context("the placement changed")?;
        let (target, at, link) = if let Some(id) = inside {
          let nested = link
            .enter(&self.model.project, &id, at)
            .context("input does not belong to this camera")?;
          let clock = nested
            .input_time(&self.model.project)
            .context("the camera changed")?;
          (id, clock, nested)
        } else {
          (source, at, link)
        };
        self.library.follow(&mut self.model, target, at)?;
        self.model.follow_performance(link);
        sources = true;
        reposition = true;
      }
      UsePerformance { enabled } => {
        self.model.set_performance(enabled)?;
        reframe = true;
        thumbs = true;
      }
      InspectInput { id, at } => {
        self.library.follow(&mut self.model, id, at)?;
        sources = true;
        reposition = true;
      }
      SourceBack {} => {
        self.model.back()?;
        if self.model.selected_part().is_some() {
          self.requested_detail_scroll().reveal();
        }
        sources = true;
        reposition = true;
      }
      SelectSource { id, at, layer } => {
        let selection = if let Some(layer) = layer {
          let scene = id
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("a layer requires a scene"))?;
          let scene = self
            .model
            .input_scene(scene)
            .context("The input has no scene layers")?;
          let object = &self.model.project.get(scene)?.object;
          ensure!(
            object.stage().is_some() && object.layer(&layer).is_some(),
            "expected a scene layer"
          );
          Some((scene.clone(), layer))
        } else {
          None
        };
        ensure!(
          id.is_some() || at.is_none(),
          "a source time requires an input"
        );
        self.model.select_source(id)?;
        if self.model.source.is_some() {
          self.library.picked(&self.model);
        }
        if let Some(selection) = selection {
          self.model.select_part(selection);
          self.requested_detail_scroll().reveal();
          self.show_inspector = true;
          self.panel = Panel::Picture;
        }
        if let Some(time) = at {
          self.model.seek(time);
        }
        sources = true;
        reposition = true;
      }
      SceneLanes { scene, branch } => {
        self.model.pin_scene(scene, branch)?;
        thumbs = true;
        self.scene_scroll = Default::default();
        self.reveal_selected_lane();
      }
      LensCurves { open } => {
        ensure!(
          !open || self.model.camera_track.optics.available,
          "This sequence has no shot lens"
        );
        self.model.navigation.lens_curves = open;
        thumbs = true;
        self.model.poll_lens_curves();
      }
      Timeline { .. } | FitShot {} => {
        let view = if let Timeline { zoom, start } = action {
          crate::timeline::Viewport::new(zoom, start)?
        } else {
          self.model.fit_shot()?
        };
        if self.model.viewport != view {
          self.cancel_scrub();
        }
        self.model.viewport = view;
        self.layout.view = self.model.viewport;
        thumbs = true;
      }
      Scope { scope } => {
        self.library.page = BrowserPage::Collections;
        if self.files.open && self.find.is_some() {
          self.finish_find(false, window, cx);
        }
        self.close_match();
        self.files.set_open(false);
        self.folders.open = false;
        self.model.scope = scope;
        self.library.chose(scope);
        thumbs = true;
      }
      MonitorZoom { scale, center } => {
        ensure!(
          scale == crate::magnify::Scale::Fit || self.can_zoom_monitor(),
          "choose a picture in Camera or Canvas to inspect pixels"
        );
        self.image_zoom.select(scale, center)?;
        if self.model.point_scale().is_some() {
          self.model.stop_following();
        }
        self.quality_menu = false;
        self.cancel_pan();
      }
      PreviewQuality { quality } => {
        self.cancel_pan();
        self.quality_menu = false;
        self
          .preview
          .set_quality(&self.model, quality, self.transport.playing());
      }
      ClipView { mode } => {
        ensure!(
          self.model.suggestion().is_some(),
          "Select a clip with a suggested camera"
        );
        if self.model.view_mode() != model::Mode::Camera {
          self.model.set_view_mode(model::Mode::Camera)?;
          reframe = true;
        }
        if mode == model::ClipView::Original && self.model.framing_pair() {
          self.model.clip_view = mode;
          self.compare_version(None)?;
        } else if self.model.clip_view != mode {
          self.model.clip_view = mode;
          reframe = true;
        }
      }
      StepFramingRange { forward } => {
        let report = self
          .framing
          .report(&self.model)
          .context("Wait for camera comparison to check the recorded guides")?;
        let nearby = report.nearby(&self.model);
        let range = if forward {
          nearby.next
        } else {
          nearby.previous
        }
        .context("No further guide outside the frame")?;
        self.seek_guide_peak(range.peak_at, range.placement.clone())?;
        reposition = true;
      }
      VisitFramingPeak {
        sequence,
        placement,
      } => {
        let outside = self
          .order_guide(&sequence, &placement)
          .context("No recorded guide outside this placement in the current camera comparison")?;
        self.seek_guide_peak(outside.peak.peak_at, Some(placement))?;
        reposition = true;
      }
      ComparePanorama {} => {
        ensure!(
          self.model.reference.is_none(),
          "Finish the current comparison first"
        );
        ensure!(!self.versions.busy(), "Wait for History to finish");
        ensure!(
          self.preview.can_compare_panorama(&self.model),
          "Follow a person or turn the panorama first"
        );
        self.open_camera_pair(model::ReferenceSource::PanoramaPreview {});
      }
      CompareShotCameras {} | CompareShotOriginal {} => {
        let original = matches!(action, CompareShotOriginal {});
        ensure!(
          self.model.reference.is_none(),
          "Finish the current comparison first"
        );
        ensure!(!self.versions.busy(), "Wait for History to finish");
        let source = if original {
          ensure!(
            self.model.can_compare_shot_original(),
            "Open a shot or sequence filming a recording or image in Camera view"
          );
          model::ReferenceSource::ShotOriginal { guides: false }
        } else {
          ensure!(
            self.model.can_compare_shot_cameras(),
            "Open a shot or sequence with suggested cameras in Camera view"
          );
          model::ReferenceSource::ShotCameras { guides: false }
        };
        self.open_camera_pair(source);
        if !original {
          self.reveal_camera_comparison();
        }
      }
      CompareFraming {} => {
        ensure!(
          self.model.suggestion().is_some(),
          "Select a clip with a suggested camera"
        );
        ensure!(
          self.model.reference.is_none(),
          "Finish the current comparison first"
        );
        ensure!(!self.versions.busy(), "Wait for History to finish");
        let clip = self.model.source.clone().context("Select a clip")?;
        self.model.set_view_mode(model::Mode::Camera)?;
        self.model.clip_view = model::ClipView::Framed;
        self.open_camera_pair(model::ReferenceSource::ClipFraming { clip });
      }
      Mode { mode } => {
        self.model.set_view_mode(mode)?;
        if self.model.framing_pair() && mode != model::Mode::Camera {
          self.compare_version(None)?;
        }
        reframe = prior_mode != mode;
      }
      SpreadLayers { amount } => {
        ensure!(self.model.observing(), "Open Scene view to spread layers");
        ensure!(
          (0.0..=2.).contains(&amount),
          "layer spacing must be between 0 and 2"
        );
        if self.model.observer.spread != amount {
          self.error = None;
          self.model.observer.spread = amount;
          self
            .preview
            .request(&self.model, FrameChange::Continue, self.transport.playing());
          cx.notify();
        }
        return Ok(None);
      }
      LookAround { camera } => {
        let next = if let Some(camera) = camera {
          let mut shown = self
            .preview
            .shown_panorama(&self.model)
            .context("Open a panorama in Camera view")?;
          shown.request_camera(camera, self.model.look.as_ref())?;
          if let Some(follow) = shown.camera.panorama().and_then(|p| p.follow) {
            let id = self
              .model
              .project
              .shot(&shown.shot)
              .map_or(&shown.shot, |s| &s.source);
            let tracking = self
              .model
              .project
              .panorama_media(id)
              .and_then(|m| m.panorama_tracking());
            ensure!(
              tracking.is_some_and(|t| t.supports(follow)),
              "No matching panorama track for the displayed picture"
            );
          }
          Some(
            shown
              .bind(&self.model)
              .context("The displayed shot is no longer in this cut")?,
          )
        } else {
          None
        };
        if next != self.model.look {
          self.model.look = next;
          if self.model.look.is_none() && self.model.panorama_pair() {
            self.compare_version(None)?;
          }
          self.error = None;
          self
            .preview
            .request(&self.model, FrameChange::Continue, self.transport.playing());
        }
        return Ok(None);
      }
      Orbit { yaw, pitch, zoom } => {
        ensure!(
          self.model.observing(),
          "Open Scene view or a 3D model first"
        );
        let prior = self.model.pose();
        let pose = Observer {
          yaw,
          pitch,
          zoom,
          ..prior
        };
        ensure!(pose.valid(), "observer outside supported range");
        if (yaw, pitch, zoom) != (prior.yaw, prior.pitch, prior.zoom) {
          self.error = None;
          self.model.set_pose(pose);
          self
            .preview
            .request(&self.model, FrameChange::Continue, self.transport.playing());
          // The next completed pair notifies the window. Repainting here
          // would just draw the old pair again for every pointer event.
        }
        return Ok(None);
      }
      ColorWarnings { enabled } => {
        ensure!(
          !enabled || self.coloring(),
          "Open Color to mark out-of-range pixels"
        );
        self.show_warnings = enabled;
      }
      ColorScopes { enabled } => {
        ensure!(
          !enabled || self.coloring(),
          "Open the Color inspector to view scopes"
        );
        self.scopes_open = enabled;
      }
      ColorPanel { open, focus } => {
        self.adding_grade = None;
        if open {
          ensure!(
            self.model.can_inspect_color(),
            "Select a working shot, filmed clip or sequence to inspect its color"
          );
          if let Some(target) = &focus {
            self.validate_grade(target)?;
            self.check_source_grade(&target.owner)?;
          }
          reframe = self.model.view_mode() != model::Mode::Camera;
          self.open_color(focus)?;
        } else if self.panel == Panel::Color {
          self.panel = Panel::Picture;
        }
      }
      CompareGrade { owner, pass } => self.compare_grade(owner, pass)?,
      PreviewTable { id, space } => {
        ensure!(self.model.is_table(&id), "Select a 3D color table");
        if self.model.source.as_ref() != Some(&id) {
          self.library.follow(&mut self.model, id, Time::ZERO)?;
          sources = true;
          reposition = true;
        }
        self.model.table_space = space;
        reframe = true;
      }
      PreviewGrade {
        owner,
        pass,
        enabled,
      } => {
        self.preview_grade(owner, pass, enabled)?;
        reframe = true;
      }
      PreviewLight {
        scene,
        light,
        enabled,
      } => {
        let lighting = self
          .model
          .project
          .get(&scene)?
          .object
          .lighting()
          .context("select a 3D scene first")?;
        ensure!(
          lighting.lights.iter().any(|l| l.id == light),
          "unknown light '{light}'"
        );
        let key = (scene, light);
        if enabled {
          self.model.visibility.unlit.remove(&key);
        } else {
          self.model.visibility.unlit.insert(key);
        }
        reframe = true;
      }
      PreviewLayer {
        owner,
        layer,
        scope,
        mode,
      } => {
        self
          .model
          .visibility
          .preview(&self.model.project, owner, layer, scope, mode)?;
        reframe = true;
      }
      Guides { visible } => self.model.set_guides(visible),
      MotionTrails { enabled } => {
        ensure!(
          !enabled || self.can_show_trails(),
          "open a shot in Scene or expand a scene layer to inspect motion"
        );
        self.model.motion_trails = enabled;
        if enabled {
          self.model.guides = true;
        }
      }
      MotionPoint { scene, layer, uv } => {
        self.model.inspect_point(scene, layer, uv)?;
        self.reveal_layer_inspector();
        reframe = self.model.frame_layer;
      }
      ClearMotionPoint {} => {
        self.cancel_pan();
        self.model.motion_point = None;
      }
      FollowPoint { enabled, scale } => {
        use crate::magnify::Scale;
        if enabled {
          ensure!(
            self.model.picture_point() && self.can_zoom_monitor(),
            "Option-click a picture layer in Scene and open Camera or Canvas first"
          );
          let scale = scale
            .or(self.model.point_scale())
            .unwrap_or(match self.image_zoom.scale {
              Scale::Fit => Scale::Double,
              current => current,
            });
          ensure!(
            scale != Scale::Fit,
            "Choose actual, double or quad for following a point"
          );
          self
            .model
            .motion_point
            .as_mut()
            .context("Mark a point in Scene first")?
            .follow = Some(scale);
        } else {
          ensure!(scale.is_none(), "Omit scale when stopping point follow");
          self.model.stop_following();
        }
        self.cancel_pan();
        self.quality_menu = false;
      }
      FrameLayer { enabled } => {
        ensure!(
          !enabled || self.model.observing() && self.model.selected_part().is_some(),
          "select a layer in Scene view first"
        );
        self.model.frame_layer = enabled;
        reframe = true;
      }
      LayerTree { scene, enabled } => {
        self.model.layer_tree(scene, enabled)?;
        if self.model.selected_part().is_some() {
          self.requested_detail_scroll().reveal();
        } else {
          self.requested_detail_scroll().reveal_layers();
        }
      }
      LayerBranch { scene, layer, open } => {
        self.model.layer_branch(scene, layer, open)?;
      }
      BindingDetails {
        scene,
        binding,
        open,
      } => {
        self.model.binding_details(scene, binding.clone(), open)?;
        if open {
          self
            .requested_detail_scroll()
            .reveal_section(format!("binding-{binding}").into());
        }
      }
      LayerDetails {
        scene,
        layer,
        placement,
      } => {
        reframe = self.model.frame_layer && self.model.observing();
        if let Some(layer) = layer {
          let obj = &self.model.project.get(&scene)?.object;
          ensure!(
            obj.stage().is_some() && obj.layer(&layer).is_some(),
            "expected a scene layer"
          );
          if let Some(target) = placement {
            let pair = self
              .model
              .overlap()
              .context("no transition at the playhead")?;
            let cut = [pair.outgoing, pair.incoming]
              .into_iter()
              .find(|c| c.placement == target)
              .context("select an active transition placement")?;
            ensure!(
              self.model.project.shot(&cut.shot)?.source == scene,
              "layer belongs to another scene"
            );
            self.model.inspect_side(target)?;
            reframe |= self.model.inspection_changes_picture();
          } else {
            ensure!(
              self.model.inspected_scene() == Some(&scene),
              "inspect a shot or scene containing this layer first"
            );
          }
          self.model.select_part((scene, layer));
          self.reveal_layer_inspector();
        } else {
          ensure!(placement.is_none(), "a placement requires a layer");
          self.model.expanded_layer = None;
          self.model.motion_point = None;
          self.model.frame_layer = false;
        }
      }
      ResetPreview {} => {
        if self.model.source.is_none() {
          self.model.set_shot_loop(false)?;
        }
        self.model.motion_trails = false;
        self.model.motion_point = None;
        self.model.clip_view = model::ClipView::Original;
        if self.model.framing_pair()
          || self.model.shot_camera_pair()
          || self.model.shot_original_pair()
          || self.model.panorama_pair()
        {
          self.compare_version(None)?;
        }
        self.show_warnings = false;
        self.model.guides = true;
        self.model.frame_layer = false;
        self.model.inspect_outgoing = None;
        self.model.visibility = Default::default();
        self.model.reset_pose();
        self.model.look = None;
        reframe = true;
      }
      Compare { revision } => self.compare_version(revision)?,
      CompareBase {} => self.compare_base()?,
      CompareThread { id } => self.compare_thread(id)?,
      CompareDelivery { id } => self.compare_delivery(id)?,
      ClearMovieMatch {} => {
        ensure!(!self.versions.movie.saving, "Finishing the export record");
        self.versions.movie = MovieSearch::default();
        self.versions.export_scroll = Default::default();
      }
      #[cfg(feature = "visual-tests")]
      ChooseMovieTest { file } => {
        ensure!(
          self.history_open() && self.versions.exports_open,
          "Browse exports first"
        );
        let path = self.fixture_input(window, &file)?;
        self.match_movie_file(path, cx)?;
      }
      ExportsPanel { open } => {
        if open {
          self.close_grade_pair();
          ensure!(
            self.model.reference.is_none(),
            "End this comparison to browse exports"
          );
          self.panel = Panel::History;
          self.show_inspector = true;
        }
        if !open && !self.versions.movie.saving {
          self.versions.movie.confirming = None;
        }
        self.versions.exports_open = open;
      }
      ReviewUpdate { target } => self.review_update(target, vec![])?,
      ReloadUpdate {} => self.reload_update()?,
      ResolveUpdate { at, take } => {
        ensure!(
          self.versions.stale(&self.model).is_none(),
          "Review the latest versions before choosing"
        );
        let (target, choices) = self.versions.resolve(at, take)?;
        self.review_update(target, choices)?;
      }
      ShowCombined { enabled } => self.toggle_combined(enabled)?,
      FilterShotChanges {
        sequence,
        placement,
      } => {
        self
          .versions
          .filter_shot(&self.model, sequence, placement)?;
      }
      ChangeScope { scope } => self.versions.set_scope(&self.model, scope)?,
      InspectChange { at } => self.versions.focus(at, &self.model)?,
      VisitChangedShot {
        sequence,
        placement,
        side,
      } => {
        // Resolve at click time. The earlier revision is fixed but the
        // working placement can move or disappear under the pointer.
        let dest = self
          .versions
          .shot_target(&self.model, &sequence, &placement, side)?;
        let (source, at) = (dest.source, dest.at);
        if dest.active {
          // A second click should leave playback, A/B alignment, lens
          // plots and any selected layer exactly where they are.
          self
            .versions
            .remember_shot(&self.model, placement, source)?;
          cx.notify();
          return Ok(None);
        }
        let target = match source {
          ShotSide::A => VisitReference { sequence, at },
          ShotSide::B => Visit {
            sequence,
            placement: Some(placement.clone()),
            at,
            layer: None,
            scene_lanes: None,
            scene_branch: None,
            grade: None,
          },
        };
        self.handle(target, window, cx)?;
        if source == ShotSide::A
          && self.model.reference_only()
          && self
            .model
            .timeline_overlap()
            .is_some_and(|p| p.outgoing.placement == placement)
        {
          self.handle(
            InspectTransition {
              placement: placement.clone(),
            },
            window,
            cx,
          )?;
        }
        self
          .versions
          .remember_shot(&self.model, placement, source)?;
        return Ok(None);
      }
      RefreshAlternatives {} => self.alternatives.scan(),
      CompareWorking { token } => {
        self.stop_update()?;
        self.alternatives.select(token)?;
      }
      CompareBy { mode } => {
        ensure!(
          self.model.source.is_none()
            && self.model.reference_cuts().is_some()
            && !self.model.reference_only()
            && !self.model.preview_pair(),
          "Open a sequence present on both sides to choose alignment"
        );
        self.model.alignment_pinned = true;
        if self.model.alignment != mode {
          self.model.alignment = mode;
          self.comparison_changed();
        }
      }
      Audition { side } => {
        ensure!(
          self.model.audio_pair(),
          "Compare audio sources or align sequences by time first"
        );
        if self.audition != side {
          self.audition = side;
          if self.transport.playing() {
            self.play();
          }
        }
      }
      Mute { muted } => {
        self.transport.muted = muted;
        if self.transport.playing() {
          self.play();
        }
      }
      Loop { enabled } => {
        if self.model.source.is_none() {
          self.model.set_shot_loop(false)?;
        }
        self.transport.looping = enabled;
      }
      LoopShot { enabled } => {
        ensure!(self.model.source.is_none(), "Return to the sequence first");
        self.model.set_shot_loop(enabled)?;
      }
      MixerPanel { open, placement } => {
        self.open_mix(open, placement)?;
      }
      SoloSound { placement } => {
        self.change_solo(placement)?;
      }
      CommentsPanel { open } => self.show_comments(open),
      ShowThread { id } => {
        self.show_comments(true);
        self.comments.select(Some(id));
      }
      VisitPoint { point } => {
        let target = point.locate(&self.model.project)?;
        self.transport.stop();
        if matches!(
          self.model.reference.as_ref().map(|r| &r.source),
          Some(model::ReferenceSource::Thread { .. })
        ) {
          self.compare_version(None)?;
        }
        self.model.select_sequence(target.sequence)?;
        self.model.select_source(None)?;
        self.model.seek(target.at);
        if target.side == review_core::ShotSide::Outgoing {
          self.model.inspect_side(target.placement)?;
        }
        if let Some(layer) = target
          .layer
          .filter(|l| l.via.as_ref().is_some_and(Vec::is_empty) && l.post.is_none())
        {
          self.model.select_part((layer.scene, layer.layer));
        }
        sequence = true;
        sources = true;
        reposition = true;
      }
      HistoryPanel { open } => {
        if open {
          self.close_grade_pair();
        }
        self.panel = if open { Panel::History } else { Panel::Picture };
        self.show_inspector = true;
        if open {
          self.alternatives.scan();
        }
      }
      ShotOrder { open, side } => {
        if open {
          let side = side.unwrap_or_else(|| ShotSide::primary(&self.model));
          ensure!(
            ShotList::open(&self.model, side).is_some(),
            "no sequence on this timeline"
          );
          if self.showing_order() == Some(side)
            && let Some(list) = ShotList::open(&self.model, side)
            && let Some(active) = list.active
            && list.rows(self.library.order.feature).row(active).is_none()
          {
            self.library.order.filter(None);
          }
          if self.library.page.order().is_none() {
            self.library.order.opened_hidden = !self.show_library;
          }
          self.show_browser(window, cx);
          self.library.page = BrowserPage::Order(side);
          self.library.order.choosing = false;
          self.library.order.follow();
        } else if self.library.page.order().is_some() {
          if self.library.order.opened_hidden && !self.files.open {
            self.show_library = false;
          }
          self.library.page = BrowserPage::Collections;
        }
        thumbs = true;
      }
      FilterShotOrder { feature } => {
        let side = self.showing_order().context("Open shot order first")?;
        let list = ShotList::open(&self.model, side).context("No sequence on this timeline")?;
        self.library.order.prepare(&list);
        self.library.order.filter(feature);
        thumbs = true;
      }
      FrameInputs { open } => {
        if open {
          self.show_browser(window, cx);
        }
        self.library.page.set_inputs(open);
        thumbs = true;
      }
      LibraryPanel { open } => {
        if !open && self.find.is_some() {
          self.finish_find(false, window, cx);
        }
        self.show_library = open;
        thumbs = true;
      }
      MediaPanel { open } => {
        if self.files.open != open && self.find.is_some() {
          self.finish_find(false, window, cx);
        }
        self.close_match();
        self.show_library = true;
        self.files.set_open(open);
        self.folders.open = false;
        if open {
          self.files.notice = None;
          self
            .files
            .scan(self.root.clone(), self.model.project.clone())?;
        }
        thumbs = true;
      }
      FolderPanel { open } => {
        if self.find.is_some() {
          self.finish_find(false, window, cx);
        }
        if open {
          self.show_library = true;
          self.files.set_open(true);
        }
        if self.folders.open != open {
          self.folders.reset();
        }
        self.folders.open = open;
        thumbs = true;
      }
      BrowseFolder { folder } => {
        if self.find.is_some() {
          self.finish_find(false, window, cx);
        }
        self.browse_folder(crate::folders::Browse {
          folder,
          files: vec![],
          group: crate::media_files::Group::New,
        })?;
        self.show_library = true;
        thumbs = true;
      }
      #[cfg(feature = "visual-tests")]
      ChooseFolderTest { folder, paths } => {
        ensure!(
          self.offscreen && !window.is_visible() && !window.is_window_active(),
          "hidden window required"
        );
        ensure!(
          self.files.open && !self.files.editing(),
          "Open the file browser first"
        );
        let inputs = paths
          .iter()
          .map(|p| self.fixture_input(window, p))
          .collect::<Result<Vec<_>>>()?;
        if self.find.is_some() {
          self.finish_find(false, window, cx);
        }
        self.folders.check(
          self.active_session()?,
          self.model.status.token,
          folder,
          inputs,
        )?;
      }
      PreviewMatch { id, path } => {
        ensure!(
          self.files.open
            && self.files.progress().is_none()
            && self.files.listing.candidates(&id).contains(&path),
          "Select a current match from the media folder"
        );
        self.stop_update()?;
        self
          .model
          .preview_match(id, self.files.folder_id.clone(), path)?;
        self.alternatives.cancel();
        self.comparison_changed();
      }
      Cinema { open } => {
        if self.cinema != open {
          ensure!(
            self.drag.is_none(),
            "Finish dragging before changing the monitor layout"
          );
          if open {
            if self.find.is_some() {
              self.finish_find(false, window, cx);
            }
            self.leave_comment(window, cx);
            self.sequence_menu = false;
            self.quality_menu = false;
            self.proxies.close();
            self.cinema = true;
            thumbs = true;
          } else {
            self.reveal_editor();
          }
        }
      }
      InspectorPanel { open } => {
        self.show_inspector = open;
        if open && self.history_open() {
          self.alternatives.scan();
        }
      }
      Focus {} => {
        if !self.offscreen {
          window.activate_window();
        }
      }
      #[cfg(feature = "visual-tests")]
      PointerTest { .. } | ScrollTest { .. } | PinchTest { .. } | KeyTest { .. } => {
        bail!("gestures require a hidden test window")
      }
      #[cfg(feature = "visual-tests")]
      TextTest { text, marked } => {
        use gpui::EntityInputHandler;
        ensure!(
          self.offscreen && !window.is_visible() && !window.is_window_active(),
          "hidden window required"
        );
        let field = self
          .comments
          .input
          .as_ref()
          .filter(|f| {
            self.comments.composing()
              && self.reading_comments()
              && f.read(cx).focus.is_focused(window)
          })
          .or(self.find.as_ref());
        #[cfg(windows)]
        let field = field.or(self.folders.address.as_ref().map(|address| &address.input));
        let field = field.context("no field")?;
        ensure!(
          field.read(cx).focus.is_focused(window),
          "field is not focused"
        );
        field.update(cx, |field, cx| {
          if marked {
            field.replace_and_mark_text_in_range(None, &text, None, window, cx);
          } else {
            field.replace_text_in_range(None, &text, window, cx);
          }
        });
      }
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
        )
        .map(payload);
      }
      #[cfg(feature = "visual-tests")]
      DelayVideoTest { blocked, paused } => {
        ensure!(
          self.offscreen && !window.is_visible() && !window.is_window_active(),
          "a hidden test window is required"
        );
        self
          .preview
          .withhold_frames(blocked, self.transport.playing(), paused);
      }
      #[cfg(feature = "visual-tests")]
      DelayPositionTest { blocked } => {
        ensure!(
          self.offscreen && !window.is_visible() && !window.is_window_active(),
          "a hidden test window is required"
        );
        ensure!(self.transport.uses_audio(), "play audio first");
        self.transport.delay_positions = blocked;
      }
      #[cfg(feature = "visual-tests")]
      DelayAudioTest { blocked } => {
        ensure!(
          self.offscreen && !window.is_visible() && !window.is_window_active(),
          "a hidden test window is required"
        );
        ensure!(self.transport.uses_audio(), "play audio first");
        self.transport.withhold_audio(blocked);
      }
      #[cfg(feature = "visual-tests")]
      QuitTest {} => {
        ensure!(
          self.offscreen && !window.is_visible() && !window.is_window_active(),
          "Only hidden tests can quit remotely"
        );
        // Use the same reply boundary as an installed application handoff.
        // Quitting immediately can close the socket before the last write.
        return self
          .server
          .as_ref()
          .context("No test connection")?
          .finish_request(|| -> Result<Value> { Ok(self.status(window)) })?
          .context("An agent operation is in progress")
          .map(payload);
      }
    }
    // A pan changes the time under a stationary pointer. Keep its
    // window coordinate so the next draw reads the newly visible curve.
    if !browsing_timeline {
      self.curve_x = None;
    }
    if needs_panel {
      self.reveal_editor();
    }
    if self.reading_comments() && self.comments.composing() && self.comments.input.is_none() {
      self.focus_comment(window, cx);
      self.leave_comment(window, cx);
    } else if (!self.reading_comments() || !self.comments.composing())
      && self.comments.input.is_some()
    {
      self.leave_comment(window, cx);
    }
    if (self.model.framing_pair() && prior_subject != self.model.subject())
      || self.model.shot_pair_expired()
    {
      self.compare_version(None)?;
    }
    if returning
      && !self.versions.busy()
      && self.versions.proposal.is_none()
      && let Some(source) = self.library.camera_on_return(&self.model)
    {
      self.open_camera_pair(source);
    }
    let new_view = prior_subject != self.model.subject() || prior_mode != self.model.view_mode();
    if new_view {
      self.model.look = None;
      if self.model.panorama_pair() {
        self.compare_version(None)?;
      }
      // Changing views can move the camera and output sections above
      // the selected layer. Refit once when it was still in view.
      if prior_subject == self.model.subject() && self.following_inspected_layer() {
        self.detail_scroll().keep_layer_position();
      }
      if !linked_input && prior_subject != self.model.subject() {
        self.library.frame_scroll = Default::default();
      }
      if prior_subject != self.model.subject() || self.model.point_scale().is_none() {
        self.image_zoom = Default::default();
      }
      self.drag = None;
      self.quality_menu = false;
      self.proxies.close();
    }
    if self.model.grade_comparison().is_some()
      && (self.model.view_mode() != model::Mode::Camera || self.model.subject() != prior_subject)
    {
      self.close_grade_pair();
    }
    self.error = None;
    if sources {
      self.library.reconcile(&mut self.model);
    }
    if reveal_input || !self.library.page.inputs() {
      self.library.frame_scroll.reveal_layer =
        reveal_input && self.library.page.inputs() && self.model.selected_part().is_some();
    }
    thumbs |= self.library.poll(&self.model);
    if reposition && !scrubbing {
      self.cancel_scrub();
      self.model.follow_playhead();
      self.layout.view = self.model.viewport;
      thumbs = true;
    }
    if sources {
      if let Some((id, _)) = self.model.candidate()
        && self.model.source.as_ref().is_some_and(|next| next != id)
      {
        self.close_match();
      }
      self.graph_scroll.set_offset(Default::default());
      if prior_subject != self.model.subject() || prior_pair != self.model.audio_pair() {
        self.audition = model::Audition::B;
        self.update_waveforms(sequence, true);
      }
      if self.model.audio_pair()
        && (visiting_a || (self.model.reference_only() && self.model.source.is_none()))
      {
        self.audition = model::Audition::A;
      }
    }
    let changed_mix = self.sync_sounds();
    let limit_changed = self.transport.playing() && self.transport.end != self.model.playback_end();
    if self.transport.playing() && (reposition || changed_mix || limit_changed) {
      self.play();
      if limit_changed && !reposition && !reframe {
        // Pictures already in the queue may have followed the other
        // side of a dissolve. Preserve the last complete pair while
        // rescheduling from the new playback interval.
        let change = if self.model.inspection_changes_picture() {
          FrameChange::Seek
        } else {
          FrameChange::Continue
        };
        self.preview.request(&self.model, change, true);
      }
    }
    reframe |= self.sync_scopes();
    let side_changed = prior_overlap != self.model.inspect_outgoing;
    if side_changed {
      self.preview.inspect_placement(&self.model);
    }
    if reposition || reframe {
      self.pending_steps = 0;
      if scrubbing {
        self.preview.scrub(&self.model);
      } else {
        // The front pair owns its time and the inspected side. A seek
        // leaving a join clears the requested side, not the visible pair.
        // Original recordings also retain their gate on a side switch.
        let keep_pair = self.model.shot_original_pair() && (time_only || inspecting_side);
        let seek = time_only && !reframe;
        let change = if !new_view && (keep_pair || seek) {
          FrameChange::Seek
        } else {
          FrameChange::Replace
        };
        self
          .preview
          .request(&self.model, change, self.transport.playing());
      }
    }
    if sources || thumbs {
      self.thumbnails(None);
    }
    cx.notify();
    Ok(None)
  }
}
