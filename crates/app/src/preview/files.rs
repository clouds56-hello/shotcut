//! File rows are identified by their path within one scan. They never take
//! an ID in the open project, and their surfaces leave with the visible rows.
use super::*;
use review_core::{Edit, Media, MediaKind, Object};
use review_media::{SAMPLE_RATE, Video};

pub enum FileSample {
  Picture(Still, Box<MediaKind>),
  Audio(Vec<f32>, Time),
}

impl FileSample {
  pub(super) fn read(root: &MediaRoot, engine: &mut Engine, path: &str) -> Result<Self> {
    let table = review_media::is_cube_path(std::path::Path::new(path))
      .then(|| root.import(path, true))
      .transpose()?;
    let media = match &table {
      Some(m) => m.media.clone(),
      None => root.inspect(path)?,
    };
    if let MediaKind::Audio { duration } = media {
      // Show a short excerpt, without analyzing the entire soundtrack.
      let count = duration
        .units_ceil(SAMPLE_RATE)?
        .clamp(1, u64::from(SAMPLE_RATE)) as u32;
      let mut reader = Video::open(&root.resolve(path)?)?;
      let samples = reader.audio(0, count)?;
      let bins = samples
        .chunks(samples.len().div_ceil(48).max(1))
        .map(|chunk| {
          chunk
            .iter()
            .flatten()
            .copied()
            .map(f32::abs)
            .fold(0., f32::max)
        })
        .collect();
      return Ok(Self::Audio(bins, duration));
    }
    let id: Id = "file".parse().unwrap();
    let source = Project::default().edit(&[Edit::Create {
      id: id.clone(),
      name: "File".into(),
      object: Object::Media(table.unwrap_or_else(|| Media {
        folder: root.folder_id().cloned(),
        path: path.into(),
        media: media.clone(),
        identity: None,
      })),
    }])?;
    let frame = thumbnail(engine, &source, &Tile::live(id, None), false)?;
    Ok(Self::Picture(frame.image, Box::new(media)))
  }
}

#[derive(Default)]
pub struct FileTiles {
  pub samples: BTreeMap<String, Result<FileSample, String>>,
  pub pending: usize,
  pub(super) epoch: u64,
  window: Vec<String>,
  folder: Option<Id>,
}

impl Preview {
  pub fn file_tiles<'a>(
    &mut self,
    folder: Option<&Id>,
    files: impl Iterator<Item = &'a str> + Clone,
    refresh: bool,
  ) {
    let tiles = &mut self.files;
    let refresh = refresh || tiles.folder.as_ref() != folder;
    if !refresh && tiles.window.iter().map(String::as_str).eq(files.clone()) {
      return;
    }
    tiles.folder = folder.cloned();
    tiles.epoch += 1;
    tiles.window = files.map(str::to_owned).collect();
    tiles
      .samples
      .retain(|path, _| !refresh && tiles.window.binary_search(path).is_ok());
    let todo: VecDeque<_> = tiles
      .window
      .iter()
      .filter(|path| !tiles.samples.contains_key(*path))
      .cloned()
      .collect();
    tiles.pending = todo.len();
    if self
      .tx
      .send(Command::Files(tiles.epoch, todo, folder.cloned()))
      .is_err()
    {
      tiles.pending = 0;
    }
  }
}
