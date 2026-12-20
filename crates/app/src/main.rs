//! A native review window over an agent-editable V2 working file.
#![forbid(unsafe_code)]
#![recursion_limit = "256"]
mod control;
mod model;
mod preview;
mod review;
mod timeline;
mod transport;
mod ui;

use anyhow::{Context as _, Result, ensure};
use clap::Parser;
use gpui::{
  App, AppContext as _, Bounds, QuitMode, TitlebarOptions, WindowBounds, WindowOptions, px, size,
};
use model::Model;
use review::Review;
use review_agent::Session;
use review_core::Id;
use review_media::MediaRoot;
use review_store::{History, WorkingCopy};
use std::{
  path::{Path, PathBuf},
  process::ExitCode,
};

#[derive(Parser, Debug)]
#[command(version, about = "Inspect a Clip Review V2 working copy")]
struct Args {
  /// Portable working file. The packaged example is used if omitted.
  #[arg(long)]
  working: Option<PathBuf>,
  /// Shared project history for comparisons.
  #[arg(long)]
  project: Option<PathBuf>,
  /// Root for portable asset paths. Defaults to the working file's parent.
  #[arg(long)]
  media_root: Option<PathBuf>,
  /// Open this sequence.
  #[arg(long)]
  sequence: Option<String>,
  /// Optional private control socket.
  #[arg(long)]
  agent_socket: Option<PathBuf>,
  /// Open an inactive, hidden test window and use an in-memory audio sink.
  #[arg(long,requires_all=["agent_socket","working"])]
  offscreen: bool,
  /// Show the working window without activating the application.
  #[arg(long)]
  no_activate: bool,
  #[arg(long,default_value_t=1400,value_parser=clap::value_parser!(u32).range(860..=4096))]
  width: u32,
  #[arg(long,default_value_t=890,value_parser=clap::value_parser!(u32).range(560..=2400))]
  height: u32,
}

fn parent(path: &Path) -> PathBuf {
  path
    .parent()
    .filter(|p| !p.as_os_str().is_empty())
    .unwrap_or(Path::new("."))
    .to_owned()
}

fn launch(mut args: Args) -> Result<()> {
  if args.working.is_none() {
    ensure!(
      args.project.is_none() && args.media_root.is_none(),
      "pass --working to select a working copy"
    );
    let exe = std::env::current_exe()?;
    let demo = exe
      .ancestors()
      .nth(4)
      .context("pass --working FILE")?
      .join("v2/first-light");
    let working = demo.join("take.changes");
    ensure!(
      working.exists(),
      "pass --working FILE and optionally --project FILE"
    );
    args.project = Some(demo.join("first-light.review"));
    args.working = Some(working);
  }
  let working = args.working.context("pass --working FILE")?;
  let root = args.media_root.unwrap_or_else(|| parent(&working));
  let media = MediaRoot::new(&root)?;
  let history = args.project.as_deref().map(History::open).transpose()?;
  let work = WorkingCopy::open(&working)?;
  let seq = args
    .sequence
    .map(|s| s.parse::<Id>().map_err(anyhow::Error::msg))
    .transpose()?;
  let model = Model::open(work.state()?, history, seq)?;
  let session = Session {
    working: Some(working),
    project: args.project,
    media_root: Some(root),
    output: None,
  };
  let offscreen = args.offscreen;
  let activate = !offscreen && !args.no_activate;
  let state = Review::new(model, work, media, session, args.agent_socket, offscreen)?;
  let platform = gpui_platform::current_platform(false);
  if offscreen {
    platform.set_activation_policy(gpui::ActivationPolicy::Accessory);
  }
  gpui::Application::with_platform(platform)
    .with_quit_mode(QuitMode::LastWindowClosed)
    .run(move |cx: &mut App| {
      let bounds = Bounds::centered(
        None,
        size(px(args.width as f32), px(args.height as f32)),
        cx,
      );
      let options = WindowOptions {
        focus: activate,
        show: !offscreen,
        titlebar: Some(TitlebarOptions {
          title: Some("Clip Review V2".into()),
          ..Default::default()
        }),
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(860.), px(560.))),
        ..Default::default()
      };
      let result = cx.open_window(options, move |window, cx| {
        cx.new(|cx| state.attach(window, cx))
      });
      cx.spawn(async move |cx| {
        let result = result.await;
        cx.update(|cx| match result {
          Ok(_) if activate => cx.activate(true),
          Ok(_) => (),
          Err(err) => {
            eprintln!("Cannot open Clip Review V2: {err:#}");
            cx.quit();
          }
        });
      })
      .detach();
    });
  Ok(())
}

fn main() -> ExitCode {
  match launch(Args::parse()) {
    Ok(()) => ExitCode::SUCCESS,
    Err(e) => {
      eprintln!("Cannot start Clip Review V2: {e:#}");
      ExitCode::FAILURE
    }
  }
}
