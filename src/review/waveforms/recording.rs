//! Audio for full recordings. A page is aligned to the video track so a
//! moving viewport reuses its neighbors. File indices last until a rescan.
use super::*;
use peaks::{Level, MAX_BINS};
use serde_json::{Value, json};
use std::{cell::RefCell, collections::HashSet, rc::Rc};

const PAGES_PER_VIEW: u64 = 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Page {
  file: usize,
  start: u64,
  end: u64,
}

impl Page {
  pub(super) fn range(self) -> Range<u64> {
    self.start..self.end
  }
}

struct View {
  file: usize,
  visible: Range<u64>,
  pages: Vec<Page>,
}

impl View {
  fn new(file: usize, track: Range<u64>, visible: Range<u64>) -> Self {
    // Short views retain millisecond bins. An arbitrary zoom level needs
    // at most PAGES_PER_VIEW + 1 reads, even for a multi-hour movie.
    let page_ms = (visible.end - visible.start)
      .div_ceil(PAGES_PER_VIEW)
      .max(MAX_BINS)
      .next_power_of_two();
    let origin = visible.start - (visible.start - track.start) % page_ms;
    let pages = (origin..visible.end)
      .step_by(page_ms as usize)
      .map(|start| Page {
        file,
        start,
        end: (start + page_ms).min(track.end),
      })
      .collect();
    Self {
      file,
      visible,
      pages,
    }
  }
}

// With the whole recording fitted, playback only moves the playhead.
// Keep the last horizontal reduction until a page, zoom or width changes.
struct Raster {
  file: usize,
  visible: Range<u64>,
  width: usize,
  columns: Rc<[(usize, Level)]>,
}

#[derive(Default)]
pub(super) struct Cache {
  raster: RefCell<Option<Raster>>,
  pages: HashMap<Page, Audio>,
  absent: HashSet<usize>,
}

impl Cache {
  fn next(&mut self, view: &View, at: u64) -> Option<Page> {
    if self.absent.contains(&view.file) {
      return None;
    }
    let page = view
      .pages
      .iter()
      .copied()
      .filter(|p| !self.pages.contains_key(p))
      .min_by_key(|p| at.abs_diff(at.clamp(p.start, p.end - 1)))?;
    if self.pages.len() >= CAPACITY {
      self.pages.retain(|p, _| view.pages.contains(p));
    }
    Some(page)
  }

  pub(super) fn insert(&mut self, page: Page, result: Audio) {
    self.raster.get_mut().take();
    if matches!(result, Audio::Absent) {
      self.absent.insert(page.file);
    } else {
      self.pages.insert(page, result);
    }
  }

  fn lane(&self, view: View, width: usize, scale: WaveformScale) -> Div {
    let file = view.file;
    let image = self.image(view);
    let mut raster = self.raster.borrow_mut();
    if raster
      .as_ref()
      .is_some_and(|r| r.file != file || r.width != width || r.visible != image.visible)
    {
      *raster = None;
    }
    let raster = raster.get_or_insert_with(|| Raster {
      file,
      visible: image.visible.clone(),
      width,
      columns: image.columns(width).collect(),
    });
    image.lane(scale, raster.columns.clone())
  }

  fn image(&self, view: View) -> Image {
    let visible = view.visible;
    let mut image = Image {
      status: Status::Absent,
      visible,
      ready_ms: 0,
      parts: Vec::new(),
    };
    if self.absent.contains(&view.file) {
      return image;
    }
    let mut failed = false;
    let mut pending = false;
    let mut silent = true;
    for p in view.pages {
      let part = p.start.max(image.visible.start)..p.end.min(image.visible.end);
      match self.pages.get(&p) {
        Some(Audio::Ready(peaks)) => {
          image.ready_ms += part.end - part.start;
          silent = silent && peaks.silent_in(part.clone());
          image.parts.push((part, peaks.clone()));
        }
        Some(_) => failed = true,
        None => pending = true,
      }
    }
    image.status = if pending {
      Status::Reading
    } else if failed {
      Status::Failed
    } else if silent {
      Status::Silent
    } else {
      Status::Ready
    };
    image
  }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum Status {
  Reading,
  Ready,
  Silent,
  Absent,
  Failed,
}

struct Image {
  status: Status,
  visible: Range<u64>,
  ready_ms: u64,
  parts: Vec<(Range<u64>, Arc<Peaks>)>,
}

impl Image {
  fn report(&self) -> Value {
    json!({"status":self.status,"start_ms":self.visible.start,"end_ms":self.visible.end,"ready_ms":self.ready_ms})
  }

  // The screen and agent use the same time grid. A column crossing a
  // page boundary keeps the louder peak and combines energy by duration.
  fn columns(&self, width: usize) -> impl Iterator<Item = (usize, Level)> + '_ {
    let origin = self.visible.start as f64;
    let step = (self.visible.end - self.visible.start) as f64 / width.max(1) as f64;
    let mut first = 0;
    (0..width).filter_map(move |x| {
      let left = origin + step * x as f64;
      let right = origin + step * (x + 1) as f64;
      while first < self.parts.len() && self.parts[first].0.end as f64 <= left {
        first += 1;
      }
      let mut peak = 0;
      let mut energy = 0.;
      let mut weight = 0.;
      for (part, peaks) in &self.parts[first..] {
        if part.start as f64 >= right {
          break;
        }
        let start = left.max(part.start as f64);
        let end = right.min(part.end as f64);
        let level = peaks.source_level(start, end);
        peak = peak.max(level.peak);
        energy += f64::from(level.rms).powi(2) * (end - start);
        weight += end - start;
      }
      (weight > 0.).then(|| {
        (
          x,
          Level {
            peak,
            rms: (energy / weight).sqrt().round() as u16,
          },
        )
      })
    })
  }

  fn lane(self, scale: WaveformScale, columns: Rc<[(usize, Level)]>) -> Div {
    let label = match self.status {
      Status::Reading => Some(format!(
        "Reading audio… {}%",
        100 * u128::from(self.ready_ms) / u128::from(self.visible.end - self.visible.start)
      )),
      Status::Silent => Some("Silent".into()),
      Status::Absent => Some("No audio".into()),
      Status::Failed => Some("Audio unavailable".into()),
      Status::Ready => None,
    };
    let bg = if self.parts.is_empty() {
      0x1a2326
    } else {
      0x14362e
    };
    div()
      .relative()
      .overflow_hidden()
      .flex()
      .items_center()
      .justify_center()
      .bg(rgb(bg))
      .when(!self.parts.is_empty(), |d| {
        d.child(
          canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
              paint_columns(
                columns.iter().copied(),
                Palette::Source,
                scale,
                bounds,
                window,
              );
            },
          )
          .absolute()
          .size_full(),
        )
      })
      .when_some(label, |d, text| {
        d.child(
          div()
            .px_2()
            .text_size(px(10.))
            .text_color(rgb(MUTED))
            .bg(rgb(bg))
            .child(text),
        )
      })
  }
}

impl Review {
  fn audio_view(&self) -> Option<View> {
    if self.waveforms.hidden || self.panels.cinema || !self.snapshot.ready {
      return None;
    }
    let file = self.files.selected_index()?;
    let span = self.file_view_span();
    (span.start < span.end).then(|| {
      View::new(
        file,
        self.snapshot.start_ms..self.snapshot.end_ms,
        span.start..span.end,
      )
    })
  }

  pub(super) fn request_file_audio(&mut self, cx: &mut Context<Self>) {
    let Some(view) = self.audio_view() else {
      self.waveforms.cancel();
      return;
    };
    if let Some(job) = &self.waveforms.job {
      if !matches!(job.target,Target::File(p) if view.pages.contains(&p)) {
        self.waveforms.cancel();
      }
      return;
    }
    let at = self.file_time();
    if let Some(page) = self.waveforms.files.next(&view, at)
      && let Some(asset) = self.player.as_ref().ok().and_then(|p| p.loaded_asset())
    {
      self.start_audio(Target::File(page), move || Ok(asset.into()), cx);
    }
  }

  pub(in crate::review) fn file_audio_lane(&self, width: f32) -> Option<Div> {
    Some(self.waveforms.files.lane(
      self.audio_view()?,
      width.round() as usize,
      self.waveforms.scale,
    ))
  }

  pub(in crate::review) fn file_audio_status(&self) -> Value {
    if !self.files.active() {
      return Value::Null;
    }
    let Some(view) = self.audio_view() else {
      return json!({"status":if self.waveforms.hidden||self.panels.cinema {"hidden"} else {"unavailable"}});
    };
    self.waveforms.files.image(view).report()
  }

  pub(in crate::review) fn file_audio_columns(&self, columns: usize) -> Result<Value, String> {
    if !(1..=512).contains(&columns) {
      return Err("Choose 1 to 512 waveform columns.".into());
    }
    let view = self
      .audio_view()
      .ok_or("Show waveforms in a loaded recording first.")?;
    let image = self.waveforms.files.image(view);
    let mut data = image.report();
    if matches!(image.status, Status::Ready | Status::Silent) {
      let (peak, rms): (Vec<_>, Vec<_>) = image
        .columns(columns)
        .map(|(_, level)| (level.peak, level.rms))
        .unzip();
      data["peak"] = json!(peak);
      data["rms"] = json!(rms);
    }
    Ok(data)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn page_audio(page: Page, level: i16) -> Audio {
    let mut builder = Builder::new(page.range());
    builder.push(media::AudioBuffer {
      start_seconds: page.start as f64 / 1000.,
      sample_rate: 1000.,
      channels: 1,
      samples: &vec![level; (page.end - page.start) as usize],
    });
    Audio::Ready(Arc::new(builder.finish()))
  }

  #[test]
  fn a_long_movie_loads_around_the_playhead_and_reuses_detail_pages() {
    let track = 145..72_000_280;
    let at = 35_123_456;
    let view = View::new(9, track.clone(), track.clone());
    assert!(view.pages.len() <= PAGES_PER_VIEW as usize + 1);
    assert_eq!(view.pages[0].start, track.start);
    assert_eq!(view.pages.last().unwrap().end, track.end);
    let mut c = Cache::default();
    let first = c.next(&view, at).unwrap();
    assert!(first.range().contains(&at));
    let zoom = View::new(9, track.clone(), at - 500..at + 500);
    let here = c.next(&zoom, at).unwrap();
    assert_ne!(first, here);
    assert_eq!(here.end - here.start, MAX_BINS);
    c.insert(here, page_audio(here, 1200));
    let next = View::new(9, track.clone(), here.start + 20..here.end - 10);
    assert_eq!(c.next(&next, at), None);
    assert_eq!(c.image(next).status, Status::Ready);
    let other = View::new(1, track, here.start + 20..here.end - 10);
    assert_eq!(c.image(other).status, Status::Reading);
  }

  #[test]
  fn columns_cross_pages_without_losing_energy_or_inventing_data_in_a_gap() {
    let view = || View::new(5, 200..20_200, 8389..8393);
    let mut c = Cache::default();
    let page = c.next(&view(), 8392).unwrap();
    assert_eq!(page.start, 8392);
    c.insert(page, page_audio(page, 4000));
    let partial = c.image(view());
    assert_eq!(partial.status, Status::Reading);
    assert_eq!(partial.ready_ms, 1);
    assert_eq!(
      partial.columns(4).collect::<Vec<_>>(),
      [(
        3,
        Level {
          peak: 4000,
          rms: 4000
        }
      )]
    );
    let page = c.next(&view(), 8392).unwrap();
    c.insert(page, page_audio(page, 0));
    let complete = c.image(view());
    assert_eq!(complete.status, Status::Ready);
    assert_eq!(complete.ready_ms, 4);
    assert_eq!(
      complete.columns(1).collect::<Vec<_>>(),
      [(
        0,
        Level {
          peak: 4000,
          rms: 2000
        }
      )]
    );
  }

  #[test]
  fn a_missing_track_stops_the_whole_file_and_a_bad_page_stays_local() {
    let mut c = Cache::default();
    let view = || View::new(0, 0..60_000, 0..60_000);
    let page = c.next(&view(), 5).unwrap();
    c.insert(page, Audio::Failed);
    assert!(c.next(&view(), 5).is_some());
    assert_eq!(
      c.image(View::new(0, 0..60_000, 100..1500)).status,
      Status::Failed
    );
    c.insert(page, Audio::Absent);
    assert_eq!(c.next(&view(), 10_000), None);
    assert_eq!(c.image(view()).status, Status::Absent);
  }
}
