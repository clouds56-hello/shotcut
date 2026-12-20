//! Local media decoding and native presentation of rendered frames.
#![deny(unsafe_op_in_unsafe_fn)]
mod surface;
pub use surface::PreviewSurface;
mod display;
pub use display::Display;
mod native;
mod reader;
mod typography;
pub use reader::{FrameTimes, Video};
mod identity;
mod report;
pub use report::{Link, LinkState, MediaFile, MediaReport};
mod sources;
pub use sources::{MediaRoot, Sources, supported_file};
mod mix;
pub use mix::{LevelsReport, MixReport, Mixer, SAMPLE_RATE, Tap};
mod output;
mod writer;
pub use output::{Engine, Movie, export, save_png};
mod playback;
pub use playback::Playback;
