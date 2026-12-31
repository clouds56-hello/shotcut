//! Selected 20-point V1 glyphs and a single accessible control for the
//! V2 toolbar, transport, library, inspector and timeline.
use super::*;

#[derive(Clone, Copy)]
pub(super) enum Icon {
  Comment,
  AddComment,
  Send,
  Reply,
  Pin,
  Folder,
  #[cfg(windows)]
  Network,
  #[cfg(windows)]
  Copy,
  Find,
  Filter,
  Plus,
  Minus,
  Close,
  SelectAll,
  Import,
  Link,
  Unlink,
  ZoomIn,
  ZoomOut,
  Fit,
  FitShot,
  FrameInputs,
  PanelLeft,
  PanelRight,
  Camera,
  FollowPerson,
  People,
  AutoZoom,
  LookFront,
  LookRear,
  Seam,
  Level,
  Water,
  Focus,
  Aperture,
  Curves,
  Cinema,
  RestoreLayout,
  Monitor,
  Proxy,
  Prepare,
  Trash,
  Guides,
  FrameAlert,
  Locate,
  Trail,
  Scene,
  Light,
  Canvas,
  Layers,
  Hierarchy,
  Shot,
  Play,
  Pause,
  Next,
  Prev,
  StepBack,
  StepForward,
  Compare,
  Blend,
  History,
  Clock,
  Volume,
  Muted,
  Loop,
  LoopShot,
  Back,
  Arrow,
  Down,
  Expand,
  Collapse,
  Eye,
  Hidden,
  Solo,
  Reset,
  Refresh,
  Undo,
  Redo,
  Merge,
  Music,
  Mixer,
  Color,
  Histogram,
  Zebra,
  Animation,
  Image,
  Frames,
  Title,
  Video,
  Check,
  Agent,
}

macro_rules! glyph{
  ($path:literal)=>{concat!(
    r#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20" viewBox="0 0 20 20">"#,
    r#"<path fill="none" stroke="black" stroke-width="1.55" stroke-linejoin="round" stroke-linecap="round" d=""#,
    $path,r#""/></svg>"#
  ).as_bytes()};
}

impl Icon {
  pub(super) fn draw(self, color: u32, side: f32) -> gpui::Svg {
    let bytes: &'static [u8] = match self {
      Self::Hierarchy => glyph!("M3 2h5v5H3z M5.5 7v9H12 M5.5 10H12 M12 8h5v4h-5z M12 14h5v4h-5z"),
      #[cfg(windows)]
      Self::Copy => glyph!("M7 7h10v11H7z M4 13H2V2h10v2"),
      Self::Comment => glyph!(
        "M4 3h12a2 2 0 0 1 2 2v7a2 2 0 0 1-2 2H9l-5 3.5V14a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2 M6 7h8M6 10h5"
      ),
      Self::AddComment => glyph!(
        "M4 3h12a2 2 0 0 1 2 2v7a2 2 0 0 1-2 2H9l-5 3.5V14a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2 M10 5.8v5.4M7.3 8.5h5.4"
      ),
      Self::Send => glyph!("M2 3l16 7-16 7 2.4-7L2 3z M4.4 10H17"),
      Self::Reply => glyph!("M8 3 2 9l6 6v-4c4.5 0 7 0 10 5q-1-9-10-9z"),
      Self::Pin => glyph!("M6 3h8M7 3v6l-3 3h12l-3-3V3M10 12v5"),
      Self::Proxy => glyph!("M4 14H2V3h13v2M6 7h12v10H6z M11 10v4l3-2z"),
      Self::Prepare => glyph!("M3 13v4h14v-4 M10 2v11 M5.5 8.5 10 13l4.5-4.5"),
      Self::Trash => glyph!("M3 5h14M7 5V2h6v3M5 5l1 12h8l1-12M8 8l.4 6M12 8l-.4 6"),
      Self::Cinema => glyph!("M2 7V3h5 M13 3h5v4 M18 13v4h-5 M7 17H2v-4"),
      Self::RestoreLayout => glyph!("M2 7h5V3 M13 3v4h5 M18 13h-5v4 M7 17v-4H2"),
      Self::Monitor => {
        glyph!("M3 3h14q1 0 1 1v9q0 1-1 1H3q-1 0-1-1V4q0-1 1-1M10 14v3M6.5 17h7M5 8V6h3M12 11h3V9")
      }
      Self::Color => {
        glyph!("M10 2.5a7.5 7.5 0 1 1 0 15 7.5 7.5 0 0 1 0-15M10 2.5V10L3.5 14M10 10l6.5 4")
      }
      Self::Mixer => {
        glyph!("M4 3v4m0 4v6M2 7h4v4H2zM10 3v9m0 4v1M8 12h4v4H8zM16 3v1m0 4v9M14 4h4v4h-4z")
      }
      Self::Undo => glyph!("M7 3L2 8l5 5 M2 8h10a5 5 0 0 1 0 10H8"),
      Self::Redo => glyph!("M13 3l5 5-5 5 M18 8H8a5 5 0 0 0 0 10h4"),
      Self::Merge => glyph!(
        "M5 2a2 2 0 1 0 .01 0 M5 14a2 2 0 1 0 .01 0 M15 2a2 2 0 1 0 .01 0 M5 6v8 M15 6v2c0 4-10 0-10 6"
      ),
      Self::Title => glyph!("M3 6V3h14v3 M10 3v14 M6 17h8"),
      Self::Plus => glyph!("M4 10h12M10 4v12"),
      Self::Minus => glyph!("M4 10h12"),
      Self::Filter => glyph!("M2 4h16l-6.5 7v5l-3 1.5V11z"),
      Self::Find => glyph!("M14 8a6 6 0 1 1-12 0 6 6 0 1 1 12 0M13 13l5 5"),
      #[cfg(windows)]
      Self::Network => {
        glyph!("M3 2.5h14v5H3zM3 7.5v5h14v-5M6 5h1M6 10h1M10 12.5v5M3 17h14M3 16v2M17 16v2")
      }
      Self::Close => glyph!("M5 5l10 10M15 5L5 15"),
      Self::SelectAll => glyph!("M6 2h12v12H6z M9 8l2 2 4-5 M2 6v12h12"),
      Self::Folder => glyph!("M2 4h6l2 2h8v10H2z M2 9h16"),
      Self::Import => glyph!("M2 4h6l2 2h8v10H2z M7 11h6 M10 8v6"),
      Self::Unlink => glyph!(
        "M11 4l1-1a4 4 0 0 1 6 6l-1 1 M9 16l-1 1a4 4 0 0 1-6-6l2-2 M2 2l16 16 M8 2v2 M12 16v2 M16 12h2 M2 8h2"
      ),
      Self::Link => glyph!(
        "M11 4l1-1a4 4 0 0 1 6 6l-3 3a4 4 0 0 1-6 0 M9 16l-1 1a4 4 0 0 1-6-6l3-3a4 4 0 0 1 6 0"
      ),
      Self::ZoomIn => glyph!("M14 8a6 6 0 1 1-12 0 6 6 0 1 1 12 0M13 13l5 5M5 8h6M8 5v6"),
      Self::ZoomOut => glyph!("M14 8a6 6 0 1 1-12 0 6 6 0 1 1 12 0M13 13l5 5M5 8h6"),
      Self::FitShot => glyph!("M2 4v12M18 4v12M6 5h8v10H6zM2 10h4m8 0h4"),
      Self::Fit => glyph!("M3 4v12m14-12v12M1 10h18M6 7l-3 3 3 3m8-6 3 3-3 3"),
      Self::FrameInputs => {
        glyph!("M2 7V3h4 M14 3h4v4 M18 13v4h-4 M6 17H2v-4 M5 9l5-3 5 3-5 3z M5 12l5 3 5-3")
      }
      Self::PanelLeft => glyph!("M2 3h16v14H2z M7 3v14 M4.5 6v8"),
      Self::PanelRight => glyph!("M2 3h16v14H2z M13 3v14 M15.5 6v8"),
      Self::Layers => glyph!("M2 6l8-4 8 4-8 4z M2 10l8 4 8-4 M2 14l8 4 8-4"),
      Self::Light => glyph!(
        "M6 10a4 4 0 1 0 8 0a4 4 0 1 0 -8 0 M10 1v2 M10 17v2 M1 10h2 M17 10h2 M3.6 3.6L5 5 M15 15l1.4 1.4 M3.6 16.4L5 15 M15 5l1.4 -1.4"
      ),
      Self::Scene => glyph!("M10 1.5L18 6v8l-8 4.5L2 14V6z M2 6l8 4.5L18 6 M10 10.5v8"),
      Self::Canvas => glyph!("M2 2h4M2 2v4M14 2h4v4M18 14v4h-4M2 14v4h4M5 6h10v8H5z"),
      Self::Shot => glyph!("M2 7V3h4 M14 3h4v4 M18 13v4h-4 M6 17H2v-4 M8 6.5l5 3.5-5 3.5z"),
      Self::Trail => glyph!(
        "M4 14.2a1.9 1.9 0 1 0 .01 .01M5.9 15h5a3 3 0 0 0 0-6H8a2.8 2.8 0 0 1 0-5.6h7 M13 1l3 2.5L13 6"
      ),
      Self::Locate => {
        glyph!("M4 10a6 6 0 1 1 12 0a6 6 0 1 1 -12 0 M10 1v5 M10 14v5 M1 10h5 M14 10h5 M9 10h2")
      }
      Self::FrameAlert => {
        glyph!("M2.5 7V3h4 M13.5 3h4v4 M2.5 13v4h4 M13.5 17h4v-4 M10 5.5v5 M10 14v.25")
      }
      Self::Guides => glyph!(
        "M3 3h14v14H3z M8 1v4 M12 1v4 M8 15v4 M12 15v4 M1 8h4 M15 8h4 M1 12h4 M15 12h4 M8 10h4 M10 8v4"
      ),
      Self::Focus => {
        glyph!("M2 7V3h5m6 0h5v4m0 6v4h-5m-6 0H2v-4M6.5 10a3.5 3.5 0 1 0 7 0 3.5 3.5 0 1 0-7 0")
      }
      Self::Aperture => glyph!(
        "M10 2a8 8 0 1 1 0 16 8 8 0 1 1 0-16M10 2l4.5 8M17 6H8M17 14l-4.5-8M10 18l-4.5-8M3 14h9M3 6l4.5 8"
      ),
      Self::Curves => glyph!("M2 3v14h16M4 13c6 0 4-9 12-9M7 9l2-2 2 2-2 2z"),
      Self::FollowPerson => glyph!(
        "M2 7V3h4m8 0h4v4m0 6v4h-4m-8 0H2v-4M7.5 8a2.5 2.5 0 1 0 5 0 2.5 2.5 0 1 0-5 0M5.5 15q.5-3 4.5-3t4.5 3"
      ),
      Self::People => glyph!(
        "M4 7a3 3 0 1 0 6 0 3 3 0 1 0-6 0M1.5 16q.5-4 5.5-4t5.5 4M12.5 4.5a2.8 2.8 0 0 1 0 5.5M14 12q4 .5 4.5 4"
      ),
      Self::AutoZoom => {
        glyph!("M2 7V3h5m6 0h5v4m0 6v4h-5m-6 0H2v-4M10 5v10M7 8l3-3 3 3M7 12l3 3 3-3")
      }
      Self::LookFront => glyph!("M4 17V3h12v14z M7 10l3-3 3 3 M10 7v7"),
      Self::LookRear => glyph!("M4 17V3h12v14z M7 10l3 3 3-3 M10 13V6"),
      Self::Seam => glyph!("M7 3H2v14h5 M13 3h5v14h-5 M7 3q3 7 0 14 M13 3q-3 7 0 14"),
      Self::Level => glyph!("M1 10h18 M5 7a6 6 0 0 1 10 0 M5 13a6 6 0 0 0 10 0"),
      Self::Water => {
        glyph!("M2 6q2-2 4 0t4 0 4 0 4 0 M2 10q2-2 4 0t4 0 4 0 4 0 M2 14q2-2 4 0t4 0 4 0 4 0")
      }
      Self::Camera => glyph!("M2 5h10v10H2z M12 8l6-3v10l-6-3z"),
      Self::Play => glyph!("M5 3l11 7-11 7z"),
      Self::Pause => glyph!("M7 4v12 M13 4v12"),
      Self::Prev => glyph!("M4 4v12 M16 4L7 10l9 6z"),
      Self::Next => glyph!("M16 4v12 M4 4l9 6-9 6z"),
      Self::StepBack => glyph!("M12 4l-6 6 6 6"),
      Self::StepForward => glyph!("M8 4l6 6-6 6"),
      Self::Blend => glyph!("M2 4h16v12H2z M2 4l16 12M2 16L18 4"),
      Self::Compare => glyph!("M2 4h16v12H2z M10 2v16 M5 10h2 M13 10h2"),
      Self::Clock => glyph!("M10 2a8 8 0 1 1 0 16a8 8 0 1 1 0-16 M10 5v5l3 2"),
      Self::History => glyph!("M2 3v5h5 M2 8a8 8 0 1 1 1 7M10 5v5l3 2"),
      Self::Volume => glyph!("M2 7h3l5-4v14l-5-4H2z M13 7q3 3 0 6 M15.5 4q5.8 6 0 12"),
      Self::Muted => glyph!("M2 7h3l5-4v14l-5-4H2z M13.5 7.5l5 5 M13.5 12.5l5-5"),
      Self::LoopShot => {
        glyph!("M2 9V7q0-3 3-3h12M14 1l3 3-3 3M18 11v2q0 3-3 3H3M6 13l-3 3 3 3M8.5 9l2-2v6")
      }
      Self::Loop => glyph!("M2 9V8q0-3 3-3h12 M14 2l3 3-3 3 M18 11v1q0 3-3 3H3 M6 12l-3 3 3 3"),
      Self::Back => glyph!("M2 10h15 M8 4l-6 6 6 6"),
      Self::Expand => glyph!("M4 8l6-5 6 5M4 12l6 5 6-5"),
      Self::Collapse => glyph!("M4 3l6 5 6-5M4 17l6-5 6 5"),
      Self::Arrow => glyph!("M7 5l5 5-5 5"),
      Self::Down => glyph!("M5 8l5 5 5-5"),
      Self::Eye => glyph!("M2 10Q10 -2 18 10Q10 22 2 10z M13 10a3 3 0 1 1-6 0 3 3 0 1 1 6 0"),
      Self::Hidden => glyph!(
        "M3 3l14 14 M4.6 6.8Q3 8 2 10Q6 16 10 16Q12 16 13.5 15 M7.5 4.5Q14 2 18 10L16 12.5 M7.5 9A3 3 0 0 0 11 12.5"
      ),
      Self::Solo => glyph!(
        "M18 10a8 8 0 1 1-16 0 8 8 0 1 1 16 0 M12.6 6.8Q8 4.9 7.6 8Q7.3 9.6 10 10Q13 10.4 12.5 12.3Q12 15 7.4 13"
      ),
      Self::Reset => glyph!("M3 3v5h5 M3 8a7.2 7.2 0 1 1 .6 6"),
      Self::Refresh => {
        glyph!("M3 3v5h5M3 8a7.2 7.2 0 0 1 13-2M17 17v-5h-5M17 12A7.2 7.2 0 0 1 4 14")
      }
      Self::Music => glyph!(
        "M7 15V5l10-2v10M7 8l10-2M7 15a2.6 2.2 0 1 1-5.2 0 2.6 2.2 0 1 1 5.2 0M17 13a2.6 2.2 0 1 1-5.2 0 2.6 2.2 0 1 1 5.2 0"
      ),
      Self::Zebra => glyph!("M2 4h16v12H2zM3 9l5-5M3 15L14 4M8 16l10-10m-4 10 4-4"),
      Self::Histogram => glyph!("M2 17h16M4 14v-3m3 3V6m3 8V3m3 11V9m3 5v-2"),
      Self::Animation => glyph!("M10 3l6 7-6 7-6-7zM1 10h3m12 0h3"),
      Self::Frames => glyph!("M2 4h12v10H2z M5 17h12V7 M3 13l4-5 2 2 2-1 3 4 M5.5 6.5h.25"),
      Self::Image => {
        glyph!("M2 3h16v14H2z M2 14l5-5 4 4 3-3 4 4 M14 7a1.2 1.2 0 1 1-2.4 0 1.2 1.2 0 1 1 2.4 0")
      }
      Self::Video => glyph!("M2 4h16v12H2z M6 4v12 M14 4v12 M9 8l3 2-3 2z"),
      Self::Check => glyph!("M3 10l5 5 9-10"),
      Self::Agent => glyph!("M3 4h14v12H3zM6 8l2 2-2 2m4 0h4"),
    };
    gpui::svg()
      .data(bytes)
      .size(px(side))
      .flex_none()
      .text_color(rgb(color))
  }
}

pub(super) fn tip_frame() -> Div {
  div()
    .bg(rgb(RAISED))
    .border_1()
    .border_color(rgb(EDGE))
    .px_2()
    .py_1()
    .rounded(px(5.))
    .text_size(px(12.))
    .text_color(rgb(TEXT))
}

pub(super) struct Tip(pub(super) SharedString);
impl Render for Tip {
  fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
    tip_frame().max_w(px(330.)).child(self.0.clone())
  }
}

fn shortcut_hint(name: SharedString) -> SharedString {
  #[cfg(windows)]
  if let Some((action, keys)) = name.rsplit_once("    ")
    && keys.contains(['⌘', '⌃', '⇧', '⌥'])
  {
    let keys = keys
      .replace(['⌘', '⌃'], "Ctrl+")
      .replace('⇧', "Shift+")
      .replace('⌥', "Alt+");
    return format!("{action}    {keys}").into();
  }
  name
}

/// GPUI keeps both pending presses and hover text by element identity.
/// A clock can change between down and up. Give just the hint a new
/// lifetime while keeping its control and the original press intact.
pub(super) fn hinted(
  element: Div,
  id: impl Into<ElementId>,
  name: impl Into<SharedString>,
) -> Stateful<Div> {
  let name = shortcut_hint(name.into());
  element.id(id).child(
    div()
      .absolute()
      .inset_0()
      .id(name.clone())
      .tooltip(move |_, cx| cx.new(|_| Tip(name.clone())).into()),
  )
}

pub(super) fn clickable(id: impl Into<ElementId>, name: impl Into<SharedString>) -> Stateful<Div> {
  menu_trigger(id, name, false)
}

/// An open popup owns the pointer. Its launcher stays named, but its
/// hover hint must not cover the controls the user is choosing from.
pub(super) fn menu_trigger(
  id: impl Into<ElementId>,
  name: impl Into<SharedString>,
  open: bool,
) -> Stateful<Div> {
  let name = shortcut_hint(name.into());
  let label = name.split("    ").next().unwrap_or(&name).to_string();
  let trigger = if open {
    div().id(id)
  } else {
    hinted(div(), id, name.clone())
  };
  trigger
    .role(gpui::Role::Button)
    .aria_label(label)
    .aria_description(name)
    .cursor_pointer()
    .flex()
    .items_center()
}

pub(super) fn icon(
  id: impl Into<ElementId>,
  image: Icon,
  label: impl Into<SharedString>,
  active: bool,
) -> Stateful<Div> {
  clickable(id, label)
    .size(px(29.))
    .justify_center()
    .flex_none()
    .rounded(px(5.))
    .when(active, |b| b.bg(rgb(SELECTED)))
    .hover(|s| s.bg(rgb(HOVER)))
    .child(image.draw(if active { MINT } else { TEXT }, 16.))
}

pub(super) fn button(
  cx: &mut Context<Review>,
  id: impl Into<ElementId>,
  image: Icon,
  label: impl Into<SharedString>,
  active: bool,
  action: Action,
) -> Stateful<Div> {
  icon(id, image, label, active)
    .on_click(cx.listener(move |v, _, w, c| v.apply(action.clone(), w, c)))
}

/// A button tied to the picture acts on the sample it describes.
pub(super) fn picture_button(
  cx: &mut Context<Review>,
  id: impl Into<ElementId>,
  image: Icon,
  label: impl Into<SharedString>,
  active: bool,
  action: Action,
) -> Stateful<Div> {
  icon(id, image, label, active)
    .on_click(cx.listener(move |v, _, w, c| v.apply_displayed(action.clone(), w, c)))
}
