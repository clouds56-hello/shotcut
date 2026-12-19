mod agent;
mod compositor;
mod decisions;
mod effects;
mod fades;
mod library;
mod media;
mod mesh;
mod player;
mod project;
mod render;
mod review;
mod scene;
mod search;
mod session;
mod soundtrack;
mod thumbnails;
mod timing;

use gpui::{
  App, AppContext, Bounds, QuitMode, TitlebarOptions, WindowBounds, WindowOptions, px, size,
};
use std::{env, path::PathBuf, process::ExitCode};

struct Options {
  project: Option<project::Project>,
  clips_dir: PathBuf,
  source_dir: Option<PathBuf>,
  music: Option<PathBuf>,
  mesh: Option<PathBuf>,
  standalone: Option<tempfile::TempDir>,
  resume: bool,
  offscreen: bool,
  no_activate: bool,
  agent_socket: Option<PathBuf>,
  agent_tracks: Vec<PathBuf>,
}

fn options() -> Result<Option<Options>, String> {
  let mut project_path = None;
  let mut explicit_dirs = false;
  let mut result = Options {
    project: None,
    clips_dir: PathBuf::from("clips"),
    source_dir: None,
    music: None,
    mesh: None,
    standalone: None,
    resume: false,
    offscreen: false,
    no_activate: false,
    agent_socket: None,
    agent_tracks: Vec::new(),
  };
  let mut args = env::args_os().skip(1);
  while let Some(arg) = args.next() {
    match arg.to_str() {
      Some("--help" | "-h") => return Ok(None),
      Some("--project" | "--sequence") => {
        if project_path.is_some() {
          return Err("Choose only one project.".into());
        }
        project_path = Some(PathBuf::from(
          args.next().ok_or("--project needs a manifest")?,
        ));
      }
      Some("--mesh") => {
        if result.mesh.is_some() {
          return Err("Choose only one motion study.".into());
        }
        let path = PathBuf::from(args.next().ok_or("--mesh needs a manifest")?);
        result.mesh = Some(
          path
            .canonicalize()
            .map_err(|e| format!("Cannot open motion study: {e}"))?,
        );
      }
      Some("--resume") => result.resume = true,
      Some("--offscreen") => result.offscreen = true,
      Some("--no-activate") => result.no_activate = true,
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
        explicit_dirs = true;
        result.clips_dir = args.next().ok_or("--clips-dir needs a directory")?.into();
      }
      Some("--source-dir") => {
        result.source_dir = Some(args.next().ok_or("--source-dir needs a directory")?.into());
      }
      _ => return Err(format!("Unknown argument: {}", arg.to_string_lossy())),
    }
  }
  if result.offscreen && result.agent_socket.is_none() {
    return Err("--offscreen requires --agent-socket".into());
  }
  if let Some(path) = project_path {
    if explicit_dirs || result.music.is_some() {
      return Err("A project supplies its clip, source and music paths.".into());
    }
    let mut project = project::Project::load(&path)?;
    if let Some(source) = &result.source_dir {
      if !project.portable() {
        return Err("Use --source-dir with a .cut or .cutproj only.".into());
      }
      project.source_dir = std::path::absolute(source).map_err(|e| e.to_string())?;
    }
    result.clips_dir = project.clips_dir.clone();
    result.source_dir = Some(project.source_dir.clone());
    if result.agent_socket.is_some() {
      for sequence in &project.sequences {
        for path in sequence.music.iter().chain(&sequence.mix) {
          if !result.agent_tracks.contains(path) {
            result.agent_tracks.push(path.clone());
          }
        }
      }
    }
    result.project = Some(project);
  } else if result.mesh.is_some() && !explicit_dirs {
    // A motion package opened alone must not scan the caller's default library.
    let empty = tempfile::tempdir().map_err(|e| e.to_string())?;
    result.clips_dir = empty.path().to_owned();
    result.standalone = Some(empty);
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
  let cmd = args.next();
  if matches!(
    cmd.as_ref().and_then(|c| c.to_str()),
    Some("migrate" | "verify")
  ) {
    return review::cut::cli(cmd.as_deref().unwrap() == "verify", args);
  }
  if cmd.as_deref() == Some(std::ffi::OsStr::new("agent")) {
    return agent::client(args);
  }
  const USAGE: &str = "Usage: clip-review [--project MANIFEST | [--clips-dir DIRECTORY] [--source-dir DIRECTORY] [--music FILE]] [--mesh MANIFEST] [--resume] [--no-activate] [--agent-socket PATH [--offscreen]] [--agent-track FILE]...\n       clip-review agent --socket PATH [JSON]\n       clip-review migrate (--project MANIFEST [--earlier MANIFEST] | --clips-dir DIRECTORY --source-dir DIRECTORY) [--merge alternate=sequence] [--draft EXPORT] --output NEW_DIRECTORY [--full]\n       clip-review verify --project FILE [--source-dir DIRECTORY] [--full]\n       clip-review --sequence FILE.cut [--source-dir DIRECTORY]";
  // Retry once only after observing a release. Re-evaluate the entire
  // launch so source paths, music and the sequence set come from one read.
  // Hold all acquired files for the lifetime of the native event loop.
  let mut allow_handoff = true;
  let (options, _project_lock) = loop {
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
    let Some(project) = &options.project else {
      break (options, Vec::new());
    };
    match project.try_open(allow_handoff) {
      Ok(Some(locks)) => break (options, locks),
      Ok(None) => allow_handoff = false,
      Err(error) => {
        eprintln!("{error}");
        return ExitCode::FAILURE;
      }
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
  // Keep AppKit and Metal available without registering a Dock app or presenting
  // a window. The activation policy must be in place before the event loop starts.
  let _standalone = options.standalone;
  let offscreen = options.offscreen;
  // A refreshed working window can stay visible behind the active app.
  // An offscreen test must never show or activate a window.
  let activate = !offscreen && !options.no_activate;
  let platform = gpui_platform::current_platform(false);
  if offscreen {
    platform.set_activation_policy(gpui::ActivationPolicy::Accessory);
  }
  gpui::Application::with_platform(platform)
    .with_quit_mode(QuitMode::LastWindowClosed)
    .run(move |cx: &mut App| {
      search::install_key_bindings(cx);
      review::install_key_bindings(cx);
      let bounds = Bounds::centered(None, size(px(1200.), px(815.)), cx);
      let mut window_options = WindowOptions {
        focus: activate,
        show: !offscreen,
        titlebar: Some(TitlebarOptions {
          title: Some(
            options
              .project
              .as_ref()
              .map_or_else(
                || "Clip Review".to_owned(),
                |p| format!("{} · Clip Review", p.name),
              )
              .into(),
          ),
          ..Default::default()
        }),
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(820.), px(540.))),
        ..Default::default()
      };
      let session = options
        .resume
        .then(|| session::Session::open(&options.clips_dir, &mut window_options, cx));
      let window = cx.open_window(window_options, move |window, cx| {
        let review = cx.new(|cx| {
          review::Review::new(
            options.clips_dir,
            options.source_dir,
            options.project,
            offscreen,
            window,
            cx,
          )
        });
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
          if let Some(path) = options.mesh {
            review.start_with_mesh(path, window, cx);
          }
          review.focus_player(window, cx);
        });
        review
      });
      cx.spawn(async move |cx| {
        let result = window.await;
        cx.update(|cx| match result {
          Ok(_) if activate => cx.activate(true),
          Ok(_) => (),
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
