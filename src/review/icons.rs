//! One set of monochrome toolbar glyphs on a 20-point grid. GPUI caches
//! the inline SVGs by content, including in an unbundled development build.
use super::*;
use crate::decisions::Decision;

#[derive(Clone, Copy)]
pub(super) enum Icon {
  Layers,
  Scene,
  Inset,
  Shot,
  PickLayer,
  MoveLayer,
  Mesh,
  MotionLibrary,
  PanelLeft,
  PanelBottom,
  Assets,
  Image,
  Import,
  InsertBefore,
  InsertAfter,
  Pause,
  HoldFrame,
  Play,
  PanelRight,
  History,
  Branch,
  NewBranch,
  VerifyQuick,
  VerifyFull,
  Cinema,
  Refresh,
  Reset,
  Stop,
  PlayRange,
  PlayAround,
  Jog,
  PlayCut,
  Timelines,
  Original,
  Hidden,
  Skim,
  SourceTape,
  ClearFilters,
  Filter,
  Locate,
  SortAscending,
  SortDescending,
  Ascending,
  Descending,
  MarkRange,
  Duration,
  PreviewMarks,
  PreloadIndicators,
  NewClip,
  Waveform,
  Continuity,
  VideoFade,
  RenderShot,
  Outputs,
  OpenVersion,
  Undo,
  Redo,
  Volume,
  Mixer,
  Flag(Decision),
  Back,
  Previous,
  Next,
  Muted,
  Loop,
  Compare,
  LastSharedFrame,
  DualViewer,
  Keyboard,
  WipeVertical,
  WipeHorizontal,
  Swap,
  GripVertical,
  GripHorizontal,
  CollapseVertical,
  Sliders,
  Filmstrip,
  TimelineOptions,
  Magnet,
  HeadTail,
  ClipLabels,
  Grid,
  List,
  EditIndex,
  Reuse,
  Transition,
  Overlap,
  StartOnCut,
  CenterOnCut,
  Trim,
  EndOnCut,
  Cut,
  FadeBlack,
  Whip,
  Defocus,
  ViewerTools,
  GuideVisibility,
  Thirds,
  Crosshair,
  HighlightPart,
  FindPart,
  Surface,
  SoloPart,
  ActionSafe,
  TitleSafe,
  ZoomIn,
  ZoomFrames,
  FrameArtwork,
  Dark,
  Light,
  Checkerboard,
  Alpha,
  PlayheadLeft,
  PlayheadRight,
  FixedPlayhead,
  ZoomOut,
  Fit,
  RestoreZoom,
  Curves,
  Linear,
  EaseIn,
  EaseOut,
  EaseInOut,
  Crop,
  Speed,
  Notes,
  Edit,
  Add,
  Minus,
  Close,
  Copy,
  Check,
  Save,
  Pending,
  ImageOff,
  Trash,
  PlayFromStart,
  AddMusic,
  Music,
  MusicOff,
  SoloMusic,
  MusicHits,
  VolumeCurve,
  ClipGain,
  VolumeKey,
  DuckMusic,
  MusicStart,
  SyncHit,
  Camera,
  Export,
  Folder,
  Match,
  MatchFile,
  MatchTimeline,
  MarkIn,
  MarkOut,
  MarkerBack,
  Marker,
  MarkerNext,
  Key,
  KeyBack,
  KeyNext,
}

macro_rules! glyph {
  ($path:literal) => {
    concat!(
      r#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20" viewBox="0 0 20 20">"#,
      r#"<path fill="none" stroke="black" stroke-width="1.65" stroke-linejoin="round" stroke-linecap="round" d=""#,
      $path,
      r#""/></svg>"#
    ).as_bytes()
  };
}

impl Icon {
  pub(super) fn glyph(self, color: u32) -> gpui::Svg {
    gpui::svg()
      .data(self.data())
      .size(px(17.))
      .flex_none()
      .text_color(rgb(color))
  }

  fn data(self) -> &'static [u8] {
    match self {
      Self::PanelBottom => glyph!("M2 3h16v14H2z M2 12h16 M5 14.5h10"),
      Self::PanelLeft => glyph!("M2 3h16v14H2z M7 3v14 M4.5 6v8"),
      Self::Assets => glyph!(
        "M9 15H2V4h9 M2 13l4-4 3 3 M17 12V3l-4 1v10 M13 14a2 1.5 0 1 1-4 0 2 1.5 0 1 1 4 0 M17 12a2 1.5 0 1 1-4 0 2 1.5 0 1 1 4 0"
      ),
      Self::ImageOff => glyph!(
        "M2 2l16 16 M5 3h13v12 M15 17H2V5 M2 14l4-4 3 3 1-1 M14 7a1.2 1.2 0 1 1-2.4 0 1.2 1.2 0 1 1 2.4 0"
      ),
      Self::Image => {
        glyph!("M2 3h16v14H2z M2 14l5-5 4 4 3-3 4 4 M14 7a1.2 1.2 0 1 1-2.4 0 1.2 1.2 0 1 1 2.4 0")
      }
      Self::Import => glyph!("M3 12v5h14v-5 M10 2v10 M6 8l4 4 4-4"),
      Self::InsertBefore => glyph!("M11 4h7v12h-7z M2 10h6 M5 7v6"),
      Self::InsertAfter => glyph!("M2 4h7v12H2z M12 10h6 M15 7v6"),
      Self::Play => glyph!("M5 3l11 7-11 7z"),
      Self::Pause => glyph!("M7 4v12 M13 4v12"),
      Self::HoldFrame => glyph!("M2 4h16v12H2z M8 8v4 M12 8v4"),
      Self::PanelRight => glyph!("M2 3h16v14H2z M13 3v14 M15.5 6v8"),
      Self::History => glyph!("M2 4v5h5 M2 9a8 8 0 1 1 1.2 5 M10 5v5l3 2"),
      Self::Branch => glyph!(
        "M5 6v8 M5 14c1-5 10-1 10-8 M7 4a2 2 0 1 1-4 0 2 2 0 1 1 4 0 M7 16a2 2 0 1 1-4 0 2 2 0 1 1 4 0 M17 4a2 2 0 1 1-4 0 2 2 0 1 1 4 0"
      ),
      Self::NewBranch => glyph!(
        "M5 6v8 M5 14c1-5 9-1 9-5 M7 4a2 2 0 1 1-4 0 2 2 0 1 1 4 0 M7 16a2 2 0 1 1-4 0 2 2 0 1 1 4 0 M11 5h6 M14 2v6"
      ),
      Self::VerifyQuick => glyph!("M10 2H3v16h14V8 M13 2l-6 9h4l-1 4 5-8h-4z"),
      Self::VerifyFull => glyph!("M3 2h9l5 5v11H3z M12 2v5h5 M6.5 11.5l2.5 2.5 4.5-5"),
      Self::Cinema => glyph!("M2 7V3h5 M13 3h5v4 M18 13v4h-5 M7 17H2v-4"),
      Self::Keyboard => glyph!(
        "M1.5 4h17v12h-17z M4.5 7h.2 M8 7h.2 M11.6 7h.2 M15.2 7h.2 M4.5 10h.2 M8 10h.2 M11.6 10h.2 M15.2 10h.2 M6.5 13h7"
      ),
      Self::Reset => glyph!("M3 3v5h5 M3 8a7.2 7.2 0 1 1 .6 6"),
      Self::Stop => glyph!("M4 4h12v12H4z"),
      Self::PlayCut => glyph!("M7 4H2v12h5 M13 4h5v12h-5 M8 7l5 3-5 3z M10 2v3 M10 15v3"),
      Self::Timelines => glyph!("M2 4h5v4H2z M10 4h5v4h-5z M2 12h7v4H2z M12 12l3 3 3-3"),
      Self::Hidden => glyph!(
        "M3 3l14 14 M4.6 6.8Q3 8 2 10Q6 16 10 16Q12 16 13.5 15 M7.5 4.5Q14 2 18 10L16 12.5 M7.5 9A3 3 0 0 0 11 12.5"
      ),
      Self::Original => glyph!("M2 10Q10 -2 18 10Q10 22 2 10z M13 10a3 3 0 1 1-6 0 3 3 0 1 1 6 0"),
      Self::SourceTape => glyph!("M2 4h16v12H2z M6 4v12 M14 4v12 M9 8l3 2-3 2z"),
      Self::Locate => {
        glyph!("M10 2v4 M10 14v4 M2 10h4 M14 10h4 M16 10a6 6 0 1 1-12 0 6 6 0 1 1 12 0 M10 10h.1")
      }
      Self::SortAscending => glyph!("M2 4h8 M2 9h6 M2 14h4 M14 17V3 M10 7l4-4 4 4"),
      Self::SortDescending => glyph!("M2 4h8 M2 9h6 M2 14h4 M14 3v14 M10 13l4 4 4-4"),
      Self::Ascending => glyph!("M4 13l6-6 6 6"),
      Self::Descending => glyph!("M4 7l6 6 6-6"),
      Self::ClearFilters => glyph!("M8 15v-4L2 4h16l-4 5 M8 15v2l2-1 M13 12l5 5 M13 17l5-5"),
      Self::Filter => glyph!("M8 11L2 4h16l-6 7v4l-4 2z"),
      Self::NewClip => glyph!("M10 15H3V4h14v6M3 7h14M6 4v3M10 4v3M14 4v3M12 14h6M15 11v6"),
      Self::PreloadIndicators => glyph!("M2 4h4 M9 4h2 M14 4h4 M2 8h16v8H2z M7 8v8 M13 8v8"),
      Self::PreviewMarks => glyph!("M3 7V3h4 M13 3h4v4 M3 13v4h4 M13 13h4v4h-4z M7 10h6"),
      Self::Duration => {
        glyph!("M7.5 2h5 M10 2v2 M16 6l1.5-1.5 M10 7v4l3 1.5 M17 11a7 7 0 1 1-14 0 7 7 0 1 1 14 0")
      }
      Self::MarkRange => glyph!("M6 3H3v14h3 M14 3h3v14h-3 M6 10h8 M6 8v4 M14 8v4"),
      Self::Skim => glyph!("M7 5H2v10h5 M13 5h5v10h-5 M10 2v16 M7 2h6 M5 8l-2 2 2 2 M15 8l2 2-2 2"),
      Self::PlayRange => glyph!("M4 3H2v14h2 M16 3h2v14h-2 M7 5l7 5-7 5z"),
      Self::PlayAround => glyph!("M2 3v5h5 M2 8a8 8 0 1 1 1 6 M8 6.5l5.5 3.5L8 13.5z"),
      Self::Jog => glyph!("M4 7l-3 3 3 3 M7 5v10 M10 4v12 M13 5v10 M16 7l3 3-3 3"),
      Self::VideoFade => glyph!("M2 3h16v14H2z M2 17L16 3 M8 14l7-7 M12 14l3-3"),
      Self::Continuity => glyph!("M1.5 11H6l2.5-8 3.5 14 2-6h4.5"),
      Self::Waveform => glyph!("M2 8v4 M5 5v10 M8 2v16 M11 7v6 M14 4v12 M17 8v4"),
      Self::OpenVersion => glyph!("M9 4H3v13h13v-6 M11 3h6v6 M17 3l-9 9"),
      Self::Outputs => glyph!("M2 2h16v11H2z M8 5l4 2.5L8 10z M2 17h2 M7 17h11"),
      Self::RenderShot => glyph!("M2 3h16v14H2z M8 6l5 4-5 4z"),
      Self::Refresh => glyph!("M17 8a7.2 7.2 0 1 0-.6 6 M17 3v5h-5"),
      Self::Undo => glyph!("M7 3 2 8l5 5 M2 8h9q6 0 6 6v2"),
      Self::Redo => glyph!("M13 3l5 5-5 5 M18 8H9q-6 0-6 6v2"),
      Self::Flag(Decision::Pick) => {
        glyph!("M18 10a8 8 0 1 0-16 0 8 8 0 1 0 16 0 M6 10l2.6 2.6 5.4-5.4")
      }
      Self::Flag(Decision::Maybe) => glyph!(
        "M18 10a8 8 0 1 0-16 0 8 8 0 1 0 16 0 M7.5 7.5a2.5 2.4 0 1 1 4 1.8Q10 10.3 10 11.2 M10 14v.1"
      ),
      Self::Flag(Decision::Reject) => {
        glyph!("M18 10a8 8 0 1 0-16 0 8 8 0 1 0 16 0 M7 7l6 6 M13 7l-6 6")
      }
      Self::Back => glyph!("M2 10h15 M8 4l-6 6 6 6"),
      Self::Previous => glyph!("M12 4l-6 6 6 6"),
      Self::Next => glyph!("M8 4l6 6-6 6"),
      Self::Volume => glyph!("M2 7h3l5-4v14l-5-4H2z M13 7q3 3 0 6 M15.5 4q5.8 6 0 12"),
      Self::Mixer => {
        glyph!("M4 2v8m0 4v4 M2 10h4v4H2z M10 2v3m0 4v9 M8 5h4v4H8z M16 2v10m0 4v2 M14 12h4v4h-4z")
      }
      Self::Muted => glyph!("M2 7h3l5-4v14l-5-4H2z M13.5 7.5l5 5 M13.5 12.5l5-5"),
      Self::Loop => glyph!("M2 9V8q0-3 3-3h12 M14 2l3 3-3 3 M18 11v1q0 3-3 3H3 M6 12l-3 3 3 3"),
      Self::Compare => glyph!("M2 4h16v12H2z M10 2v16 M5 10h2 M13 10h2"),
      Self::LastSharedFrame => {
        glyph!("M2 4h16v4H2z M2 12h9v4H2z M11 2v16 M18 14h-4 M16 12l-2 2 2 2")
      }
      Self::DualViewer => glyph!("M1.5 4.5h7v9h-7z M11.5 4.5h7v9h-7z M3 16h4 M13 16h4"),
      Self::WipeVertical => glyph!("M2 4h16v12H2z M10 2v16 M3 9l4-4 M3 14l6-6 M6 16l3-3"),
      Self::WipeHorizontal => glyph!("M2 4h16v12H2z M1 10h18 M3 8l4-4 M7 9l5-5 M12 9l5-5"),
      Self::Swap => glyph!("M2 6h15l-4-4 M18 14H3l4 4"),
      Self::GripVertical => glyph!("M7 6l-4 4 4 4 M13 6l4 4-4 4"),
      Self::CollapseVertical => glyph!("M6 3l4 4 4-4 M6 17l4-4 4 4"),
      Self::GripHorizontal => glyph!("M6 7l4-4 4 4 M6 13l4 4 4-4"),
      Self::Sliders => glyph!("M2 5h3m4 0h9 M5 3h4v4H5z M2 14h9m4 0h3 M11 12h4v4h-4z"),
      Self::Magnet => glyph!("M3 3h4v8a3 3 0 0 0 6 0V3h4v8a7 7 0 0 1-14 0z M3 7h4 M13 7h4"),
      Self::TimelineOptions => glyph!("M2 3h16v6H2z M6 3v6 M2 12h9v5H2z M14 13l2 2 2-2"),
      Self::HeadTail => glyph!("M2 4h16v12H2z M7 4v12 M13 4v12 M2 12l2-3 3 4 M13 13l2-4 3 4"),
      Self::ClipLabels => glyph!("M2 4h16v12H2z M5 8h10 M5 12h6"),
      Self::Filmstrip => {
        glyph!("M2 3h16v14H2z M2 6h16 M2 14h16 M6 3v3m4-3v3m4-3v3 M6 14v3m4-3v3m4-3v3")
      }
      Self::MoveLayer => {
        glyph!("M10 2v16 M2 10h16 M7 5l3-3 3 3 M7 15l3 3 3-3 M5 7l-3 3 3 3 M15 7l3 3-3 3")
      }
      Self::PickLayer => glyph!("M3 8V3h5 M12 3h5v5 M3 12v5h5 M8 8l9 4-4 1-1 4z M13 13l4 4"),
      Self::Scene => glyph!("M10 1.5L18 6v8l-8 4.5L2 14V6z M2 6l8 4.5L18 6 M10 10.5v8"),
      Self::Inset => glyph!("M2 4h16v12H2z M10 9h6v5h-6z"),
      Self::Shot => glyph!("M2 7V3h4 M14 3h4v4 M18 13v4h-4 M6 17H2v-4 M8 6.5l5 3.5-5 3.5z"),
      Self::Layers => glyph!("M2 6l8-4 8 4-8 4z M2 10l8 4 8-4 M2 14l8 4 8-4"),
      Self::MotionLibrary => glyph!("M2 13V2h11 M5 16V5h11 M8 8h10v10H8z M8 8l10 10 M8 18L18 8"),
      Self::Mesh => {
        glyph!("M3 3L17 5L15 17L4 15Z M10 4L9 16 M3.5 9L16 11 M3 3L9.5 10L15 17 M4 15L9.5 10L17 5")
      }
      Self::Grid => glyph!("M3 3h5v5H3z M12 3h5v5h-5z M3 12h5v5H3z M12 12h5v5h-5z"),
      Self::Trim => glyph!(
        "M7 5a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0 M7 15a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0 M6.6 6.6L17.7 16 M6.6 13.4L17.7 4"
      ),
      Self::Cut => glyph!("M2 5h5v10H2z M13 5h5v10h-5z M10 2v16"),
      Self::FadeBlack => glyph!("M2 5h16v10H2z M2 5l8 10 8-10 M10 6v6 M7 6v3 M13 6v3"),
      Self::Whip => glyph!("M2 5h8 M4 10h14 M2 15h8 M13 5l5 5-5 5"),
      Self::Defocus => glyph!(
        "M10 5a5 5 0 1 0 0 10 5 5 0 0 0 0-10z M10 2a8 8 0 0 1 8 8 M10 18a8 8 0 0 1-8-8 M10 9v2"
      ),
      Self::Transition => glyph!("M2 4h16v12H2z M2 4l16 12 M18 4L2 16"),
      Self::Overlap => glyph!("M1 4h11v8H1z M8 8h11v8H8z"),
      Self::SoloPart => glyph!(
        "M6 2h8q4 0 4 4v8q0 4-4 4H6q-4 0-4-4V6q0-4 4-4z M13 7c-1-2-6-2-6 1 0 3 6 1 6 4 0 3-5 3-6 1"
      ),
      Self::Surface => glyph!("M4 2v9q0 3 3 3h10 M13 10l4 4-4 4"),
      Self::FindPart => {
        glyph!("M15 8.5a6.5 6.5 0 1 0-13 0 6.5 6.5 0 1 0 13 0 M13 13l5 5 M4 10h2l2-5 2 7 1-3h2")
      }
      Self::HighlightPart => glyph!("M5 11l8-9 5 5-9 8z M6 12l-4 4h5l2-2 M11 18h7"),
      Self::StartOnCut => glyph!("M4 2v16 M4 6h14v8H4 M4 6l14 8"),
      Self::CenterOnCut => glyph!("M10 2v16 M2 6h16v8H2z M2 6l16 8"),
      Self::EndOnCut => glyph!("M16 2v16 M16 6H2v8h14 M2 6l14 8"),
      Self::Reuse => glyph!("M2 3h12v3H6v7H2z M6 7h12v10H6z M9 10h6 M9 14h6"),
      Self::EditIndex => {
        glyph!("M4 2v16 M2 5h4 M2 10h4 M2 15h4 M9 4h9v2H9z M9 9h6v2H9z M9 14h8v2H9z")
      }
      Self::List => glyph!("M2 4h1m4 0h11 M2 10h1m4 0h11 M2 16h1m4 0h11"),
      Self::GuideVisibility => glyph!(
        "M2 7V3h4 M14 3h4v4 M2 13v4h4 M14 17h4v-4 M4 10Q10 2 16 10Q10 18 4 10 M11.5 10a1.5 1.5 0 1 0-3 0 1.5 1.5 0 1 0 3 0"
      ),
      Self::Thirds => glyph!("M2 3h16v14H2z M7.33 3v14 M12.67 3v14 M2 7.67h16 M2 12.33h16"),
      Self::Crosshair => {
        glyph!("M2 10h6 M12 10h6 M10 2v6 M10 12v6 M15 10a5 5 0 1 1-10 0 5 5 0 1 1 10 0")
      }
      Self::ActionSafe => glyph!("M2 7V3h5 M13 3h5v4 M2 13v4h5 M13 17h5v-4 M5 6h10v8H5z"),
      Self::TitleSafe => {
        glyph!("M2 7V3h5 M13 3h5v4 M2 13v4h5 M13 17h5v-4 M6 8V6h8v2 M10 6v8 M8 14h4")
      }
      Self::ViewerTools => {
        glyph!("M2 6V3h4 M14 3h4v3 M2 14v3h4 M14 9a5 5 0 1 0-10 0 5 5 0 1 0 10 0 M13 13l5 5")
      }
      Self::ZoomIn => glyph!("M14 8a6 6 0 1 0-12 0 6 6 0 1 0 12 0 M13 13l5 5 M5 8h6 M8 5v6"),
      Self::ZoomOut => glyph!("M14 8a6 6 0 1 0-12 0 6 6 0 1 0 12 0 M13 13l5 5 M5 8h6"),
      Self::Fit => glyph!("M2 4v12 M18 4v12 M5 10h10 M8 7l-3 3 3 3 M12 7l3 3-3 3"),
      Self::RestoreZoom => glyph!("M2 2v5h5 M2 7a6.5 6.5 0 1 1 1 5 M13 13l5 5"),
      Self::ZoomFrames => glyph!("M2 4h16v12H2z M2 7h16 M6 4v3 M10 4v3 M14 4v3 M7 7v9 M13 7v9"),
      Self::FrameArtwork => glyph!("M2 7V3h4 M14 3h4v4 M18 13v4h-4 M6 17H2v-4 M6 7h8v6H6z"),
      Self::Dark => glyph!("M17.7 11A7.8 7.8 0 1 1 9 2.3a6.7 6.7 0 0 0 8.7 8.7Z"),
      Self::Light => glyph!(
        "M14 10a4 4 0 1 1-8 0 4 4 0 1 1 8 0 M10 1v2 M10 17v2 M1 10h2 M17 10h2 M4 4l1 1 M15 15l1 1 M4 16l1-1 M15 5l1-1"
      ),
      Self::Checkerboard => {
        glyph!("M3 3h14v14H3z M3 10h14 M10 3v14 M3 7l4-4 M6 10l4-4 M10 14l4-4 M13 17l4-4")
      }
      Self::Alpha => {
        glyph!("M18 10a8 8 0 1 1-16 0 8 8 0 1 1 16 0 M10 2v16 M7.5 3v14 M5 4v12 M3 7v6")
      }
      Self::PlayheadLeft => glyph!("M2 2h6v3L5 8 2 5z M5 8v10 M18 12H9l3-3 M9 12l3 3"),
      Self::PlayheadRight => glyph!("M12 2h6v3l-3 3-3-3z M15 8v10 M2 12h9l-3-3 M11 12l-3 3"),
      Self::FixedPlayhead => glyph!(
        "M7.5 2.5h5V5L10 7.5 7.5 5Z M10 7.5v10 M1 12h6l-3-3 M7 12l-3 3 M19 12h-6l3-3 M13 12l3 3"
      ),
      Self::Linear => glyph!("M3 17L17 3"),
      Self::EaseIn => glyph!("M3 17Q14 17 17 3"),
      Self::EaseOut => glyph!("M3 17Q6 3 17 3"),
      Self::EaseInOut => glyph!("M3 17C13 17 7 3 17 3"),
      Self::Curves => glyph!("M2 3v14h16 M5 13c8 0 2-9 12-9 M6 11l-2 2 2 2 M15 2l2 2-2 2"),
      Self::Crop => glyph!("M5 2v13h13 M2 5h13v13 M8 12l4-4 M9 8h3v3"),
      Self::Speed => glyph!("M3 16a8 8 0 1 1 14 0H3z M10 13l4-5 M5 10l1 .5 M10 5v1 M15 11l1-.5"),
      Self::Notes => {
        glyph!("M4 3h12q2 0 2 2v7q0 2-2 2H9l-5 4v-4q-2 0-2-2V5q0-2 2-2z M6 7h8 M6 10h5")
      }
      Self::Edit => glyph!("M3 13 14 2l4 4L7 17l-5 1z M11 5l4 4 M3 13l4 4"),
      Self::Add => glyph!("M3 10h14 M10 3v14"),
      Self::Minus => glyph!("M3 10h14"),
      Self::Close => glyph!("M4 4l12 12 M4 16 16 4"),
      Self::Copy => glyph!("M7 7h10v11H7z M3 13H2V2h10v1.5"),
      Self::Check => glyph!("M2.5 10l5 5 10-11"),
      Self::Save => glyph!("M3 2h11l4 4v12H2V2z M6 2v5h7V2 M6 18v-7h8v7"),
      Self::Pending => glyph!("M18 10a8 8 0 1 0-16 0 8 8 0 1 0 16 0 M10 5v5l3 2"),
      Self::Trash => glyph!("M2 5h16 M7 5V2h6v3 M4 5l1 13h10l1-13 M8 9v5 M12 9v5"),
      Self::PlayFromStart => glyph!("M3 3v14 M7 3l11 7-11 7z"),
      Self::AddMusic => {
        glyph!("M12 15V4l5-1v4l-5 1 M12 15a3.2 2.5 0 1 0-6.4 0 3.2 2.5 0 1 0 6.4 0 M2 6h6 M5 3v6")
      }
      Self::Music => glyph!(
        "M7.5 15V5L17 3v10 M7.5 8L17 6 M7.5 15a2.8 2.3 0 1 0-5.6 0 2.8 2.3 0 1 0 5.6 0 M17 13a2.8 2.3 0 1 0-5.6 0 2.8 2.3 0 1 0 5.6 0"
      ),
      Self::MusicOff => {
        glyph!("M10 5l7-2v9 M7.5 10v5a2.8 2.3 0 1 1-5.6 0 2.8 2.3 0 1 1 5.6 0 M2 2l16 16")
      }
      Self::SoloMusic => {
        glyph!("M2 13v-3a8 8 0 0 1 16 0v3 M2 11h4v6H4q-2 0-2-2z M18 11h-4v6h2q2 0 2-2z")
      }
      Self::MusicHits => glyph!("M2 12h3l2-5 3 10 3-7 2 2h3 M5 2h4L7 5z M12 2h4l-2 3z"),
      Self::ClipGain => glyph!("M5 2v8m0 4v4 M2 10h6v4H2z M15 2v4m0 4v8 M12 6h6v4h-6z"),
      Self::VolumeCurve => {
        glyph!("M2 15h2 M8 13l4-6 M16 5h2 M4 15l2-2 2 2-2 2z M12 5l2-2 2 2-2 2z")
      }
      Self::VolumeKey => glyph!("M10 3l7 7-7 7-7-7z"),
      Self::DuckMusic => glyph!("M1 6h3l3 9h6l3-9h3 M10 2v9 M7.5 8.5L10 11l2.5-2.5"),
      Self::MusicStart => glyph!(
        "M2 2h6v3L5 8 2 5z M5 8v10 M14 15V5l4-1v4l-4 1 M14 15a2.8 2.3 0 1 0-5.6 0 2.8 2.3 0 1 0 5.6 0"
      ),
      Self::SyncHit => glyph!("M10 2v16 M2 6h5L4 3 M7 6L4 9 M18 14h-5l3-3 M13 14l3 3"),
      Self::Camera => {
        glyph!("M2 6h4l2-3h4l2 3h4v11H2z M13.2 11a3.2 3.2 0 1 0-6.4 0 3.2 3.2 0 1 0 6.4 0")
      }
      Self::Export => glyph!("M3 12v5h14v-5 M10 13V2 M5 7l5-5 5 5"),
      Self::Folder => glyph!("M2 5V3h6l2 2h7v3 M2 5v12h14l2-9H5l-3 9"),
      Self::MatchTimeline => glyph!("M2 3h9v7H2z M7 13v4h11v-4 M9 10h8 M14 7l3 3-3 3 M12 14v3"),
      Self::MatchFile => glyph!("M4 2h8l4 4v12H4z M12 2v5h4 M8 9l4 2.5L8 14z"),
      Self::Match => glyph!("M3 3h10v4 M3 3v11h4 M12 10H6 M6 10l3-3 M6 10l3 3 M11 13h7v5h-7z"),
      Self::MarkIn => glyph!("M11 3H5v14h6 M6 10h10 M13 7l3 3-3 3"),
      Self::MarkOut => glyph!("M9 3h6v14H9 M14 10H4 M7 7l-3 3 3 3"),
      Self::Key => glyph!("M10 3l6 7-6 7-6-7z"),
      Self::KeyBack => glyph!("M6 5l-4 5 4 5 M13 4l5 6-5 6-5-6z"),
      Self::KeyNext => glyph!("M14 5l4 5-4 5 M7 4l5 6-5 6-5-6z"),
      Self::MarkerBack => glyph!("M6 5l-4 5 4 5 M10 3h7v14l-3.5-3L10 17z"),
      Self::Marker => glyph!("M4 2h12v16l-6-4-6 4z"),
      Self::MarkerNext => glyph!("M14 5l4 5-4 5 M3 3h7v14l-3.5-3L3 17z"),
    }
  }
}

pub(super) fn icon_button(
  id: impl Into<gpui::ElementId>,
  icon: Icon,
  active: bool,
  description: impl Into<SharedString>,
) -> Stateful<Div> {
  let tip = description.into();
  let label = tip.split("    ").next().unwrap_or(&tip).to_owned();
  let (color, selected, hover) = match icon {
    Icon::Hidden if active => (GOLD, 0x473c2d, 0x594a34),
    Icon::Music | Icon::SoloMusic if active => (0xd4baff, 0x413357, 0x574274),
    Icon::MusicHits | Icon::VolumeCurve | Icon::VolumeKey if active => {
      (0xffcd78, 0x473c2d, 0x594a34)
    }
    Icon::Flag(decision) => (decision.color(), SELECTED, 0x31595b),
    _ => (if active { ACCENT } else { TEXT }, SELECTED, 0x31595b),
  };
  div()
    .id(id)
    .role(gpui::Role::Button)
    .aria_label(label)
    .aria_description(tip.clone())
    .cursor_pointer()
    .flex_none()
    .w(px(30.))
    .h(px(26.))
    .flex()
    .justify_center()
    .items_center()
    .rounded(px(3.))
    .text_color(rgb(color))
    .when(active, |item| item.bg(rgb(selected)))
    .hover(move |s| s.bg(rgb(if active { hover } else { BORDER })))
    .child(icon.glyph(color))
    .tooltip(hint(tip))
}
