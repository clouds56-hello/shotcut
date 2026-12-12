mod agent;
mod decisions;
mod library;
mod media;
mod player;
mod review;
mod search;
mod session;
mod thumbnails;

use gpui::{
  App, AppContext, Bounds, QuitMode, TitlebarOptions, WindowBounds, WindowOptions, px, size,
};
use std::{env, path::PathBuf, process::ExitCode};

struct Options {
  clips_dir: PathBuf,
  source_dir: Option<PathBuf>,
  music: Option<PathBuf>,
  resume: bool,
  agent_socket: Option<PathBuf>,
  agent_tracks: Vec<PathBuf>,
}

fn options() -> Result<Option<Options>, String> {
  let mut result = Options {
    clips_dir: PathBuf::from("clips"),
    source_dir: None,
    music: None,
    resume: false,
    agent_socket: None,
    agent_tracks: Vec::new(),
  };
  let mut args = env::args_os().skip(1);
  while let Some(arg) = args.next() {
    match arg.to_str() {
      Some("--help" | "-h") => return Ok(None),
      Some("--resume") => result.resume = true,
      Some("--agent-socket") => {
        result.agent_socket = Some(args.next().ok_or("--agent-socket needs a path")?.into());
      }
      Some("--agent-track") => {
        result.agent_tracks.push(
          args
            .next()
            .ok_or("--agent-track needs an audio file")?
            .into(),
        );
      }
      Some("--music") => {
        result.music = Some(args.next().ok_or("--music needs an audio file")?.into());
      }
      Some("--clips-dir") => {
        result.clips_dir = args.next().ok_or("--clips-dir needs a directory")?.into();
      }
      Some("--source-dir") => {
        result.source_dir = Some(args.next().ok_or("--source-dir needs a directory")?.into());
      }
      _ => return Err(format!("Unknown argument: {}", arg.to_string_lossy())),
    }
  }
  // A folder opened again through the native picker has an absolute path.
  result.clips_dir = std::path::absolute(&result.clips_dir).map_err(|error| error.to_string())?;
  if !result.agent_tracks.is_empty() && result.agent_socket.is_none() {
    return Err("--agent-track requires --agent-socket".into());
  }
  if result.agent_socket.is_some() {
    if let Some(track) = &result.music {
      result.agent_tracks.insert(0, track.clone());
    }
    for track in &mut result.agent_tracks {
      *track = std::path::absolute(&*track).map_err(|error| error.to_string())?;
    }
  }
  Ok(Some(result))
}

fn main() -> ExitCode {
  let mut args = env::args_os().skip(1);
  if args.next().as_deref() == Some(std::ffi::OsStr::new("agent")) {
    return agent::client(args);
  }
  const USAGE: &str = "Usage: clip-review [--clips-dir DIRECTORY] [--source-dir DIRECTORY] [--music FILE] [--resume] [--agent-socket PATH] [--agent-track FILE]...\n       clip-review agent --socket PATH [JSON]";
  let options = match options() {
    Ok(Some(options)) => options,
    Ok(None) => {
      println!("{USAGE}");
      return ExitCode::SUCCESS;
    }
    Err(error) => {
      eprintln!("{error}\n{USAGE}");
      return ExitCode::FAILURE;
    }
  };
  let server = match options
    .agent_socket
    .as_deref()
    .map(agent::Server::bind)
    .transpose()
  {
    Ok(server) => server,
    Err(error) => {
      eprintln!("Cannot start the agent interface: {error}");
      return ExitCode::FAILURE;
    }
  };
  gpui_platform::application()
    .with_quit_mode(QuitMode::LastWindowClosed)
    .run(move |cx: &mut App| {
      search::install_key_bindings(cx);
      review::install_key_bindings(cx);
      let bounds = Bounds::centered(None, size(px(1200.), px(815.)), cx);
      let mut window_options = WindowOptions {
        titlebar: Some(TitlebarOptions {
          title: Some("Clip Review".into()),
          ..Default::default()
        }),
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(820.), px(540.))),
        ..Default::default()
      };
      let session = options
        .resume
        .then(|| session::Session::open(&options.clips_dir, &mut window_options, cx));
      let window = cx.open_window(window_options, |window, cx| {
        let review =
          cx.new(|cx| review::Review::new(options.clips_dir, options.source_dir, window, cx));
        review.update(cx, |review, cx| {
          if let Some(session) = session {
            session.attach(review, window, cx);
          }
          if let Some(path) = options.music {
            review.start_with_music(path, cx);
          }
          if let Some(server) = server {
            review.connect_agent(server, options.agent_tracks, window, cx);
          }
          review.focus_player(window, cx);
        });
        review
      });
      cx.spawn(async move |cx| {
        let result = window.await;
        cx.update(|cx| match result {
          Ok(_) => cx.activate(true),
          Err(error) => {
            eprintln!("Could not open Clip Review: {error}");
            cx.quit();
          }
        });
      })
      .detach();
    });
  ExitCode::SUCCESS
}
