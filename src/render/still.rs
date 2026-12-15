//! A low frame rate H.264 hold lets AVFoundation seek and play a photo
//! alongside a camera clip. The sequence keeps the original image bytes.
use super::process::ffmpeg;
use std::{io::Write, path::Path, process::Stdio};

pub(crate) fn encode_still(input: &Path, output: &Path, seconds: u64) -> Result<(), String> {
  let pixels = crate::media::photo(input, 3840)
    .ok_or("Cannot read this picture with ImageIO.")?
    .into_buffer();
  let size = format!("{}x{}", pixels.width(), pixels.height());
  // Core Graphics supplies premultiplied BGRA. Discarding alpha composites
  // transparent regions on black without multiplying the color twice.
  let filter = concat!(
    "scale=w='if(gt(iw,1920)+gt(ih,1080),3840,1920)':h='if(gt(iw,1920)+gt(ih,1080),2160,1080)':",
    "force_original_aspect_ratio=decrease:force_divisible_by=2:flags=lanczos,",
    "pad=ceil(max(iw/32\\,ih/18))*32:ow*9/16:(ow-iw)/2:(oh-ih)/2:black,",
    "setsar=1,format=yuv420p,tpad=stop_mode=clone:stop=-1,setpts=N/TB"
  );
  let mut child = ffmpeg()
    .stdin(Stdio::piped())
    .args([
      "-f",
      "rawvideo",
      "-pixel_format",
      "bgra",
      "-video_size",
      &size,
      "-framerate",
      "1",
      "-i",
      "pipe:0",
      "-an",
      "-filter_threads",
      "2",
    ])
    .args([
      "-vf",
      filter,
      "-r",
      "1",
      "-frames:v",
      &seconds.to_string(),
      "-c:v",
      "libx264",
      "-preset",
      "veryfast",
      "-crf",
      "10",
      "-tune",
      "stillimage",
      "-g",
      "15",
      "-bf",
      "0",
      "-threads",
      "3",
      "-f",
      "mp4",
    ])
    .arg(output)
    .spawn()
    .map_err(|_| "Cannot start FFmpeg to prepare the photo.")?;
  let sent = child.stdin.take().unwrap().write_all(&pixels);
  let status = child
    .wait()
    .map_err(|_| "Photo encoder stopped unexpectedly.")?;
  if sent.is_err() || !status.success() {
    return Err("Could not encode the photo for playback.".into());
  }
  Ok(())
}
