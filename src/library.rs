mod create;
mod files;
pub(crate) mod inputs;
pub(crate) mod storage;
pub(crate) use files::{FileMarker, SourceFile, SourceFiles};

use serde::{Deserialize, Serialize};
use std::{
  collections::HashSet,
  fs, io,
  path::{Component, Path, PathBuf},
};

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Clip {
  #[serde(skip)]
  pub metadata_path: PathBuf,
  #[serde(skip)]
  pub linked_source: Option<PathBuf>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub image_sha256: Option<String>,
  pub schema_version: u32,
  pub source_collection: String,
  pub segment_id: String,
  pub source_file: String,
  pub start_ms: u64,
  pub end_ms: u64,
  pub description: String,
  #[serde(default)]
  pub time_points: Vec<TimePoint>,
  pub image_quality: Option<ImageQuality>,
  #[serde(default)]
  pub used_in: Vec<String>,
  pub editorial_note: Option<String>,
  pub framing: Option<Framing>,
  #[serde(default, skip_serializing)]
  pub recommended_camera_path: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TimePoint {
  pub time_ms: u64,
  pub end_ms: Option<u64>,
  pub description: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ImageQuality {
  pub score: u8,
  pub reason: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Framing {
  pub rotation_degrees: Option<i16>,
  pub landscape_crop: Option<Crop>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Crop {
  pub x: u32,
  pub y: u32,
  pub width: u32,
  pub height: u32,
}

pub struct Library {
  pub clips: Vec<Clip>,
  pub errors: Vec<ClipReadError>,
}

pub struct ClipReadError {
  pub file: String,
  pub message: String,
}

pub fn load(directory: &Path) -> io::Result<Library> {
  let mut library = Library {
    clips: Vec::new(),
    errors: Vec::new(),
  };
  let mut files = Vec::new();
  for entry in fs::read_dir(directory)? {
    match entry {
      Ok(entry) => {
        let path = entry.path();
        if path
          .extension()
          .is_some_and(|extension| extension.eq_ignore_ascii_case("json"))
        {
          files.push(entry);
        }
      }
      Err(error) => library.errors.push(ClipReadError {
        file: String::new(),
        message: error.to_string(),
      }),
    }
  }
  files.sort_by_key(|entry| entry.file_name());

  let mut seen = HashSet::new();
  for entry in files {
    let file = entry.file_name().to_string_lossy().into_owned();
    let clip = read_clip(&entry).and_then(|clip| {
      if seen.insert(clip.segment_id.clone()) {
        Ok(clip)
      } else {
        Err(format!("Duplicate segment ID: {}.", clip.segment_id))
      }
    });
    match clip {
      Ok(clip) => library.clips.push(clip),
      Err(message) => library.errors.push(ClipReadError { file, message }),
    }
  }
  library.clips.sort_by(|left, right| {
    (&left.source_file, left.start_ms, &left.segment_id).cmp(&(
      &right.source_file,
      right.start_ms,
      &right.segment_id,
    ))
  });
  Ok(library)
}

fn read_clip(entry: &fs::DirEntry) -> Result<Clip, String> {
  if !entry
    .file_type()
    .map_err(|error| error.to_string())?
    .is_file()
  {
    return Err("A clip JSON must be a regular file.".into());
  }
  let metadata_path = entry.path();
  let data = fs::read(&metadata_path).map_err(|error| error.to_string())?;
  let mut clip: Clip = serde_json::from_slice(&data).map_err(|error| error.to_string())?;
  clip.validate()?;
  if let Some(hash) = &clip.image_sha256 {
    clip.linked_source = Some(inputs::movie_path(metadata_path.parent().unwrap(), hash)?);
  }
  clip.metadata_path = metadata_path;
  Ok(clip)
}

impl Clip {
  /// Earlier photo imports wrote a fixed middle score before any review.
  /// Recognize only that exact placeholder and preserve the saved metadata.
  pub(crate) fn reviewed_quality(&self) -> Option<&ImageQuality> {
    self.image_quality.as_ref().filter(|quality| {
      !(self.image_sha256.is_some()
        && quality.score == 3
        && quality.reason == "Imported still, pending review.")
    })
  }

  pub fn source_basename(&self) -> Result<&Path, String> {
    let name = Path::new(&self.source_file);
    let mut components = name.components();
    if self.source_file.contains(['/', '\\', ':', '\0'])
      || !matches!(components.next(), Some(Component::Normal(_)))
      || components.next().is_some()
    {
      return Err("source_file must be a filename without directory components.".into());
    }
    Ok(name)
  }

  pub fn media_path(&self, root: &Path) -> Result<PathBuf, String> {
    if self.image_sha256.is_some() && self.linked_source.is_none() {
      return Err("The still image has no local playback copy.".into());
    }
    Ok(
      self
        .linked_source
        .clone()
        .unwrap_or(root.join(self.source_basename()?)),
    )
  }

  pub(crate) fn validate(&self) -> Result<(), String> {
    if self.schema_version != 1 {
      return Err(format!(
        "Unsupported clip schema version {}.",
        self.schema_version
      ));
    }
    if self.segment_id.trim().is_empty() || self.source_collection.trim().is_empty() {
      return Err("The segment ID and source collection must be non-empty.".into());
    }
    self.source_basename()?;
    if let Some(hash) = &self.image_sha256
      && (!storage::valid_digest(hash) || self.start_ms != 0 || self.end_ms != inputs::HOLD_MS)
    {
      return Err("Invalid still image reference or source range.".into());
    }
    if self.start_ms >= self.end_ms {
      return Err("The clip end must be later than its start.".into());
    }
    if self.description.trim().is_empty() {
      return Err("The clip description must be non-empty.".into());
    }
    if let Some(quality) = &self.image_quality {
      if quality.reason.trim().is_empty() {
        return Err("The image quality reason must be non-empty.".into());
      }
      if !(1..=5).contains(&quality.score) {
        return Err("The image quality score must be an integer from 1 through 5.".into());
      }
    } else if self.image_sha256.is_none() {
      return Err("A video clip requires an image quality score and reason.".into());
    }
    for point in &self.time_points {
      if point.time_ms < self.start_ms || point.time_ms >= self.end_ms {
        return Err(format!(
          "Time point at {} ms is outside the clip range.",
          point.time_ms
        ));
      }
      if point
        .end_ms
        .is_some_and(|end| end <= point.time_ms || end > self.end_ms)
      {
        return Err(format!(
          "Time point at {} ms has an invalid end time.",
          point.time_ms
        ));
      }
      if point.description.trim().is_empty() {
        return Err(format!(
          "Time point at {} ms has an empty description.",
          point.time_ms
        ));
      }
    }
    if self
      .framing
      .as_ref()
      .and_then(|framing| framing.landscape_crop.as_ref())
      .is_some_and(|crop| crop.width == 0 || crop.height == 0)
    {
      return Err("Crop width and height must be positive.".into());
    }
    Ok(())
  }
}

pub fn format_time(ms: u64) -> String {
  let hours = ms / 3_600_000;
  let minutes = ms / 60_000 % 60;
  let seconds = ms / 1_000 % 60;
  let fraction = ms % 1_000;
  if hours == 0 {
    format!("{minutes:02}:{seconds:02}.{fraction:03}")
  } else {
    format!("{hours}:{minutes:02}:{seconds:02}.{fraction:03}")
  }
}
