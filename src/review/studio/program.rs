//! A Program poster is one output-time sample of the authored cut. Never
//! substitute a source poster, exported movie or temporary monitor filter.
mod disk;
use super::*;
use std::{
  cell::RefCell,
  collections::{HashMap, HashSet},
  rc::Rc,
  sync::{Arc, atomic::AtomicBool},
  time::Instant,
};

const WIDTH: u32 = 320;
// Reading a finished poster should never queue behind an expensive cut.
const RENDERS: usize = 3;
const LOOKUPS: usize = 16;
const CAPACITY: usize = 128;
const RECHECK: Duration = Duration::from_secs(5);

type Image = Arc<gpui::RenderImage>;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Tile {
  at: u64,
  view: View,
}

#[derive(Default)]
pub(super) struct Posters(Rc<RefCell<Cache>>);

#[derive(Default)]
struct Cache {
  cut: Option<Cut>,
  jobs: Jobs,
  images: HashMap<String, (u64, Image)>,
  clock: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Work {
  Lookup,
  Render,
}

#[derive(Default)]
struct Jobs {
  active: HashSet<Tile>,
  renders: usize,
}

impl Jobs {
  // During playback use only existing files. Decode no new source frames
  // and limit background reads so a cold strip cannot starve the monitor.
  fn playing_lookup(&mut self, tile: Tile) -> Option<Work> {
    if self.active.len() >= 2 || !self.active.insert(tile) {
      return None;
    }
    Some(Work::Lookup)
  }

  // Do not queue renders for cards the person might have scrolled past.
  // Each completion lets the next prepaint choose the current visible cards.
  fn start(&mut self, tile: Tile, miss: bool) -> Option<Work> {
    if self.active.contains(&tile) {
      return None;
    }
    let job = if self.renders < RENDERS {
      self.renders += 1;
      Work::Render
    } else if !miss && self.active.len() - self.renders < LOOKUPS {
      Work::Lookup
    } else {
      return None;
    };
    self.active.insert(tile);
    Some(job)
  }

  fn finish(&mut self, tile: Tile, job: Work) {
    self.active.remove(&tile);
    if job == Work::Render {
      self.renders -= 1;
    }
  }
}

struct Cut {
  token: Arc<()>,
  library: u64,
  files: u64,
  plan: Result<Arc<render::Plan>, String>,
  cache_dir: Option<PathBuf>,
  samples: HashMap<Tile, Sample>,
}

struct Sample {
  key: Result<String, String>,
  checked: Instant,
}

impl Cut {
  fn matches(&self, v: &Review) -> bool {
    Arc::ptr_eq(&self.token, v.tape.picture_token())
      && self.library == v.load_generation
      && self.files == v.thumbnails.generation()
  }
}

impl Cache {
  fn sample(&self, v: &Review, tile: Tile) -> Option<&Sample> {
    self
      .cut
      .as_ref()
      .filter(|c| c.matches(v))?
      .samples
      .get(&tile)
  }

  fn picture(&mut self, v: &Review, tile: Tile) -> Option<Result<Image, String>> {
    let key = match self.sample(v, tile)?.key.clone() {
      Err(e) => return Some(Err(e)),
      Ok(key) => key,
    };
    let (used, image) = self.images.get_mut(&key)?;
    self.clock += 1;
    *used = self.clock;
    Some(Ok(image.clone()))
  }

  fn insert(&mut self, key: String, image: Image) -> Option<Image> {
    self.clock += 1;
    if let Some((_, old)) = self.images.insert(key, (self.clock, image)) {
      return Some(old);
    }
    if self.images.len() <= CAPACITY {
      return None;
    }
    let oldest = self.images.iter().min_by_key(|(_, (t, _))| *t)?.0.clone();
    self.images.remove(&oldest).map(|(_, image)| image)
  }
}

fn decode(
  plan: &render::Plan,
  Tile { at, view }: Tile,
  known: HashSet<String>,
  work: Work,
  cache_dir: Option<&std::path::Path>,
) -> Result<(String, Option<Image>), String> {
  let key = plan.preview_key(at, WIDTH, view)?;
  if known.contains(&key) {
    return Ok((key, None));
  }
  let cached = cache_dir.and_then(|dir| disk::load(dir, &key));
  let miss = cached.is_none();
  let frame = if let Some(frame) = cached {
    frame
  } else if work == Work::Lookup {
    return Ok((key, None));
  } else {
    let renderer = render::Renderer::preview(plan, WIDTH)?;
    renderer.paused(at, view, &AtomicBool::new(false))?.0
  };
  if key != plan.preview_key(at, WIDTH, view)? {
    return Err("An input changed while sampling the shot.".into());
  }
  if miss && let Some(dir) = cache_dir {
    disk::store(dir, &key, &frame);
  }
  Ok((key, Some(monitor::display_image(frame)?)))
}

impl Posters {
  #[cfg(feature = "visual-tests")]
  pub(super) fn pending(&self) -> bool {
    !self.0.borrow().jobs.active.is_empty()
  }

  // Run only for prepainted cards. A uniform list measures row zero even
  // if the reviewer is many pages away. Never decode that measurement.
  fn request(&self, v: &Review, tile: Tile, window: &Window, cx: &App) {
    if v.preview.is_none() || v.tape.dragging() || v.scrub.is_some() {
      return;
    }
    let playing = v.transport_rate() != 0.;
    if playing
      && (tile.view != View::Program || v.sequence_timeline_mode() != observer::TimelineMode::Shots)
    {
      return;
    }
    let mut cache = self.0.borrow_mut();
    let recent = cache
      .sample(v, tile)
      .filter(|s| playing || s.checked.elapsed() < RECHECK);
    if let Some(s) = recent
      && s
        .key
        .as_ref()
        .map_or(true, |k| cache.images.contains_key(k))
    {
      return;
    }
    let miss = recent.is_some();
    let work = if playing {
      if miss {
        return;
      }
      cache.jobs.playing_lookup(tile)
    } else {
      cache.jobs.start(tile, miss)
    };
    let Some(work) = work else {
      return;
    };
    if cache.cut.as_ref().is_none_or(|c| !c.matches(v)) {
      cache.cut = Some(Cut {
        token: v.tape.picture_token().clone(),
        library: v.load_generation,
        files: v.thumbnails.generation(),
        plan: v.render_plan(None, false).map(Arc::new),
        cache_dir: v.studio_dir("shot-posters").ok(),
        samples: HashMap::new(),
      });
    }
    let cut = cache.cut.as_ref().unwrap();
    let plan = cut.plan.clone();
    let cache_dir = cut.cache_dir.clone();
    let token = cut.token.clone();
    let epochs = (cut.library, cut.files);
    let known = cache.images.keys().cloned().collect();
    drop(cache);
    let shared = self.0.clone();
    let task = cx.background_spawn(async move {
      decode(plan?.as_ref(), tile, known, work, cache_dir.as_deref())
    });
    window
      .spawn(cx, async move |cx| {
        let result = task.await;
        let _ = cx.update(|window, cx| {
          let mut cache = shared.borrow_mut();
          cache.jobs.finish(tile, work);
          let key = result.map(|(key, frame)| {
            if let Some(image) = frame
              && let Some(old) = cache.insert(key.clone(), image)
            {
              cx.drop_image(old, Some(window));
            }
            key
          });
          // A known miss needs no paint while every render slot is in use.
          let waiting = cache.jobs.renders == RENDERS
            && key.as_ref().is_ok_and(|k| !cache.images.contains_key(k));
          if let Some(cut) = cache.cut.as_mut()
            && Arc::ptr_eq(&cut.token, &token)
            && (cut.library, cut.files) == epochs
          {
            cut.samples.insert(
              tile,
              Sample {
                key,
                checked: Instant::now(),
              },
            );
          }
          if !waiting {
            window.refresh();
          }
        });
      })
      .detach();
  }
}

impl Review {
  pub(in crate::review) fn playing_shot_picture(&self, row: usize) -> Option<Div> {
    if self.monitor_view() != View::Program
      || !self.layer_filter().is_empty()
      || !self.supports_perspectives()
    {
      return None;
    }
    let monitor = self.studio.monitor.as_ref()?;
    if monitor.rate == 0.
      || monitor.pending
      || !self
        .tape
        .timing()
        .dominant_range(row)
        .contains(&monitor.time)
    {
      return None;
    }
    let image = monitor.image.as_ref()?.clone();
    Some(div().size_full().child(fitted_frame(image)))
  }

  // Request the chosen picture before prepainting any neighboring row.
  pub(in crate::review) fn prioritize_shot(&self, at: u64, window: &Window, cx: &App) {
    self.studio.program.request(
      self,
      Tile {
        at,
        view: View::Program,
      },
      window,
      cx,
    )
  }

  // Resolve the requested side even if the other shot dominates the blend.
  // Match the monitor's source color conversion and frame clock exactly.
  pub(super) fn primary_input_picture(
    &self,
    row: usize,
    at: u64,
    window: &Window,
    cx: &App,
  ) -> Option<Result<Image, String>> {
    let sample = self.tape.timing().sample(at as f64);
    let view = View::SourceFollow.for_row(sample, row);
    if view.point(sample).row != row {
      return Some(Err("Shot is outside its source interval.".into()));
    }
    let tile = Tile { at, view };
    let posters = &self.studio.program;
    posters.request(self, tile, window, cx);
    posters.0.borrow_mut().picture(self, tile)
  }

  pub(in crate::review) fn shot_poster(
    &self,
    at: u64,
    view: View,
    editor: &Entity<Self>,
  ) -> (Div, Option<String>) {
    let tile = Tile { at, view };
    let editor = editor.downgrade();
    let token = self.tape.picture_token().clone();
    let picture = self.studio.program.0.borrow_mut().picture(self, tile);
    let base = div()
      .relative()
      .flex()
      .items_center()
      .justify_center()
      .child(
        canvas(
          move |_, window, cx| {
            if let Some(v) = editor.upgrade() {
              let v = v.read(cx);
              if Arc::ptr_eq(&token, v.tape.picture_token()) {
                v.studio.program.request(v, tile, window, cx);
              }
            }
          },
          |_, (), _, _| {},
        )
        .absolute()
        .inset_0(),
      );
    match picture {
      Some(Ok(frame)) => (base.child(fitted_frame(frame)), None),
      Some(Err(e)) => (base.child(Icon::ImageOff.glyph(GOLD)), Some(e)),
      None => (base.child(Icon::Pending.glyph(MUTED)), None),
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn running_shots_read_only_one_copy_of_each_cached_poster_and_yield_to_playback() {
    let tile = |at| Tile {
      at,
      view: View::Program,
    };
    let mut jobs = Jobs::default();
    assert_eq!(jobs.playing_lookup(tile(0)), Some(Work::Lookup));
    assert_eq!(jobs.playing_lookup(tile(0)), None);
    assert_eq!(jobs.playing_lookup(tile(1)), Some(Work::Lookup));
    assert_eq!(jobs.playing_lookup(tile(2)), None);
    assert_eq!(jobs.renders, 0);
    jobs.finish(tile(0), Work::Lookup);
    assert_eq!(jobs.start(tile(0), true), Some(Work::Render));
  }

  #[test]
  fn cached_cards_bypass_busy_renderers_and_misses_wait_for_the_next_paint() {
    let tile = |n: usize| Tile {
      at: n as u64,
      view: View::Program,
    };
    let mut jobs = Jobs::default();
    for i in 0..RENDERS {
      assert_eq!(jobs.start(tile(i), false), Some(Work::Render));
    }
    assert_eq!(jobs.start(tile(0), false), None);
    let cold = tile(RENDERS + LOOKUPS);
    assert_eq!(jobs.start(cold, true), None);
    for i in RENDERS..RENDERS + LOOKUPS {
      assert_eq!(jobs.start(tile(i), false), Some(Work::Lookup));
    }
    assert_eq!(jobs.start(cold, false), None);
    jobs.finish(tile(RENDERS), Work::Lookup);
    assert_eq!(jobs.start(tile(RENDERS), true), None);
    assert_eq!(jobs.start(cold, false), Some(Work::Lookup));
    jobs.finish(tile(0), Work::Render);
    assert_eq!(jobs.start(cold, false), None);
    // Choose a new visible miss. Nothing schedules the scrolled-away card.
    assert_eq!(jobs.start(tile(100), true), Some(Work::Render));
    assert_eq!(jobs.active.len(), RENDERS + LOOKUPS);
    assert_eq!(jobs.renders, RENDERS);
  }
}
