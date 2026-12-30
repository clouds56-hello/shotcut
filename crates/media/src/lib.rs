//! Granted media decoding and native presentation of rendered frames.
#![deny(unsafe_op_in_unsafe_fn)]
mod cube;
pub use cube::supported as is_cube_path;
mod memory;
#[cfg_attr(windows, path = "windows/surface.rs")]
mod surface;
pub use memory::{Memory, process_memory};
pub use surface::{MonitorTarget, PreviewSurface};
mod display;
pub use display::{Display, MonitorStyle, PresentationCost};
mod native;
mod panorama;
mod reader;
mod typography;
pub use reader::{FrameTimes, ReaderCost, Video};
mod follow;
pub use follow::{analyze_panorama, reconnect_panorama};
mod frames;
pub use frames::{FrameCost, FrameFailure, FrameRange, FrameRun};
mod pending;
pub use pending::PendingMedia;
mod identity;
pub use identity::file_identity;
mod location;
pub use location::{allowed_source_folder, folder_name, is_network_folder};
#[cfg(windows)]
pub use location::{network_folder, smb_folder};
pub use review_storage::{Address as RemoteAddress, PendingStat as QueuedLookup};
mod report;
pub use report::{Link, LinkState, MediaFile, MediaReport};
mod proxy;
pub use proxy::{PROXY_EDGE, PreviewInputs, ProxyEncoder, ProxyFile, ProxyFiles, ProxyIndex};
mod sources;
pub use sources::{
  MediaRoot, MissingOriginal, Preparation, PreparedVideo, SourceCost, Sources, VideoSample,
  supported_file,
};
mod mix;
pub use mix::{LevelsReport, MixReport, Mixer, SAMPLE_RATE, Tap};
mod output;
mod writer;
pub use output::{
  Engine, Measurement, Movie, PreparedMovie, encode, export, preview_size, save_png,
};
mod playback;
pub use playback::Playback;
