//! The editing model and deterministic evaluation. No file, window or device access.
#![forbid(unsafe_code)]

mod clock;
mod color;
mod edit;
mod evaluate;
mod finishing;
mod frames;
mod framing;
mod model;
mod motion;
mod occurrence;
mod optics;
mod panorama;
mod reconcile;
mod retime;
mod rig;
mod schedule;
mod search;
mod sound;
mod spatial;
mod validate;
mod windows;

pub use clock::{Span, Time, TimeError};
pub use color::*;
pub use edit::{Change, Edit};
pub use evaluate::*;
pub use finishing::*;
pub use frames::*;
pub use framing::*;
pub use model::*;
pub use motion::*;
pub use occurrence::*;
pub use optics::*;
pub use panorama::*;
pub use reconcile::*;
pub use retime::*;
pub use rig::*;
pub use schedule::*;
pub use search::*;
pub use sound::*;
pub use spatial::*;
pub use windows::{InputOccurrence, SampleWindow};

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum Error {
  #[error(transparent)]
  Time(#[from] TimeError),
  #[error("missing object '{0}'")]
  Missing(Id),
  #[error("object '{id}': {message}")]
  Invalid { id: Id, message: String },
  #[error("dependency cycle: {0}")]
  Cycle(String),
  #[error("empty edit batch")]
  Empty,
  #[error("edit batch produced no changes")]
  Unchanged,
}

fn invalid(id: &Id, message: impl Into<String>) -> Error {
  Error::Invalid {
    id: id.clone(),
    message: message.into(),
  }
}
