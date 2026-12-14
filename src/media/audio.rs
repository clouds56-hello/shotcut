use super::PreparedMedia;
use objc2::{
  rc::{Retained, autoreleasepool},
  runtime::AnyObject,
};
use objc2_av_foundation::{
  AVAsset, AVAssetReader, AVAssetReaderStatus, AVAssetReaderTrackOutput, AVAssetTrack,
  AVMediaTypeAudio,
};
use objc2_avf_audio::{
  AVFormatIDKey, AVLinearPCMBitDepthKey, AVLinearPCMIsBigEndianKey, AVLinearPCMIsFloatKey,
  AVLinearPCMIsNonInterleaved,
};
use objc2_core_audio_types::{
  kAudioFormatFlagIsBigEndian, kAudioFormatFlagIsFloat, kAudioFormatFlagIsNonInterleaved,
  kAudioFormatFlagIsSignedInteger, kAudioFormatLinearPCM,
};
use objc2_core_media::{
  CMAudioFormatDescriptionGetStreamBasicDescription, CMSampleBuffer, CMTime, CMTimeRange,
};
use objc2_foundation::{NSDictionary, NSNumber, NSString};
use std::ptr::NonNull;

/// Interleaved signed PCM. The timestamp is in asset time, including track edits.
pub(crate) struct AudioBuffer<'a> {
  pub start_seconds: f64,
  pub sample_rate: f64,
  pub channels: usize,
  pub samples: &'a [i16],
}

fn pcm_settings() -> Option<Retained<NSDictionary<NSString, AnyObject>>> {
  let format = NSNumber::numberWithUnsignedInt(kAudioFormatLinearPCM);
  let bits = NSNumber::numberWithInt(16);
  let disabled = NSNumber::numberWithBool(false);
  // The framework exports optional NSString constants. All values are numbers.
  let keys = unsafe {
    [
      AVFormatIDKey?,
      AVLinearPCMBitDepthKey?,
      AVLinearPCMIsFloatKey?,
      AVLinearPCMIsBigEndianKey?,
      AVLinearPCMIsNonInterleaved?,
    ]
  };
  Some(NSDictionary::from_slices(
    &keys,
    &[&format, &bits, &disabled, &disabled, &disabled],
  ))
}

impl PreparedMedia {
  /// Run on a background thread. Returns false for an asset without an enabled
  /// audio track. Returning false from the consumer cancels the read early.
  pub(crate) fn read_audio(
    &self,
    source: std::ops::Range<u64>,
    consume: impl FnMut(AudioBuffer<'_>) -> bool,
  ) -> Result<bool, String> {
    if source.is_empty() || source.start < self.start_ms || source.end > self.end_ms {
      return Err("Audio range is outside the video track.".into());
    }
    // The validated time range fits in i64.
    let range = unsafe {
      CMTimeRange::new(
        CMTime::new(source.start as i64, 1000),
        CMTime::new((source.end - source.start) as i64, 1000),
      )
    };
    autoreleasepool(|_| {
      let Some(track) = enabled_track(&self.asset)? else {
        return Ok(false);
      };
      read_track(&self.asset, &track, Some(range), consume)?;
      Ok(true)
    })
  }
}

#[allow(deprecated)]
pub(super) fn enabled_track(asset: &AVAsset) -> Result<Option<Retained<AVAssetTrack>>, String> {
  // Metadata is loaded on the decoding thread. The array is immutable.
  unsafe {
    let audio_type = AVMediaTypeAudio.ok_or("The audio media type is unavailable.")?;
    let tracks = asset.tracksWithMediaType(audio_type);
    Ok(
      (0..tracks.count())
        .map(|index| tracks.objectAtIndex(index))
        .find(|track| track.isEnabled()),
    )
  }
}

/// The default reader range covers the whole asset, including fractional
/// milliseconds at the end of a music track.
pub(super) fn read_track(
  asset: &AVAsset,
  track: &AVAssetTrack,
  range: Option<CMTimeRange>,
  mut consume: impl FnMut(AudioBuffer<'_>) -> bool,
) -> Result<(), String> {
  // Reader and output are configured on this thread before starting, and all
  // their buffers stay on it.
  unsafe {
    let reader = AVAssetReader::assetReaderWithAsset_error(asset)
      .map_err(|_| "Could not open the audio track.")?;
    if let Some(range) = range {
      reader.setTimeRange(range);
    }
    let settings = pcm_settings().ok_or("PCM audio settings are unavailable.")?;
    let output = AVAssetReaderTrackOutput::assetReaderTrackOutputWithTrack_outputSettings(
      track,
      Some(&settings),
    );
    output.setAlwaysCopiesSampleData(false);
    if !reader.canAddOutput(&output) {
      return Err("Could not decode the audio track.".into());
    }
    reader.addOutput(&output);
    if reader.startReading() {
      let mut scratch = vec![0i16; 8192];
      while let Some(buffer) = autoreleasepool(|_| output.copyNextSampleBuffer()) {
        match read_pcm(&buffer, &mut scratch, &mut consume) {
          Ok(true) => {}
          result => {
            reader.cancelReading();
            return result.map(|_| ());
          }
        }
      }
      if reader.status() == AVAssetReaderStatus::Completed {
        return Ok(());
      }
    }
    Err("Could not read audio samples.".into())
  }
}

fn read_pcm(
  buffer: &CMSampleBuffer,
  scratch: &mut [i16],
  consume: &mut impl FnMut(AudioBuffer<'_>) -> bool,
) -> Result<bool, String> {
  // A marker-only buffer has no PCM data or format description.
  let count =
    usize::try_from(unsafe { buffer.num_samples() }).map_err(|_| "Invalid sample count.")?;
  if count == 0 {
    return Ok(true);
  }
  // The stream description is borrowed from the retained format description.
  let description = unsafe { buffer.format_description() }.ok_or("Missing audio format.")?;
  let format = unsafe { CMAudioFormatDescriptionGetStreamBasicDescription(&description).as_ref() }
    .ok_or("Missing audio stream description.")?;
  let channels = format.mChannelsPerFrame as usize;
  let sample_rate = format.mSampleRate;
  let unsupported =
    kAudioFormatFlagIsBigEndian | kAudioFormatFlagIsFloat | kAudioFormatFlagIsNonInterleaved;
  if channels == 0
    || channels > scratch.len()
    || !sample_rate.is_finite()
    || sample_rate <= 0.
    || format.mFormatID != kAudioFormatLinearPCM
    || format.mFormatFlags & unsupported != 0
    || format.mFormatFlags & kAudioFormatFlagIsSignedInteger == 0
    || format.mBitsPerChannel != 16
    || format.mBytesPerFrame as usize != channels * size_of::<i16>()
  {
    return Err("Unexpected audio sample format.".into());
  }
  let timestamp = unsafe { buffer.presentation_time_stamp().seconds() };
  if !timestamp.is_finite() {
    return Err("Invalid audio timestamp.".into());
  }
  let data = unsafe { buffer.data_buffer() }.ok_or("Missing audio samples.")?;
  let stride = format.mBytesPerFrame as usize;
  if count > unsafe { data.data_length() } / stride {
    return Err("Truncated audio samples.".into());
  }
  let mut frame = 0;
  while frame < count {
    let chunk = (count - frame).min(scratch.len() / channels);
    let samples = &mut scratch[..chunk * channels];
    // The source may be discontiguous. Copy complete frames into an aligned
    // slice of exactly the requested byte length without altering the source.
    let status = unsafe {
      data.copy_data_bytes(
        frame * stride,
        size_of_val(samples),
        NonNull::from(&mut *samples).cast(),
      )
    };
    if status != 0 {
      return Err("Could not copy audio samples.".into());
    }
    if !consume(AudioBuffer {
      start_seconds: timestamp + frame as f64 / sample_rate,
      sample_rate,
      channels,
      samples,
    }) {
      return Ok(false);
    }
    frame += chunk;
  }
  Ok(true)
}
