//! A numbered group is a suggestion until the user chooses to interpret it
//! as one moving picture. A folder refresh must never fall back to importing
//! hundreds of stills if a frame disappears.
use super::*;
use review_core::{NumberedPng, Time};
use review_media::{FrameRange, FrameRun};

#[derive(Clone, Debug, Serialize)]
pub struct RenderChoice {
  pub run: FrameRun,
  pub folder: Option<Id>,
  pub step: Option<Time>,
}

impl RenderChoice {
  fn members(&self) -> impl Iterator<Item = (Option<Id>, String)> + '_ {
    let name = NumberedPng::parse(&self.run.path).expect("numbered PNG");
    (0..self.run.count).map(move |i| {
      (
        self.folder.clone(),
        name.member(i).expect("contiguous PNG range"),
      )
    })
  }

  fn includes(&self, first: &str) -> bool {
    let Some(start) = NumberedPng::parse(&self.run.path) else {
      return false;
    };
    let index = NumberedPng::parse(first)
      .and_then(|name| name.number(0))
      .and_then(|n| n.checked_sub(start.number(0)?))
      .and_then(|n| usize::try_from(n).ok());
    index.is_some_and(|i| i < self.run.count && start.member(i).as_deref() == Some(first))
  }

  fn overlaps(&self, next: &Self) -> bool {
    self.folder == next.folder && (self.includes(&next.run.path) || next.includes(&self.run.path))
  }

  pub fn summary(&self) -> String {
    let name = NumberedPng::parse(&self.run.path).expect("numbered PNG");
    format!(
      "#{}–{} · {} PNGs",
      name.number(0).unwrap(),
      name.number(self.run.count - 1).unwrap(),
      self.run.count
    )
  }

  fn item(&self) -> Result<ImportItem> {
    let frame_duration = self.step.context("Choose an input frame rate")?;
    let name = NumberedPng::parse(&self.run.path)
      .context("Missing start frame")?
      .label();
    let name = if name.is_empty() {
      Path::new(&self.run.path)
        .parent()
        .and_then(Path::file_name)
        .and_then(|p| p.to_str())
        .unwrap_or("PNG render")
    } else {
      name
    };
    Ok(ImportItem {
      id: format!("media-{}", Uuid::new_v4())
        .parse()
        .expect("valid media ID"),
      name: name.to_owned(),
      path: self.run.path.clone(),
      folder: self.folder.clone(),
      frames: Some(FrameRange {
        count: self.run.count,
        frame_duration,
      }),
    })
  }

  pub fn neighbor(&self, project: Time, higher: bool) -> Option<Time> {
    let step = self.step?;
    let steps = [
      (1, 8),
      (1, 10),
      (1, 12),
      (1, 15),
      (1001, 24000),
      (1, 24),
      (1, 25),
      (1001, 30000),
      (1, 30),
      (1, 48),
      (1, 50),
      (1001, 60000),
      (1, 60),
      (1, 120),
    ]
    .into_iter()
    .map(|(n, d)| Time::new(n, d).expect("positive cadence"))
    .chain(std::iter::once(project))
    .filter(|&s| s != Time::ZERO);
    if higher {
      steps.filter(|&s| s < step).max()
    } else {
      steps.filter(|&s| s > step).min()
    }
  }
}

impl MediaFiles {
  fn render_selection(&self) -> Option<RenderChoice> {
    let (folder, _) = self.selected.first()?;
    if self.selected.len() < 2 || !self.selected.iter().all(|(id, _)| id == folder) {
      return None;
    }
    let run = FrameRun::selected(self.selected.iter().map(|(_, path)| path.as_str()))?;
    Some(RenderChoice {
      run,
      folder: folder.clone(),
      step: None,
    })
  }

  pub(super) fn changed_selection(&mut self) {
    let next = self.render_selection();
    let Some(current) = self.render.as_ref().filter(|r| r.step.is_some()) else {
      self.render = next;
      return;
    };
    if self.selected.is_empty() {
      self.render = None;
    } else if let Some(mut range) = next
      && current.overlaps(&range)
    {
      // Trimming or extending an end changes duration, never cadence.
      range.step = current.step;
      self.render = Some(range);
    } else {
      // Gaps and unrelated files cannot implicitly turn one animated
      // asset into a potentially very large batch of individual images.
      self.selected = current.members().collect();
      self.notice = Some("Range kept. Turn off One render to split it.".into());
      return;
    }
    self.notice = None;
  }

  pub(super) fn refreshed_selection(&mut self) {
    let next = self.render_selection();
    let Some(current) = self.render.as_ref().filter(|r| r.step.is_some()) else {
      self.render = next;
      return;
    };
    if !next
      .as_ref()
      .is_some_and(|r| r.folder == current.folder && r.run == current.run)
    {
      // A disk change must never be interpreted as a deliberate trim.
      self.clear_selection();
      self.notice = Some("Frame range changed. Select the new range before importing.".into());
    }
  }

  pub fn clear_selection(&mut self) {
    self.selected.clear();
    self.render = None;
    self.notice = None;
  }

  pub fn choose_run(&mut self, run: &FrameRun, step: Time) {
    if self.progress().is_some()
      || !self.selected.is_empty()
      || !self.query.is_empty()
      || !self.listing.report.frame_runs.contains(run)
    {
      return;
    }
    let choice = RenderChoice {
      run: run.clone(),
      folder: self.folder_id.clone(),
      step: Some(step),
    };
    self.selected.extend(choice.members());
    self.notice = None;
    self.render = Some(choice);
  }

  pub fn interpret(&mut self, step: Option<Time>) {
    if self.progress().is_none()
      && let Some(choice) = self.render.as_mut()
    {
      choice.step = step;
      self.notice = None;
    }
  }

  pub(super) fn selected_render(&self) -> Result<Option<ImportItem>> {
    let Some(render) = &self.render else {
      return Ok(None);
    };
    if render.step.is_none() {
      return Ok(None);
    }
    ensure!(
      self
        .render_selection()
        .is_some_and(|s| s.run == render.run && s.folder == render.folder),
      "The frame range changed. Check the selection again."
    );
    Ok(Some(render.item()?))
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  const FILES: [&str; 5] = [
    "cloud_0098.png",
    "cloud_0099.png",
    "cloud_0100.png",
    "cloud_0101.png",
    "cloud_0102.png",
  ];
  fn grouped() -> MediaFiles {
    let mut files = MediaFiles::default();
    files.selected.extend(FILES.map(|name| (None, name.into())));
    files.changed_selection();
    files.interpret(Some(Time::new(1001, 24000).unwrap()));
    files
  }

  #[test]
  fn trimming_preserves_the_chosen_rate_and_rejects_gaps() {
    let mut files = grouped();
    let rate = files.render.as_ref().unwrap().step;
    files.select(FILES[0].into());
    files.select(FILES[4].into());
    let range = files.render.as_ref().unwrap();
    assert_eq!(range.step, rate);
    assert_eq!(range.run.path, FILES[1]);
    assert_eq!(range.run.last, FILES[3]);
    let expected = files.selected.clone();
    for invalid in [FILES[2], "forest_0101.png", "music.wav", "cloud_0107.png"] {
      files.select(invalid.into());
      assert_eq!(files.selected, expected);
      assert_eq!(files.render.as_ref().unwrap().step, rate);
      assert!(files.notice.is_some());
    }
    files.select(FILES[0].into());
    assert!(files.notice.is_none());
    assert_eq!(files.render.as_ref().unwrap().step, rate);
    assert_eq!(files.render.as_ref().unwrap().run.count, 4);
    files.interpret(None);
    files.select(FILES[2].into());
    assert_eq!(files.selected.len(), 3);
    assert!(files.render.is_none());
  }

  #[test]
  fn refresh_cannot_implicitly_shorten_or_split_a_pass() {
    for missing in FILES {
      let mut files = grouped();
      let rate = files.render.as_ref().unwrap().step;
      files.refreshed_selection();
      assert_eq!(files.render.as_ref().unwrap().step, rate);
      files.selected.remove(&(None, missing.to_owned()));
      files.refreshed_selection();
      assert!(files.selected.is_empty());
      assert!(files.render.is_none());
      assert!(files.notice.as_deref().unwrap().contains("changed"));
    }
  }

  #[test]
  fn another_folder_needs_a_deliberate_selection() {
    let mut files = grouped();
    let folder: Id = "other".parse().unwrap();
    files.selected = FILES.map(|s| (Some(folder.clone()), s.to_owned())).into();
    files.changed_selection();
    assert!(files.selected.iter().all(|(id, _)| id.is_none()));
    files.selected.clear();
    files.changed_selection();
    assert!(files.render.is_none());
    assert!(files.selected.is_empty());
  }
}
