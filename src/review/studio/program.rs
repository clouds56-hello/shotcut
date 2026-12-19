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
const WORKERS: usize = 2;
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
  loading: HashSet<Tile>,
  images: HashMap<String, (u64, Image)>,
  clock: u64,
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
    !self.0.borrow().loading.is_empty()
  }

  // Run only for prepainted cards. A uniform list measures row zero even
  // if the reviewer is many pages away. Never decode that measurement.
  fn request(&self, v: &Review, tile: Tile, window: &Window, cx: &App) {
    if v.preview.is_none() || v.transport_rate() != 0. || v.tape.dragging() || v.scrub.is_some() {
      return;
    }
    let mut cache = self.0.borrow_mut();
    if cache.loading.len() >= WORKERS || cache.loading.contains(&tile) {
      return;
    }
    if let Some(s) = cache.sample(v, tile)
      && s.checked.elapsed() < RECHECK
      && s
        .key
        .as_ref()
        .map_or(true, |k| cache.images.contains_key(k))
    {
      return;
    }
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
    cache.loading.insert(tile);
    drop(cache);
    let shared = self.0.clone();
    let task =
      cx.background_spawn(async move { decode(plan?.as_ref(), tile, known, cache_dir.as_deref()) });
    window
      .spawn(cx, async move |cx| {
        let result = task.await;
        let _ = cx.update(|window, cx| {
          let mut cache = shared.borrow_mut();
          cache.loading.remove(&tile);
          let key = result.map(|(key, frame)| {
            if let Some(image) = frame
              && let Some(old) = cache.insert(key.clone(), image)
            {
              cx.drop_image(old, Some(window));
            }
            key
          });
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
          window.refresh();
        });
      })
      .detach();
  }
}

impl Review {
  // Request the chosen picture before prepainting any neighboring row.
  pub(super) fn prioritize_shot(&self, at: u64, window: &Window, cx: &App) {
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
