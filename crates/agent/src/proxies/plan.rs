use super::*;

type Requests = BTreeMap<Id, BTreeMap<Id, Vec<SampleWindow>>>;

pub(super) struct Selection {
  pub plan: ProxyPlan,
  pub originals: BTreeMap<Id, SourceIdentity>,
  pub damaged: BTreeSet<Uuid>,
}

fn requests(project: &Project, ids: &[Id]) -> Result<Requests> {
  if ids.is_empty() {
    return Err(Error::Invalid("select at least one clip or shot"));
  }
  let mut requests = Requests::new();
  for id in ids.iter().collect::<BTreeSet<_>>() {
    for (media, windows) in project.video_windows(id)? {
      requests
        .entry(media)
        .or_default()
        .insert(id.clone(), windows);
    }
  }
  Ok(requests)
}

fn source<'a>(
  project: &'a Project,
  root: &MediaRoot,
  id: &Id,
) -> anyhow::Result<(&'a review_core::Media, MediaRoot)> {
  let Object::Media(media) = &project.get(id)?.object else {
    anyhow::bail!("expected a recording")
  };
  Ok((media, root.select(media.folder.as_ref())))
}

pub(super) fn verify(
  project: &Project,
  root: &MediaRoot,
  originals: &BTreeMap<Id, SourceIdentity>,
) -> anyhow::Result<()> {
  for (id, original) in originals {
    let (media, directory) = source(project, root, id)?;
    ensure!(
      *original == directory.read_identity(&media.path, false)?,
      "Recording changed. Prepare the selection again."
    );
  }
  Ok(())
}

fn touches(a: SampleWindow, b: SampleWindow) -> bool {
  a.contains(b.start) || b.contains(a.start)
}

// Walk left to right, preferring the cached piece reaching farthest.
// A right-hand hold can be the only remaining instant after a trim.
fn cover(mut window: SampleWindow, media: &Id, owner: &Id, choices: &mut Vec<ProxyTask>) {
  loop {
    if let Some(best) = choices
      .iter_mut()
      .filter(|c| c.window.contains(window.start))
      .max_by_key(|c| (c.window.end, c.window.includes_end))
    {
      if best.window.covers(window) || best.window.end > window.start {
        best.owners.insert(owner.clone());
      }
      if best.window.covers(window) {
        break;
      }
      if best.window.end > window.start {
        window.start = best.window.end;
        continue;
      }
    }
    let next = choices
      .iter()
      .map(|c| c.window.start)
      .filter(|start| *start > window.start && window.contains(*start))
      .min();
    let piece = SampleWindow {
      start: window.start,
      end: next.unwrap_or(window.end),
      includes_end: next.is_none() && window.includes_end,
    };
    choices.push(ProxyTask {
      media: media.clone(),
      window: piece,
      owners: BTreeSet::from([owner.clone()]),
      reuse: false,
      movie: Uuid::new_v4(),
    });
    if let Some(start) = next {
      window.start = start;
    } else {
      break;
    }
  }
}

impl ProxyStore {
  pub(super) fn plan(&self, project: &Project, root: &MediaRoot, ids: &[Id]) -> Result<Selection> {
    let requests = requests(project, ids)?;
    let manifest = self.read()?;
    let mut plan = ProxyPlan {
      generation: manifest.generation,
      tasks: vec![],
      skipped: BTreeMap::new(),
    };
    let mut originals = BTreeMap::new();
    let mut damaged = BTreeSet::new();
    for (id, owners) in requests {
      let (media, directory) = source(project, root, &id)?;
      let identity = directory.read_identity(&media.path, false)?;
      if let Some(expected) = &media.identity
        && (expected.bytes != identity.bytes || expected.sample_sha256 != identity.sample_sha256)
      {
        return Err(Error::Invalid("recording changed since import"));
      }
      let reader = directory.open_video(&media.path)?;
      if reader.kind()? != media.media {
        return Err(Error::Invalid("recording format changed"));
      }
      if !reader.proxy_eligible() {
        plan.skipped.insert(
          id,
          "Requires opaque progressive 8-bit SDR H.264 or HEVC".into(),
        );
        continue;
      }
      let mut combined = owners.values().flatten().copied().collect::<Vec<_>>();
      SampleWindow::merge(&mut combined);
      let mut choices = vec![];
      for (&movie, record) in &manifest.movies {
        let index = &record.index;
        if index.media != id
          || index.source != identity
          || index.original != media.media
          || !combined.iter().any(|w| touches(*w, index.window))
        {
          continue;
        }
        if self.present(movie) != Some(index.movie.bytes)
          || file_identity(&self.movie(movie), false).ok().as_ref() != Some(&index.movie)
        {
          damaged.insert(movie);
          continue;
        }
        choices.push(ProxyTask {
          media: id.clone(),
          window: index.window,
          owners: BTreeSet::new(),
          reuse: true,
          movie,
        });
      }
      // Keep adjacent selections independently removable. Within one
      // request, cover the widest of equal-start trims first. Later
      // trims can reuse those samples with their own ownership.
      let mut requests = owners
        .iter()
        .flat_map(|(owner, windows)| windows.iter().map(move |w| (owner, *w)))
        .collect::<Vec<_>>();
      requests.sort_by_key(|(_, w)| (w.start, std::cmp::Reverse(w.end), !w.includes_end));
      for (owner, window) in requests {
        cover(window, &id, owner, &mut choices);
      }
      plan
        .tasks
        .extend(choices.into_iter().filter(|item| !item.owners.is_empty()));
      originals.insert(id, identity);
    }
    plan
      .tasks
      .sort_by(|a, b| (&a.media, a.window).cmp(&(&b.media, b.window)));
    Ok(Selection {
      plan,
      originals,
      damaged,
    })
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn adjacent_selections_do_not_hold_each_others_storage() {
    let id = |s: &str| s.parse::<Id>().unwrap();
    let media = id("media");
    let trim = |a, b, includes_end| SampleWindow {
      start: Time::millis(a),
      end: Time::millis(b),
      includes_end,
    };
    let mut tasks = vec![];
    for (owner, window) in [
      ("one", trim(0, 1000, false)),
      ("two", trim(1000, 2000, false)),
      ("cross", trim(950, 1100, false)),
      ("hold", trim(2000, 2000, true)),
      ("end", trim(1500, 2000, true)),
    ] {
      cover(window, &media, &id(owner), &mut tasks);
    }
    assert_eq!(tasks.len(), 3);
    assert_eq!(tasks[0].owners, BTreeSet::from([id("one"), id("cross")]));
    assert_eq!(
      tasks[1].owners,
      BTreeSet::from([id("two"), id("cross"), id("end")])
    );
    assert_eq!(tasks[2].owners, BTreeSet::from([id("hold"), id("end")]));
    assert_eq!(tasks[2].window, trim(2000, 2000, true));
  }
}
