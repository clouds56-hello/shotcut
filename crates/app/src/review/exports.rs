//! Matching an existing movie uses the same reader as the command line.
//! The file is never imported, opened in the player or added to settings.
use super::*;
use review_agent::MatchedMovie;
use review_store::{Delivery, HistoryInfo};
use uuid::Uuid;

#[derive(Default)]
pub struct MovieSearch {
  pub picking: bool,
  checking: Option<Uuid>,
  pub label: Option<String>,
  pub error: Option<String>,
  results: Option<MatchedMovie>,
  pub needs_full: bool,
  pub recovered: Option<Uuid>,
  pub confirming: Option<Uuid>,
  pub saving: bool,
  path: Option<PathBuf>,
}

impl MovieSearch {
  pub fn busy(&self) -> bool {
    self.checking.is_some() || self.picking || self.saving
  }
  pub fn filtering(&self) -> bool {
    self.results.is_some()
  }
  pub fn count(&self, info: Option<&HistoryInfo>) -> usize {
    match &self.results {
      Some(m) => m.matches.len(),
      None => info.map_or(0, |i| i.deliveries.len()),
    }
  }
  pub fn row<'a>(&'a self, info: &'a HistoryInfo, i: usize) -> Option<(&'a Delivery, bool)> {
    match &self.results {
      Some(m) => m.matches.get(i).map(|r| (&r.delivery, r.complete)),
      None => info.deliveries.get(i).map(|r| (r, true)),
    }
  }

  pub(super) fn sync(&mut self, info: &HistoryInfo) {
    let Some(results) = &mut self.results else {
      return;
    };
    match results.refresh_completed(info) {
      Ok(needed) => self.needs_full = needed,
      Err(_) => {
        *self = Self::default();
        return;
      }
    }
    if !self.saving
      && self
        .confirming
        .is_some_and(|id| self.interrupted(id).is_none())
    {
      self.confirming = None;
    }
  }

  pub fn pending(&self) -> usize {
    self
      .results
      .as_ref()
      .map_or(0, |m| m.matches.iter().filter(|r| !r.complete).count())
  }

  pub fn interrupted(&self, id: Uuid) -> Option<&Delivery> {
    self
      .results
      .as_ref()?
      .matches
      .iter()
      .find(|r| !r.complete && r.delivery.id == id)
      .map(|r| &r.delivery)
  }

  pub(super) fn status(&self) -> Value {
    json!({"busy":self.busy(),"saving":self.saving,"confirming":self.confirming,"error":self.error,"pending":self.pending(),"needs_full":self.needs_full,"recovered":self.recovered,
      "matches":self.results.as_ref().map(|m|m.matches.iter().filter(|item|item.complete)
      .map(|e|json!({"id":e.delivery.id,"match":e.strength})).collect::<Vec<_>>())})
  }
}

impl Review {
  pub fn choose_movie(&mut self, cx: &mut Context<Self>) {
    if self.offscreen || self.versions.movie.busy() {
      return;
    }
    let document = self.model.status.id;
    let pick = cx.prompt_for_paths(gpui::PathPromptOptions {
      files: true,
      directories: false,
      multiple: false,
      prompt: Some("Find this export".into()),
    });
    self.versions.movie.picking = true;
    cx.notify();
    cx.spawn(async move |view, cx| {
      let result = pick.await;
      let _ = view.update(cx, |v, cx| {
        if v.model.status.id != document || !v.versions.movie.picking {
          return;
        }
        v.versions.movie.picking = false;
        let selection = match result {
          Ok(Ok(Some(mut paths))) if paths.len() == 1 => v.match_movie_file(paths.remove(0), cx),
          Ok(Err(e)) => Err(e),
          _ => Ok(()),
        };
        if let Err(e) = selection {
          v.versions.movie.error = Some(e.to_string());
        }
        cx.notify();
      });
    })
    .detach();
  }

  /// The last selection stays in this search only. Re-read it on an
  /// explicit local request, never on every history notification.
  pub fn recheck_movie(&mut self, cx: &mut Context<Self>) {
    if self.versions.movie.busy() {
      return;
    }
    if let Some(path) = self.versions.movie.path.clone()
      && let Err(e) = self.match_movie_file(path, cx)
    {
      self.versions.movie.error = Some(e.to_string());
      cx.notify();
    }
  }

  pub(super) fn match_movie_file(&mut self, path: PathBuf, cx: &mut Context<Self>) -> Result<()> {
    ensure!(!self.versions.movie.saving, "Finishing the export record");
    let project = self.model.status.project;
    let history = self
      .model
      .history
      .clone()
      .context("Reconnect the project to find a movie")?;
    // A long full-file check can cross a change to history. Merge a
    // newer list only when the watcher actually advanced during the read.
    let latest = self
      .model
      .info
      .as_ref()
      .and_then(|info| info.deliveries.first().map(|d| d.id));
    let token = Uuid::new_v4();
    let label = path
      .file_name()
      .context("Select a movie")?
      .to_string_lossy()
      .into_owned();
    self.versions.movie = MovieSearch {
      checking: Some(token),
      path: Some(path.clone()),
      label: Some(label),
      ..Default::default()
    };
    self.versions.export_scroll = Default::default();
    cx.spawn(async move |view, cx| {
      let result = cx
        .background_executor()
        .spawn(async move { review_agent::identify_movie(&history, &path) })
        .await;
      let _ = view.update(cx, |v, cx| {
        let search = &mut v.versions.movie;
        if search.checking != Some(token) {
          return;
        }
        search.checking = None;
        match result {
          Ok(matches) if matches.project == project => {
            search.results = Some(matches);
            if let Some(info) = &v.model.info
              && info.deliveries.first().map(|d| d.id) != latest
            {
              search.sync(info);
            }
          }
          Ok(_) => {
            search.error =
              Some("The attached project changed. Reconnect it and check again.".into())
          }
          Err(e) => search.error = Some(format!("Could not check the movie · {e}")),
        }
        cx.notify();
      });
    })
    .detach();
    cx.notify();
    Ok(())
  }

  /// User confirmation names a specific pending ID. The agent operation
  /// checks the current file again and commits just that pending row.
  pub fn recover_export(&mut self, id: Uuid, cx: &mut Context<Self>) {
    let search = &mut self.versions.movie;
    if search.busy() || search.confirming != Some(id) {
      return;
    }
    let (Some(history), Some(item), Some(path)) = (
      self.model.history.clone(),
      search.interrupted(id).cloned(),
      search.path.clone(),
    ) else {
      return;
    };
    search.saving = true;
    search.error = None;
    cx.notify();
    cx.spawn(async move |view, cx| {
      let result = cx
        .background_executor()
        .spawn(async move { review_agent::recover_delivery(&history, &item, &path) })
        .await;
      let _ = view.update(cx, |v, cx| {
        let search = &mut v.versions.movie;
        if !search.saving || search.confirming != Some(id) {
          return;
        }
        search.saving = false;
        search.confirming = None;
        match result {
          Ok(()) => {
            if let Some(results) = &mut search.results
              && let Some(found) = results.matches.iter_mut().find(|r| r.delivery.id == id)
            {
              found.complete = true;
              results.rank();
              if let Some(index) = results.matches.iter().position(|r| r.delivery.id == id) {
                v.versions
                  .export_scroll
                  .scroll_to_item(index, gpui::ScrollStrategy::Center);
              }
            }
            search.recovered = Some(id);
          }
          Err(err) => {
            search.error = Some(format!("Could not recover the export · {err}"));
            search.results = None;
          }
        }
        cx.notify();
      });
    })
    .detach();
  }

  #[cfg(feature = "visual-tests")]
  pub(super) fn fixture_input(&self, window: &Window, name: &str) -> Result<PathBuf> {
    ensure!(
      self.offscreen && !window.is_visible() && !window.is_window_active(),
      "hidden window required"
    );
    let dir = self
      .socket
      .as_deref()
      .and_then(std::path::Path::parent)
      .context("missing fixture directory")?
      .canonicalize()?;
    let relative = std::path::Path::new(name);
    ensure!(
      relative
        .components()
        .all(|c| matches!(c, std::path::Component::Normal(_))),
      "choose a fixture under the private socket directory"
    );
    let path = dir.join(relative);
    let absolute = path.canonicalize()?;
    ensure!(
      absolute != dir && absolute.starts_with(&dir),
      "choose a fixture inside the private socket directory"
    );
    Ok(path)
  }

  #[cfg(all(windows, feature = "visual-tests"))]
  pub(crate) fn check_network_fixture(
    &self,
    window: &Window,
    path: &std::path::Path,
  ) -> Result<()> {
    // A generated service fixture must be explicitly chosen by the parent
    // process. No socket input can select a different origin or path.
    if let Some(address) = review_media::RemoteAddress::from_host(path)? {
      ensure!(
        self.offscreen
          && !window.is_visible()
          && !window.is_window_active()
          && address.is_loopback()
          && address
            .as_str()
            .split_once("://")
            .is_some_and(|(scheme, path)| {
              matches!(scheme, "webdav" | "s3+http" | "sftp" | "smb-rs")
                && path.starts_with("127.0.0.1:")
            })
          && std::env::var("CLIP_REVIEW_TEST_SERVICE")
            .is_ok_and(|allowed| allowed == address.as_str()),
        "Choose the private loopback fixture"
      );
      return Ok(());
    }
    // Derive the only permitted loopback prefix from the private local socket.
    // Never ask the network to resolve a test-supplied server or path.
    let dir = self
      .socket
      .as_deref()
      .and_then(std::path::Path::parent)
      .context("missing fixture directory")?
      .canonicalize()?;
    let prefix = crate::smb_fixture::loopback(&dir, false)?;
    let relative = path
      .strip_prefix(prefix)
      .ok()
      .and_then(std::path::Path::to_str)
      .context("choose an SMB fixture inside the private socket directory")?;
    self.fixture_input(window, relative)?;
    Ok(())
  }
}
