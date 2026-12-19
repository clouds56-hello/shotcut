//! A successful check publishes the same source paths used by playback,
//! the media pool and the next render. It never edits the sequence.
use super::*;
use crate::library::SourceFiles;
use gpui::{AppContext, Context};
use std::{collections::HashSet, sync::Arc};

struct Checked {
  links: Matches,
  files: Option<SourceFiles>,
  changed: HashSet<String>,
  report: Value,
}

struct Request {
  file: PathBuf,
  source: PathBuf,
  root: PathBuf,
  previous: Arc<Matches>,
  revision_count: usize,
  clip_count: usize,
  generation: u64,
  file_generation: u64,
}

impl Request {
  fn check(&self, mode: Check, mut clips: Vec<Clip>) -> Result<Checked> {
    let db = open(&self.file, false)?;
    let mut links = Matches::new();
    let (files, bytes, hashes) = match_sources(&db, &self.root, &self.source, mode, &mut links)?;
    let mut changed = HashSet::new();
    for (name, link) in &mut links {
      if name.starts_with("image:") {
        continue;
      }
      if let Some(old) = self.previous.get(name) {
        ensure!(
          old.agrees(&link.fingerprints),
          "Conflicting source fingerprints"
        );
        if link.fingerprints.full.is_none() {
          link.fingerprints.full = old.fingerprints.full.clone();
        }
        if old.path == link.path && old.stamp == link.stamp {
          continue;
        }
      }
      changed.insert(name.clone());
    }
    let index = if changed.is_empty() {
      None
    } else {
      for clip in &mut clips {
        if clip.image_sha256.is_none() && changed.contains(&clip.source_file) {
          clip.linked_source = Some(links[&clip.source_file].path.clone());
        }
      }
      Some(SourceFiles::scan(Some(&self.source), &clips))
    };
    let label = if mode == Check::Full { "full" } else { "quick" };
    let mut report = json!({
      "mode":label,"matched":files,"total":files,
      "bytes_read":bytes,"full_hashes":hashes,"status":"verified"
    });
    if !changed.is_empty() {
      report["relinked"] = json!(changed.len());
    }
    Ok(Checked {
      links,
      files: index,
      changed,
      report,
    })
  }

  fn publish(
    &self,
    view: &mut Review,
    mut checked: Checked,
    cx: &mut Context<Review>,
  ) -> Result<Value> {
    if !Arc::ptr_eq(&view.drafts.book.linked, &self.previous) {
      return Ok(json!({"status":"changed"}));
    }
    if let Some(files) = checked.files.take() {
      // Never install an obsolete folder scan over a newer library or a
      // concurrent relink, or reset an in-progress gesture to reload media.
      if view.loading
        || view.thumbnails.generation() != self.file_generation
        || view.library.clips.len() != self.clip_count
      {
        return Ok(json!({"status":"changed"}));
      }
      ensure!(
        !view.files.saving()
          && view.scrub.is_none()
          && !view.tape.dragging()
          && !view.source_viewer_dragging()
          && !view.comparison.active(),
        "Finish the active trim, drag or file save and check media again."
      );
      for name in &checked.changed {
        let link = &checked.links[name];
        ensure!(
          link.stamp.as_ref() == Some(&stamp(&link.path)?),
          "Source changed during verification"
        );
      }
      let mut replacements = HashMap::new();
      for (i, clip) in view.library.clips.iter_mut().enumerate() {
        if clip.image_sha256.is_some() || !checked.changed.contains(&clip.source_file) {
          continue;
        }
        let old = clip.recording_name().to_owned();
        clip.linked_source = Some(checked.links[&clip.source_file].path.clone());
        replacements.insert(old, clip.recording_name().to_owned());
        view.search_index[i] = crate::review::search_text(clip);
      }
      // Another sequence may have had a stale "offline" or "full" badge.
      // Only the sequence we checked can claim a fresh verification.
      for history in view.drafts.book.files.values_mut() {
        if history.verification["status"] != "running"
          && !history.source_names.is_disjoint(&checked.changed)
        {
          history.verification = json!({"status":"changed","total":history.source_names.len()});
        }
      }
      Arc::make_mut(&mut view.drafts.book.linked).extend(checked.links);
      view.refresh_linked_media(files, &replacements, &checked.changed, cx);
    }
    Ok(checked.report)
  }
}

impl Review {
  pub(in crate::review::drafts::cut) fn verify_sources(
    &mut self,
    id: &str,
    check: Check,
    cx: &mut Context<Self>,
  ) -> Result<Value> {
    let p = self.project.as_ref().context("Open a project")?;
    let book = &mut self.drafts.book;
    let history = book.files.get_mut(id).context("Unknown sequence")?;
    ensure!(
      history.verification["status"] != "running",
      "Verification is already running"
    );
    let request = Request {
      file: history.path.clone(),
      root: p.clips_dir.clone(),
      source: p.source_dir.clone(),
      previous: book.linked.clone(),
      revision_count: history.revisions.len(),
      clip_count: self.library.clips.len(),
      generation: self.load_generation,
      file_generation: self.thumbnails.generation(),
    };
    let clips = self.library.clips.clone();
    let name = id.to_owned();
    let label = if check == Check::Full {
      "full"
    } else {
      "quick"
    };
    let task = cx.background_spawn(async move {
      let result = request.check(check, clips);
      (request, result)
    });
    history.verification = json!({"status":"running","mode":label});
    cx.spawn(async move |view, cx| {
      let (request, result) = task.await;
      let _ = view.update(cx, |view, cx| {
        let Some(h) = view.drafts.book.files.get(&name) else {
          return;
        };
        if view.load_generation != request.generation
          || h.path != request.file
          || h.verification["status"] != "running"
        {
          return;
        }
        let status = if h.revisions.len() == request.revision_count {
          result
            .and_then(|checked| request.publish(view, checked, cx))
            .unwrap_or_else(|e| json!({"mode":label,"status":"failed","error":e.to_string()}))
        } else {
          json!({"status":"changed"})
        };
        if let Some(h) = view.drafts.book.files.get_mut(&name) {
          h.verification = status;
        }
        cx.notify();
      });
    })
    .detach();
    cx.notify();
    Ok(history.verification.clone())
  }
}
