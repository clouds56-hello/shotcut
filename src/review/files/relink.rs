//! Install a verified path change without replacing the open project or
//! its edits. Source names are local, while clip and sequence IDs are stable.
use super::*;
use std::collections::HashSet;

impl Browser {
  pub(super) fn rename_verified_files(&mut self, names: &HashMap<String, String>) {
    if names.is_empty() {
      return;
    }
    let rename = |name: &mut String| {
      if let Some(new) = names.get(name) {
        name.clone_from(new);
      }
    };
    if let Some(bookmark) = &mut self.bookmark {
      rename(&mut bookmark.file);
    }
    if let Some(job) = &mut self.creation {
      rename(&mut job.source_file);
    }
    // Rebuild both maps in one pass so exchanging two names is safe.
    fn remap<T>(items: &mut HashMap<String, T>, rename: impl Fn(&mut String)) {
      *items = items
        .drain()
        .map(|(mut file, value)| {
          rename(&mut file);
          (file, value)
        })
        .collect();
    }
    remap(&mut self.selections, rename);
    remap(&mut self.forms, rename);
  }
}

impl Review {
  pub(super) fn install_file_scan(
    &mut self,
    files: SourceFiles,
    names: &HashMap<String, String>,
    cx: &mut Context<Self>,
  ) {
    let current = self.files.selected().and_then(|file| {
      let i = files.find(names.get(&file.name).unwrap_or(&file.name))?;
      Some((
        i,
        file.unchanged(&files.items[i]),
        names.contains_key(&file.name),
      ))
    });
    let t = self.file_time();
    let recording = self.studio.pool_recording.take();
    self.thumbnails.clear(cx);
    self.replace_linked_files(files, names, cx);
    self.studio.pool_recording = recording
      .map(|name| names.get(&name).cloned().unwrap_or(name))
      .filter(|file| self.files.find(file).is_some());
    if !self.files.active() {
      return;
    }
    if let Some((i, unchanged, relinked)) = current {
      if unchanged && self.snapshot.ready {
        self.files.selected = Some(i);
        self.files.sync_selected_uses();
        self.files.reveal();
      } else {
        let view = if relinked {
          std::mem::take(&mut self.files.view)
        } else {
          SourceView::default()
        };
        self.load_file(Some((i, Some(t))), view, cx);
      }
    } else {
      let next = self.files.visible.first().map(|&i| (i, None));
      self.load_file(next, SourceView::default(), cx);
    }
  }

  pub(in crate::review) fn refresh_linked_media(
    &mut self,
    files: SourceFiles,
    names: &HashMap<String, String>,
    changed: &HashSet<String>,
    cx: &mut Context<Self>,
  ) {
    self.clear_skim(cx);
    self.waveforms.clear();
    let clips = &self.library.clips;
    self.tape.relink_sources(clips);
    for tab in self.tabs.values_mut() {
      tab.tape.relink_sources(clips);
    }
    if let Some(versions) = &mut self.versions {
      versions.relink_sources(clips);
    }
    if let Some(review) = &mut self.files.review {
      review.relink_sources(names, clips);
    }
    let searching = !self.search.read(cx).query().trim().is_empty();
    for saved in [self.preview.as_mut(), self.files.saved_review_mut()]
      .into_iter()
      .flatten()
    {
      saved.relink_sources(clips);
      saved.refilter |= searching;
    }
    self.install_file_scan(files, names, cx);
    self.relink_source_viewer(names, cx);
    if self.files.active() {
      return;
    }
    if self.preview.is_none() && searching {
      let selected = self.selected;
      self.filter_near(cx, false, selected);
      if self.selected != selected {
        return;
      }
    }
    let affected = |clip: &Clip| clip.image_sha256.is_none() && changed.contains(&clip.source_file);
    let rate = self.transport_rate();
    if self.monitor_position().is_some() || self.use_monitor() {
      let referenced = self.tape.recipe.scene.as_ref().is_some_and(|stage| {
        let inputs: HashSet<_> = stage.inputs().into_iter().collect();
        self
          .library
          .clips
          .iter()
          .any(|c| affected(c) && inputs.contains(c.segment_id.as_str()))
      });
      if referenced
        || self.comparing_versions()
        || self.output_comparison().is_some()
        || self.tape.keys().any(|key| affected(self.clip_at(key)))
      {
        let at = self.tape_position();
        self.reset_monitor(cx);
        self.open_monitor(at, rate, cx);
      }
    } else if let Some(clip) = self.current().filter(|clip| affected(clip)) {
      let source_ms = self.review_position(clip);
      let marks = std::mem::take(&mut self.marks);
      let scroll = self.inspector_scroll.clone();
      self.load_media(cx);
      self.marks = marks;
      self.inspector_scroll = scroll;
      self.tape.land_at(source_ms, rate, false);
    }
  }
}
