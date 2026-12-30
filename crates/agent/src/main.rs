use clap::Parser;
use review_agent::{Error, MAX_REQUEST, Response, Session};
use std::{
  io::{self, Read, Write},
  path::PathBuf,
  process::ExitCode,
};

#[derive(Parser)]
#[command(version, about = "Run a Clip Review editing or inspection command")]
struct Args {
  /// Project history file.
  #[arg(long)]
  project: Option<PathBuf>,
  /// Portable working file.
  #[arg(long)]
  working: Option<PathBuf>,
  /// Directory containing the portable source paths used by the project.
  #[arg(long)]
  media_root: Option<PathBuf>,
  /// Trusted local settings directory. Defaults to this user's private app settings.
  #[arg(long)]
  locations: Option<PathBuf>,
  /// Direct calls only. A folder, Windows UNC or smb:// path, or a credential-free smb-rs://, webdavs://, s3://, s3+https:// or sftp:// address.
  #[arg(long)]
  source_folder: Option<PathBuf>,
  /// New PNG or MP4 file. Only accepted in a direct call.
  #[arg(long)]
  output: Option<PathBuf>,
  /// Select a finished movie for local identity checks or recovery.
  #[arg(long, conflicts_with = "output")]
  movie: Option<PathBuf>,
  /// Contact an existing viewer using its private local socket.
  #[cfg(any(target_os = "macos", windows))]
  #[arg(long,conflicts_with_all=["project","working","media_root","output","locations","source_folder","movie"])]
  socket: Option<PathBuf>,
  /// Check whether the installed viewer's private control directory is free.
  #[cfg(any(target_os = "macos", windows))]
  #[arg(long, exclusive = true)]
  check_control: Option<PathBuf>,
  /// One JSON request. Omit to read it from standard input.
  request: Option<String>,
}

fn main() -> ExitCode {
  let args = Args::parse();
  #[cfg(any(target_os = "macos", windows))]
  if let Some(path) = &args.check_control {
    let status = review_agent::transport::InstalledEndpoint::available(path)
      .map(|available| serde_json::json!({"available":available}))
      .map_err(Error::Io);
    return write_response(Response::from(status));
  }
  let session = Session {
    project: args.project,
    working: args.working,
    media_root: args.media_root,
    output: args.output,
    movie: args.movie,
    locations: args.locations,
    source_folder: args.source_folder,
  };
  let respond = |request: &[u8]| {
    #[cfg(any(target_os = "macos", windows))]
    if let Some(path) = &args.socket {
      return review_agent::transport::run(path, request)
        .unwrap_or_else(|e| Response::from(Err(Error::Io(e))));
    }
    session.respond(request)
  };
  let response = if let Some(request) = args.request {
    respond(request.as_bytes())
  } else {
    let mut buf = Vec::new();
    match io::stdin()
      .take((MAX_REQUEST + 1) as u64)
      .read_to_end(&mut buf)
    {
      Ok(_) => respond(&buf),
      Err(e) => Response::from(Err(Error::Io(e))),
    }
  };
  write_response(response)
}

fn write_response(response: Response) -> ExitCode {
  let mut out = io::stdout().lock();
  if serde_json::to_writer(&mut out, &response).is_err() || writeln!(out).is_err() || !response.ok {
    return ExitCode::FAILURE;
  }
  ExitCode::SUCCESS
}
