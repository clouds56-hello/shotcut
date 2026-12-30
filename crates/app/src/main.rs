//! A native review window over an agent-editable V2 working file.
#![deny(unsafe_code)]
#![cfg_attr(windows, windows_subsystem = "windows")]
#![recursion_limit = "256"]
mod alternatives;
mod control;
mod folders;
#[cfg(windows)]
#[allow(unsafe_code)]
mod hidden;
#[cfg(windows)]
mod installation;
mod job;
mod library;
mod magnify;
mod media_files;
mod model;
mod preview;
mod review;
#[cfg(all(windows, feature = "visual-tests"))]
#[path = "../../../tools/fixtures/smb.rs"]
mod smb_fixture;
mod timeline;
mod transport;
mod ui;
mod versions;
mod workspace;

use anyhow::{Context as _, Result, ensure};
use clap::{ArgGroup, Parser};
use gpui::{
  App, AppContext as _, Bounds, QuitMode, TitlebarOptions, WindowBounds, WindowOptions, px, size,
};
use review::Review;
use review_core::Id;
use std::{path::PathBuf, process::ExitCode};
use workspace::{Document, Preferences};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const BUILD: &str = match option_env!("CLIP_REVIEW_BUILD") {
  Some(revision) => revision,
  None => "development",
};

#[derive(Parser, Debug)]
#[command(group(ArgGroup::new("document").args(["working","workspace"])))]
#[command(version, long_version=format!("{} ({})", VERSION, BUILD), about = "Inspect a Clip Review V2 working copy")]
struct Args {
  /// Keep navigation in this existing local workspace file.
  #[arg(long,conflicts_with_all=["project","sequence","media_root"])]
  workspace: Option<PathBuf>,
  /// Portable working file. The installed app can also use a local workspace.
  #[arg(long)]
  working: Option<PathBuf>,
  /// Shared project history for comparisons.
  #[arg(long)]
  project: Option<PathBuf>,
  /// Root for portable asset paths. Defaults to the working file's parent.
  #[arg(long)]
  media_root: Option<PathBuf>,
  /// Host directory for private per-project media locations.
  #[arg(long)]
  locations: Option<PathBuf>,
  /// Open this sequence.
  #[arg(long)]
  sequence: Option<String>,
  /// Optional private control socket.
  #[arg(long)]
  agent_socket: Option<PathBuf>,
  /// Open an inactive, hidden test window and use an in-memory audio sink.
  #[arg(long,requires_all=["agent_socket","document"])]
  offscreen: bool,
  /// Show the working window without activating the application.
  #[arg(long)]
  no_activate: bool,
  #[arg(long,default_value_t=1400,value_parser=clap::value_parser!(u32).range(860..=4096))]
  width: u32,
  #[arg(long,default_value_t=890,value_parser=clap::value_parser!(u32).range(560..=2400))]
  height: u32,
}

fn launch(mut args: Args) -> Result<()> {
  let installed = args.working.is_none() && args.workspace.is_none();
  let _endpoint;
  let mut installation = None;
  let mut workspace = args.workspace.map(std::fs::canonicalize).transpose()?;
  if installed {
    ensure!(
      args.project.is_none() && args.media_root.is_none() && args.sequence.is_none(),
      "pass --working to select a working copy"
    );
    let exe = std::env::current_exe()?;
    #[cfg(windows)]
    let bundle = installation::slot(&exe, BUILD)?;
    #[cfg(not(windows))]
    let bundle = exe.ancestors().nth(3).context("Missing application")?;
    let folder = bundle.parent().context("pass --working FILE")?.join("v2");
    let saved = folder.join("current.workspace");
    ensure!(saved.is_file(), "pass --working FILE or --workspace FILE");
    workspace = Some(saved.canonicalize()?);
    if args.agent_socket.is_none() {
      if args.locations.is_none() {
        installation = Some(bundle.to_owned());
      }
      _endpoint = review_agent::transport::InstalledEndpoint::claim(&folder.join("control"))?;
      args.agent_socket = Some(_endpoint.path().to_owned());
    }
  }
  let (mut document, prefs) = if let Some(path) = &workspace {
    match workspace::read(path) {
      Ok(data) => data,
      Err(error) if installed => {
        eprintln!("Cannot resume the last workspace: {error:#}");
        let data = workspace::read(&path.with_file_name("example.workspace"))?;
        workspace = None;
        data
      }
      Err(error) => return Err(error),
    }
  } else {
    let seq = args
      .sequence
      .map(|s| s.parse::<Id>().map_err(anyhow::Error::msg))
      .transpose()?;
    let work = args.working.context("pass --working FILE")?;
    (
      Document::open(
        &work,
        args.project.as_deref(),
        args.media_root.as_deref(),
        seq,
      )?,
      Preferences::default(),
    )
  };
  let offscreen = args.offscreen;
  document.session.locations = args.locations.or_else(|| {
    if offscreen {
      args
        .agent_socket
        .as_ref()?
        .parent()
        .map(|p| p.join("locations"))
    } else {
      None
    }
  });
  let activate = !offscreen && !args.no_activate;
  let state = Review::new(
    document,
    prefs,
    workspace,
    args.agent_socket,
    installation,
    offscreen,
  )?;
  let platform = gpui_platform::current_platform(false);
  if offscreen {
    platform.set_activation_policy(gpui::ActivationPolicy::Accessory);
  }
  gpui::Application::with_platform(platform)
    .with_quit_mode(QuitMode::LastWindowClosed)
    .run(move |cx: &mut App| {
      let requested = size(px(args.width as f32), px(args.height as f32));
      let bounds = if offscreen {
        // Centering clamps to the desktop and can put the origin on a
        // half point. AppKit rounds both edges outward, shifting pointer
        // targets and paired readbacks on odd-sized displays.
        Bounds::new(gpui::point(px(0.), px(0.)), requested)
      } else {
        Bounds::centered(None, requested, cx)
      };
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
        #[cfg(windows)]
        if offscreen {
          hidden::set_client_size(window, requested, cx);
        }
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
