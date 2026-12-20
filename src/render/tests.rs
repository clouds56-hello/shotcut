use super::*;
use crate::soundtrack::{AudioClip, Region};
use crate::timing::{Speed, Transition};
use std::fs;
use std::os::unix::fs::symlink;
use std::process::Command;

fn plan(path: &Path) -> Plan {
  let shot = |id: &str, source| Shot {
    id: id.into(),
    path: path.to_path_buf(),
    source,
    audio: false,
    still: false,
    guides: Vec::new(),
  };
  let shots = vec![shot("a", 100..2700), shot("b", 3000..5400)];
  let timeline = Timeline::new([
    (
      shots[0].source.clone(),
      Speed::default(),
      Transition {
        kind: TransitionKind::Dissolve,
        duration_ms: 500,
        ..Default::default()
      },
    ),
    (
      shots[1].source.clone(),
      Speed::default(),
      Transition::default(),
    ),
  ])
  .unwrap();
  Plan {
    shots,
    timeline,
    recipe: Recipe::default(),
    music: None,
    lut_dir: PathBuf::new(),
    stack: Default::default(),
  }
}

#[test]
fn frame_grid_is_half_open_and_does_not_drift() {
  let grid: Vec<_> = times(&(10..1010)).collect();
  assert_eq!(grid.len(), 30);
  assert_eq!(&grid[..4], &[10, 43, 76, 110]);
  assert_eq!(times(&(0..1)).count(), 1);
  assert_eq!(times(&(0..60_000)).last(), Some(59_966));
  assert!(dimensions(961).is_err());
}

#[test]
fn overlap_keeps_source_and_framing_on_the_requested_layer() {
  let mut plan = plan(Path::new("video.mp4"));
  let guide = |x| {
    Some(Guide {
      x,
      top_y: 0.2,
      bottom_y: 0.9,
    })
  };
  plan.shots[1].guides = vec![(3000, guide(0.2)), (3500, guide(0.8)), (3600, None)];
  let program = plan.picture(2350, View::Program).unwrap();
  assert_eq!(program.first.source_ms, 2450.);
  assert_eq!(program.second.unwrap().source_ms, 3250.);
  assert_eq!(program.progress, 0.5);
  let source = plan.picture(2350, View::Source).unwrap();
  assert!(source.second.is_none() && !source.framing && source.first.row == 0);
  let framing = plan.picture(2350, View::FramingIncoming).unwrap();
  assert!(framing.second.is_none() && framing.framing && framing.first.row == 1);
  assert_eq!(framing.guide, guide(0.5));
  assert!(plan.picture(2750, View::Framing).unwrap().guide.is_none());
}

#[test]
fn realtime_preview_keeps_both_edges_and_the_midpoint_of_an_overlap() {
  let p = plan(Path::new("video.mp4"));
  for change in [2100, 2350, 2600] {
    assert!(!p.same_preview_inputs(change - 1, change));
    assert!(p.same_preview_inputs(change, change + 1));
  }
  assert!(p.same_preview_inputs(0, 50));
  let mut p = p;
  let stage: crate::scene::Stage = serde_json::from_value(serde_json::json!({
    "tracks": [{"id":"flash","placements":[
      {"id":"a","start_ms":33,"end_ms":66,"source":{"kind":"solid","color":[1,0,0,1]}},
      {"id":"b","start_ms":66,"end_ms":133,"source":{"kind":"solid","color":[0,1,0,1]}}
    ]}]
  }))
  .unwrap();
  p.recipe.scene = Some(stage.into());
  assert!(!p.same_preview_inputs(0, 33));
  assert!(!p.same_preview_inputs(33, 66));
  assert!(p.same_preview_inputs(66, 100));
  assert!(!p.same_preview_inputs(100, 133));
}

#[test]
fn following_original_and_framing_switch_inputs_on_the_timeline_join() {
  let plan = plan(Path::new("video.mp4"));
  for t in [2099, 2100, 2349, 2350, 2599, 2600] {
    let sample = plan.timeline.sample(t as f64);
    let (row, source) = plan.timeline.at(t).unwrap();
    assert_eq!(View::Program.point(sample).row, row);
    for framing in [false, true] {
      let view = View::single(framing, None);
      let picture = plan.picture(t, view).unwrap();
      assert_eq!(picture.first.row, row);
      assert_eq!(picture.first.source_ms, source as f64);
      assert_eq!(picture.framing, framing);
      assert!(picture.second.is_none());
      assert_eq!(view.side(sample), View::Program.side(sample));
      for side in [Side::Outgoing, Side::Incoming] {
        let locked = View::single(framing, Some(side));
        let picture = plan.picture(t, locked).unwrap();
        let expected = if sample.second.is_some() {
          usize::from(side == Side::Incoming)
        } else {
          row
        };
        assert_eq!(picture.first.row, expected);
        assert_eq!(locked.locked_side(), Some(side));
        assert_eq!(locked.is_framing(), framing);
      }
    }
  }
}

#[test]
fn audio_cache_is_immutable_and_rejects_links() {
  let work = tempfile::tempdir().unwrap();
  let plan = plan(Path::new("muted.mp4"));
  let cancel = AtomicBool::new(false);
  let render = || cached_audio(&plan, 2100..2110, work.path(), &cancel);
  let path = render().unwrap();
  let data = fs::read(&path).unwrap();
  assert_eq!(data.len(), 44 + 10 * 48 * 4);
  assert!(data[44..].iter().all(|&x| x == 0));
  assert_eq!(path, render().unwrap());
  assert!(audio(&plan, 0..10, &path, &cancel).is_err());
  let saved = work.path().join("saved.wav");
  fs::rename(&path, &saved).unwrap();
  symlink(&saved, &path).unwrap();
  assert!(render().is_err());
  cancel.store(true, Ordering::Relaxed);
  let output = work.path().join("cancel.wav");
  assert!(audio(&plan, 0..10, &output, &cancel).is_err());
  assert!(!output.exists());
}

#[test]
fn interval_skips_unrelated_missing_media_and_refuses_corrupt_audio() {
  let work = tempfile::tempdir().unwrap();
  let mut plan = plan(Path::new("missing.mp4"));
  plan.shots[1].audio = true;
  plan.music = Some(Music {
    path: PathBuf::from("later.wav"),
    region: Some(Region::new(0..1800, 2100, AudioClip::default())),
    curve: Default::default(),
    level: 100,
    solo: false,
  });
  let cancel = AtomicBool::new(false);
  let read = || cached_audio(&plan, 0..80, work.path(), &cancel);
  let path = read().unwrap();
  fs::write(path, [0; 128]).unwrap();
  assert!(read().is_err());
}

fn fixture(path: &Path) {
  let status = Command::new("ffmpeg")
    .args([
      "-nostdin",
      "-v",
      "error",
      "-f",
      "lavfi",
      "-i",
      "testsrc2=size=192x108:rate=30:duration=6",
    ])
    .args([
      "-f",
      "lavfi",
      "-i",
      "sine=frequency=440:sample_rate=48000:duration=6",
    ])
    .args(["-c:v", "libx264", "-c:a", "aac"])
    .arg(path)
    .status()
    .unwrap();
  assert!(status.success());
}

#[test]
#[ignore = "requires FFmpeg"]
fn music_region_respects_trim_and_sample_gains_in_full_and_partial_mixes() {
  let work = tempfile::tempdir().unwrap();
  let path = work.path().join("music.wav");
  // The source changes polarity at 1.5 s. It must change at 1.2 s on A2,
  // including when the render starts halfway through the fade.
  assert!(
    Command::new("ffmpeg")
      .args([
        "-nostdin",
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        r"aevalsrc=0.4-0.8*gte(t\,1.5)|0.4:s=48000:d=4",
        "-c:a",
        "pcm_s16le"
      ])
      .arg(&path)
      .status()
      .unwrap()
      .success()
  );
  let cancel = AtomicBool::new(false);
  let mut plan = plan(Path::new("unused.mp4"));
  let clip = AudioClip {
    in_ms: 800,
    out_ms: Some(2700),
    fade_in_ms: 550,
    fade_out_ms: 750,
    ..Default::default()
  };
  plan.music = Some(Music {
    path,
    level: 50,
    region: Some(Region::new(800..2700, 500, clip)),
    curve: Default::default(),
    solo: true,
  });
  let render = |p: &Plan, range| cached_audio(p, range, work.path(), &cancel).unwrap();
  let full = render(&plan, 0..2900);
  let pcm = &fs::read(&full).unwrap()[44..];
  let sample = |frame: usize| i16::from_le_bytes([pcm[frame * 4], pcm[frame * 4 + 1]]);
  assert!(pcm[..500 * 192].iter().all(|&x| x == 0));
  for (ms, expected) in [
    (500, 0),
    (775, 3277),
    (1050, 6554),
    (1199, 6554),
    (1200, -6554),
    (1650, -6554),
    (2025, -3277),
  ] {
    let value = sample(ms * 48);
    assert!(value.abs_diff(expected) <= 1, "at {ms} ms got {value}");
  }
  assert!(sample(2400 * 48 - 1).abs() <= 1);
  assert!(pcm[2400 * 192..].iter().all(|&x| x == 0));
  let part = fs::read(render(&plan, 700..2250)).unwrap();
  assert!(part[44..] == pcm[700 * 192..2250 * 192]);
  // The same trimmed source is now automated. A short range must use
  // the surrounding keys even when neither one is inside that range.
  let key = |source_ms, gain_percent| crate::soundtrack::VolumeKey {
    source_ms,
    gain_percent,
  };
  plan.music.as_mut().unwrap().curve = crate::soundtrack::VolumeCurve::new(
    vec![
      key(800, 100),
      key(1350, 0),
      key(1500, 0),
      key(1800, 100),
      key(1950, 100),
      key(2700, 200),
    ],
    4000,
  )
  .unwrap();
  let automated = render(&plan, 0..2900);
  assert_ne!(automated, full);
  let mix = &fs::read(automated).unwrap()[44..];
  for (ms, expected) in [
    (775, 1638),
    (1050, 0),
    (1199, 0),
    (1200, 0),
    (1350, -3277),
    (1500, -6554),
    (2025, -4915),
  ] {
    let idx = ms * 192;
    let value = i16::from_le_bytes([mix[idx], mix[idx + 1]]);
    assert!(value.abs_diff(expected) <= 1, "at {ms} ms got {value}");
  }
  let muted = fs::read(render(&plan, 1051..1190)).unwrap();
  assert!(muted[44..].iter().all(|&v| v == 0));
  let subsection = fs::read(render(&plan, 1290..1470)).unwrap();
  assert!(subsection[44..] == mix[1290 * 192..1470 * 192]);
  plan.music.as_mut().unwrap().curve = Default::default();
  plan
    .music
    .as_mut()
    .unwrap()
    .region
    .as_mut()
    .unwrap()
    .fade_in_ms = 0;
  let flat = render(&plan, 0..2900);
  assert_ne!(flat, full);
  assert_ne!(fs::read(flat).unwrap()[44 + 500 * 192], 0);
}

#[test]
#[ignore = "requires FFmpeg and ffprobe"]
fn codecs_stream_frames_and_mix_signed_offsets() {
  let work = tempfile::tempdir().unwrap();
  let path = work.path().join("a 'source'.mp4");
  fixture(&path);
  let cancel = AtomicBool::new(false);
  let mut plan = plan(&path);
  let mut sources = decode::Sources::new(192, false);
  let picture = plan.picture(0, View::Program).unwrap();
  let pixels = sources.read(&plan, &picture, &cancel).unwrap().0;
  assert_eq!(pixels.bgra.len(), 192 * 108 * 4);
  let initial = pixels.bgra.clone();
  let picture = plan.picture(200, View::Program).unwrap();
  assert_ne!(
    initial,
    sources.read(&plan, &picture, &cancel).unwrap().0.bgra
  );
  let picture = plan.picture(2350, View::Program).unwrap();
  assert!(sources.read(&plan, &picture, &cancel).unwrap().1.is_some());
  plan.shots[0].audio = true;
  let read = |plan: &Plan| {
    let path = cached_audio(plan, 0..120, work.path(), &cancel).unwrap();
    fs::read(path).unwrap()[44..].to_vec()
  };
  let camera = read(&plan);
  assert!(camera.iter().any(|&x| x != 0));
  plan.music = Some(Music {
    path,
    level: 100,
    region: Some(Region::new(0..3800, 50, AudioClip::default())),
    curve: Default::default(),
    solo: true,
  });
  let solo = read(&plan);
  assert!(solo[..50 * 192].iter().all(|&x| x == 0));
  assert!(solo[50 * 192..].iter().any(|&x| x != 0));
  plan.music.as_mut().unwrap().region = Some(Region::new(100..3900, 0, AudioClip::default()));
  assert_eq!(read(&plan), camera);
  plan.music = None;
  plan.timeline = Timeline::new([(
    plan.shots[0].source.clone(),
    Speed {
      rate: 2.,
      keyframes: vec![crate::timing::SpeedKey {
        source_ms: 100,
        rate: 1.,
        hold_ms: 50,
      }],
    },
    Transition::default(),
  )])
  .unwrap();
  plan.shots.truncate(1);
  let fast = read(&plan);
  assert!(fast[..50 * 192].iter().all(|&x| x == 0));
  assert_eq!(&fast[50 * 192 + 4..50 * 192 + 8], &camera[8..12]);
}

#[test]
#[ignore = "requires Metal, FFmpeg and ffprobe"]
fn export_matches_frame_count_and_reuses_completed_chunks() {
  let work = tempfile::tempdir().unwrap();
  let source = work.path().join("source.mp4");
  fixture(&source);
  let mut plan = plan(&source);
  plan.shots[0].audio = true;
  let cancel = AtomicBool::new(false);
  let output = work.path().join("frame.png");
  png(&plan, 2350, 192, View::FramingIncoming, &output, &cancel).unwrap();
  let rgb = image::open(output).unwrap().to_rgba8();
  stream(
    &plan,
    clock::Grid::default().preview(2350..2351),
    192,
    View::FramingIncoming,
    &cancel,
    &Arc::default(),
    |time, frame| {
      assert_eq!(time, 2350);
      for (bgra, rgba) in frame.bgra.as_chunks::<4>().0.iter().zip(rgb.pixels()) {
        assert_eq!([bgra[2], bgra[1], bgra[0], bgra[3]], rgba.0);
      }
      Ok(())
    },
  )
  .unwrap();
  let mut request = Video {
    audio: AudioMode::Mix,
    range: 0..4500,
    width: 192,
    view: View::Program,
    output: work.path().join("out.mp4"),
    cache_dir: work.path().join("cache 'folder'"),
    hardware: false,
  };
  let mut progress = Vec::new();
  video(&plan, &request, &cancel, |p| progress.push(p)).unwrap();
  assert_eq!(progress.last(), Some(&1.));
  assert!(progress.windows(2).all(|p| p[0] <= p[1]));
  let report = Command::new("ffprobe")
    .args([
      "-v",
      "quiet",
      "-show_entries",
      "stream=codec_name,nb_frames",
      "-of",
      "json",
      "-i",
    ])
    .arg(&request.output)
    .output()
    .unwrap();
  let report: serde_json::Value = serde_json::from_slice(&report.stdout).unwrap();
  assert_eq!(report["streams"][0]["nb_frames"], "135");
  assert_eq!(report["streams"][1]["codec_name"], "aac");
  assert_eq!(fs::read_dir(&request.cache_dir).unwrap().count(), 3);
  request.output = work.path().join("repeat.mp4");
  let mut callbacks = 0;
  video(&plan, &request, &cancel, |_| callbacks += 1).unwrap();
  assert!(callbacks < 10);
  request.output = work.path().join("partial.mp4");
  request.range = 2200..2500;
  request.hardware = true;
  video(&plan, &request, &cancel, |_| {}).unwrap();
  assert!(request.output.is_file());
  request.output = work.path().join("cancel.mp4");
  request.view = View::Framing;
  assert!(
    video(&plan, &request, &cancel, |p| if p > 0.2 {
      cancel.store(true, Ordering::Relaxed)
    })
    .is_err()
  );
  assert!(!request.output.exists());
}

fn stereo_plan(root: &Path) -> Plan {
  let path = root.join("source.wav");
  // Each placement uses a different interval of one stereo recording.
  assert!(
    Command::new("ffmpeg")
      .args([
        "-nostdin",
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        r"aevalsrc=0.25-0.375*gte(t\,2.9)|0.25:s=48000:d=6",
        "-c:a",
        "pcm_s16le"
      ])
      .arg(&path)
      .status()
      .unwrap()
      .success()
  );
  let mut plan = plan(&path);
  for shot in &mut plan.shots {
    shot.audio = true;
  }
  plan
}

#[test]
fn clip_gain_scales_each_source_before_the_dissolve_and_skips_muted_inputs() {
  let work = tempfile::tempdir().unwrap();
  let mut plan = stereo_plan(work.path());
  let cancel = AtomicBool::new(false);
  let render = |p: &Plan, range| cached_audio(p, range, work.path(), &cancel).unwrap();
  let raw = render(&plan, 2000..2700);
  let db = 20. * 2_f64.log10();
  plan
    .recipe
    .shots
    .entry("a".into())
    .or_default()
    .audio
    .gain_db = -db;
  plan
    .recipe
    .shots
    .entry("b".into())
    .or_default()
    .audio
    .gain_db = db;
  let edited = render(&plan, 2000..2700);
  assert_ne!(raw, edited);
  let full = fs::read(&edited).unwrap();
  let sample = |data: &[u8], ms: usize, channel: usize| {
    let i = 44 + ms * 192 + channel * 2;
    i16::from_le_bytes([data[i], data[i + 1]])
  };
  for (ms, left, right) in [(0, 4096, 4096), (350, -2048, 10240), (699, -8192, 16384)] {
    assert!(sample(&full, ms, 0).abs_diff(left) <= 1);
    assert!(sample(&full, ms, 1).abs_diff(right) <= 1);
  }
  let part = fs::read(render(&plan, 2200..2500)).unwrap();
  assert_eq!(&part[44..], &full[44 + 200 * 192..44 + 500 * 192]);
  plan.recipe.shots.get_mut("b").unwrap().audio.muted = true;
  plan.shots[1].path = work.path().join("muted-source-not-needed.wav");
  let muted = render(&plan, 2000..2700);
  assert_ne!(edited, muted);
  let muted = fs::read(muted).unwrap();
  assert!(sample(&muted, 350, 0).abs_diff(2048) <= 1);
  assert!(muted[44 + 600 * 192..].iter().all(|&v| v == 0));
  assert_eq!(plan.recipe.audio("b").gain_db, db);
}

#[test]
fn mixer_meters_follow_phase_cancellation_faders_and_limited_wav_samples() {
  let work = tempfile::tempdir().unwrap();
  let mut plan = stereo_plan(work.path());
  let cancel = AtomicBool::new(false);
  plan.music = Some(Music {
    path: plan.shots[0].path.clone(),
    region: Some(Region::new(0..1500, 2100, AudioClip::default())),
    level: 50,
    solo: false,
    curve: Default::default(),
  });
  let decode = |p: &Plan| MeterWindow::decode(p.clone(), 2000..3200, &cancel).unwrap();
  let render = |p: &Plan| cached_audio(p, 2000..3200, work.path(), &cancel).unwrap();
  let window = decode(&plan);
  let read = |p: &Plan| {
    window
      .read(2799, p.recipe.mixer, p.music.as_ref().unwrap().level, None)
      .unwrap()
  };
  assert!(window.read(2050, plan.recipe.mixer, 50, None).is_none());
  let original = read(&plan);
  assert_eq!(original.a1, [0.125, 0.25]);
  assert_eq!(original.a2, [0.125; 2]);
  assert_eq!(original.before_limiter, [0., 0.375]);
  let db = 20. * 2_f64.log10();
  let unity = render(&plan);
  plan.recipe.mixer.a1.gain_db = db;
  let adjusted = render(&plan);
  assert_ne!(unity, adjusted);
  assert_eq!(read(&plan).before_limiter, [0.125, 0.625]);
  plan.recipe.mixer.main.gain_db = db;
  let hot = render(&plan);
  assert_ne!(hot, adjusted);
  let peaks = read(&plan);
  assert_eq!(peaks.before_limiter, [0.25, 1.25]);
  assert!(peaks.main[1] <= 1. && peaks.main[1] > 0.99);
  let wav = fs::read(hot).unwrap();
  for t in [2099, 2150, 2350, 2620, 2799] {
    let start = 44 + (t + 1 - 80 - 2000) * 192;
    let mut peak = [0_f32; 2];
    for pair in wav[start..start + 80 * 192].as_chunks::<4>().0 {
      for ch in 0..2 {
        let value = i16::from_le_bytes([pair[2 * ch], pair[2 * ch + 1]]);
        peak[ch] = peak[ch].max(f32::from(value).abs() / f32::from(i16::MAX));
      }
    }
    assert_eq!(
      peak,
      window
        .read(t as u64, plan.recipe.mixer, 50, None)
        .unwrap()
        .main
    );
  }
  plan.recipe.mixer.main.muted = true;
  assert_eq!(read(&plan).main, [0.; 2]);
  assert_eq!(read(&plan).a1, [0.25, 0.5]);
  assert!(
    fs::read(render(&plan)).unwrap()[44..]
      .iter()
      .all(|v| *v == 0)
  );
  plan.recipe.mixer.main.muted = false;
  plan.music.as_mut().unwrap().solo = true;
  assert_eq!(
    decode(&plan)
      .read(2799, plan.recipe.mixer, 50, None)
      .unwrap()
      .before_limiter,
    [0.25; 2]
  );
  plan.music.as_mut().unwrap().solo = false;
  plan.recipe.mixer.a1.muted = true;
  plan.shots[0].path = work.path().join("missing-a1.wav");
  assert_eq!(
    decode(&plan)
      .read(2799, plan.recipe.mixer, 0, None)
      .unwrap(),
    Peaks::default()
  );
  assert!(render(&plan).is_file());
}

#[test]
fn audio_inspector_preview_and_cached_output_isolate_each_side_of_a_dissolve() {
  let work = tempfile::tempdir().unwrap();
  let mut plan = stereo_plan(work.path());
  let cancel = AtomicBool::new(false);
  let render = |plan: &Plan| cached_audio(plan, 2000..2700, work.path(), &cancel).unwrap();
  let decode = |plan: &Plan| MeterWindow::decode(plan.clone(), 2000..2700, &cancel).unwrap();
  let raw = render(&plan);
  let window = decode(&plan);
  let left = crate::effects::ClipAudio {
    balance: -100,
    ..Default::default()
  };
  let right = crate::effects::ClipAudio {
    balance: 100,
    ..Default::default()
  };
  let mix = plan.recipe.mixer;
  let first = window
    .read(2350, mix, 0, Some(MeterPreview::Clip(0, left)))
    .unwrap();
  plan.recipe.shots.entry("a".into()).or_default().audio = left;
  let first_render = render(&plan);
  assert_ne!(first_render, raw);
  let adjusted = decode(&plan);
  assert_eq!(first, adjusted.read(2350, mix, 0, None).unwrap());
  let both = adjusted
    .read(2350, mix, 0, Some(MeterPreview::Clip(1, right)))
    .unwrap();
  assert!(both.a1[0] > first.a1[0]);
  assert_eq!(both.a1[1], first.a1[1]);
  plan.recipe.shots.entry("b".into()).or_default().audio = right;
  let both_render = render(&plan);
  assert_ne!(both_render, first_render);
  assert_eq!(both, decode(&plan).read(2350, mix, 0, None).unwrap());
  let bytes = fs::read(both_render).unwrap();
  // The outgoing side retains only L and the incoming side only R.
  for (ms, pair) in [(0_usize, [8192, 0]), (350, [4096, 4096]), (699, [0, 8192])] {
    for (ch, expected) in pair.into_iter().enumerate() {
      let i = 44 + ms * 192 + ch * 2;
      assert!(i16::from_le_bytes([bytes[i], bytes[i + 1]]).abs_diff(expected) <= 1);
    }
  }
}

#[test]
fn clip_fades_use_submillisecond_output_time_for_both_dissolve_inputs_and_ranges() {
  let work = tempfile::tempdir().unwrap();
  let mut plan = stereo_plan(work.path());
  let cancel = AtomicBool::new(false);
  let cached = |p: &Plan, range| cached_audio(p, range, work.path(), &cancel).unwrap();
  let plain = cached(&plan, 0..4500);
  let window = MeterWindow::decode(plan.clone(), 2000..2700, &cancel).unwrap();
  let head = crate::effects::ClipAudio {
    fade_in_ms: 400,
    fade_out_ms: 500,
    ..Default::default()
  };
  let preview = window
    .read(
      2350,
      plan.recipe.mixer,
      0,
      Some(MeterPreview::Clip(0, head)),
    )
    .unwrap();
  plan.recipe.shots.entry("a".into()).or_default().audio = head;
  let adjusted = MeterWindow::decode(plan.clone(), 2000..2700, &cancel).unwrap();
  assert_eq!(
    preview,
    adjusted.read(2350, plan.recipe.mixer, 0, None).unwrap()
  );
  let first = cached(&plan, 0..4500);
  assert_ne!(first, plain);
  plan.recipe.shots.entry("b".into()).or_default().audio = crate::effects::ClipAudio {
    fade_in_ms: 500,
    fade_out_ms: 400,
    ..Default::default()
  };
  let both = cached(&plan, 0..4500);
  assert_ne!(both, first);
  let bytes = fs::read(both).unwrap();
  let sample = |n: usize, c: usize| {
    let i = 44 + n * 4 + c * 2;
    i16::from_le_bytes([bytes[i], bytes[i + 1]])
  };
  // At 2350 ms each contribution is weighted once by the dissolve
  // and once by its own half-finished ramp.
  for (ms, left, right) in [
    (0, 0, 0),
    (200, 4096, 4096),
    (500, 8192, 8192),
    (2350, 1024, 4096),
    (3000, -4096, 8192),
    (4300, -2048, 4096),
  ] {
    assert!(sample(ms * 48, 0).abs_diff(left) <= 1, "left at {ms}");
    assert!(sample(ms * 48, 1).abs_diff(right) <= 1, "right at {ms}");
  }
  assert!(sample(47, 0).abs_diff(20) <= 1);
  assert!(sample(4500 * 48 - 1, 1).abs() <= 1);
  for (start, end) in [(153, 283), (2270, 2460), (4190, 4334)] {
    let sub = fs::read(cached(&plan, start..end)).unwrap();
    assert_eq!(
      &sub[44..],
      &bytes[44 + start as usize * 192..44 + end as usize * 192]
    );
  }
}

#[test]
fn fade_curves_match_live_meter_previews_stereo_dissolves_and_partial_renders() {
  use crate::fades::FadeCurve;
  let work = tempfile::tempdir().unwrap();
  let mut plan = stereo_plan(work.path());
  let cancel = AtomicBool::new(false);
  let cached = |p: &Plan, range| cached_audio(p, range, work.path(), &cancel).unwrap();
  let window = |p: &Plan| MeterWindow::decode(p.clone(), 2000..2700, &cancel).unwrap();
  let mix = plan.recipe.mixer;
  let music = AudioClip {
    fade_in_ms: 500,
    fade_out_ms: 500,
    ..Default::default()
  };
  plan.music = Some(Music {
    path: plan.shots[0].path.clone(),
    level: 50,
    solo: false,
    curve: Default::default(),
    region: Some(Region::new(0..1000, 2100, music)),
  });
  let a = crate::effects::ClipAudio {
    fade_out_ms: 500,
    ..Default::default()
  };
  let b = crate::effects::ClipAudio {
    fade_in_ms: 500,
    ..Default::default()
  };
  plan.recipe.shots.entry("a".into()).or_default().audio = a;
  plan.recipe.shots.entry("b".into()).or_default().audio = b;
  let linear = cached(&plan, 0..4500);
  let louder = FadeCurve::try_from(80).unwrap();
  let quieter = FadeCurve::try_from(20).unwrap();
  let a = crate::effects::ClipAudio {
    fade_out_midpoint_pct: louder,
    ..a
  };
  let preview = window(&plan)
    .read(2350, mix, 50, Some(MeterPreview::Clip(0, a)))
    .unwrap();
  plan.recipe.shots.get_mut("a").unwrap().audio = a;
  assert_eq!(preview, window(&plan).read(2350, mix, 50, None).unwrap());
  plan
    .recipe
    .shots
    .get_mut("b")
    .unwrap()
    .audio
    .fade_in_midpoint_pct = quieter;
  let a1 = cached(&plan, 0..4500);
  assert_ne!(a1, linear);
  let region = Region::new(
    0..1000,
    2100,
    AudioClip {
      fade_in_midpoint_pct: quieter,
      fade_out_midpoint_pct: louder,
      ..music
    },
  );
  let preview = window(&plan)
    .read(2350, mix, 50, Some(MeterPreview::MusicFades(region)))
    .unwrap();
  plan.music.as_mut().unwrap().region = Some(region);
  assert_eq!(preview, window(&plan).read(2350, mix, 50, None).unwrap());
  let full = cached(&plan, 0..4500);
  assert_ne!(full, a1);
  let wav = fs::read(full).unwrap();
  // At 2350 ms the two placements each have half transition weight.
  // A1 is 80% outgoing and 20% incoming. A2 adds 20% at half level.
  for (ch, expected) in [3686, 4915].into_iter().enumerate() {
    let i = 44 + 2350 * 192 + ch * 2;
    let actual = i16::from_le_bytes([wav[i], wav[i + 1]]);
    assert!(actual.abs_diff(expected) <= 1, "{actual}");
  }
  let sub = fs::read(cached(&plan, 2213..2978)).unwrap();
  assert_eq!(&sub[44..], &wav[44 + 2213 * 192..44 + 2978 * 192]);
}

#[test]
fn video_fades_are_per_placement_and_never_dim_source_or_framing() {
  let mut plan = plan(Path::new("video.mp4"));
  let original = plan.picture(2350, View::Program).unwrap();
  plan
    .recipe
    .shots
    .entry("a".into())
    .or_default()
    .video
    .fade_out_ms = 500;
  plan
    .recipe
    .shots
    .entry("b".into())
    .or_default()
    .video
    .fade_in_ms = 500;
  let picture = plan.picture(2350, View::Program).unwrap();
  assert_ne!(
    serde_json::to_value(&original).unwrap(),
    serde_json::to_value(&picture).unwrap()
  );
  assert_eq!(picture.progress, 0.5);
  assert!((picture.first.layer.opacity - 216. / 466.).abs() < 1e-9);
  assert_eq!(picture.second.unwrap().layer.opacity, 0.5);
  for view in [
    View::Source,
    View::SourceIncoming,
    View::Framing,
    View::FramingIncoming,
  ] {
    let image = plan.picture(2350, view).unwrap();
    assert_eq!(image.first.layer.opacity, 1.);
    assert!(image.second.is_none());
  }
  assert_eq!(
    plan
      .picture(2566, View::Program)
      .unwrap()
      .first
      .layer
      .opacity,
    0.
  );
  assert_eq!(
    plan.picture(0, View::Program).unwrap().first.layer.opacity,
    1.
  );
}

#[test]
fn fixed_alignment_keeps_a1_on_the_source_clock_in_full_and_partial_mixes() {
  use crate::timing::{Alignment, Media};
  let work = tempfile::tempdir().unwrap();
  let mut p = stereo_plan(work.path());
  let cancel = AtomicBool::new(false);
  let media = Media::Video {
    start: 0,
    end: 6000,
  };
  let mut paths = std::collections::HashSet::new();
  for (alignment, at, expected) in [
    (Alignment::Start, 2700, 5120_i16),
    (Alignment::Center, 2600, 2048),
    (Alignment::End, 2300, 8192),
  ] {
    p.timeline = Timeline::with_media([
      (
        p.shots[0].source.clone(),
        Speed::default(),
        Transition {
          alignment,
          kind: TransitionKind::Dissolve,
          duration_ms: 400,
          ..Default::default()
        },
        media,
      ),
      (
        p.shots[1].source.clone(),
        Speed::default(),
        Transition::default(),
        media,
      ),
    ])
    .unwrap();
    assert_eq!(p.timeline.duration_ms(), 5000);
    let path = cached_audio(&p, 2000..3200, work.path(), &cancel).unwrap();
    let full = fs::read(&path).unwrap();
    assert!(paths.insert(path));
    let sample = |ms: usize, ch: usize| {
      let i = 44 + (ms - 2000) * 192 + ch * 2;
      i16::from_le_bytes([full[i], full[i + 1]])
    };
    assert!(
      sample(at, 0).abs_diff(expected) <= 1,
      "{alignment:?} {}",
      sample(at, 0)
    );
    assert!(sample(at, 1).abs_diff(8192) <= 1);
    let part = fs::read(cached_audio(&p, 2350..2760, work.path(), &cancel).unwrap()).unwrap();
    assert_eq!(&part[44..], &full[44 + 350 * 192..44 + 760 * 192]);
  }
}

#[test]
fn transition_curve_changes_only_program_on_every_effect() {
  let mut plan = plan(Path::new("video.mp4"));
  let time = 2350;
  let original = plan.picture(time, View::Program).unwrap();
  let source = plan.picture(time, View::FramingFollow).unwrap();
  for kind in [
    TransitionKind::Dissolve,
    TransitionKind::Fade,
    TransitionKind::Whip,
    TransitionKind::Blur,
  ] {
    let next = Transition {
      kind,
      curve: crate::timing::TransitionCurve::IN,
      ..plan.timeline.outgoing(0)
    };
    plan.timeline = plan.timeline.preview_edit(0, next).unwrap();
    let after = plan.picture(time, View::Program).unwrap();
    assert_eq!(after.transition, kind);
    assert_eq!(after.progress, 0.25);
    assert_eq!(after.first.source_ms, original.first.source_ms);
    assert_eq!(
      after.second.unwrap().source_ms,
      original.second.as_ref().unwrap().source_ms
    );
    let follow = plan.picture(time, View::FramingFollow).unwrap();
    assert_eq!(follow.first.row, source.first.row);
    assert_eq!(follow.first.source_ms, source.first.source_ms);
    assert!(follow.second.is_none());
  }
}

#[test]
fn preload_tracks_each_view_on_the_output_grid_and_stays_inside_the_range() {
  let mut plan = plan(Path::new("video.mp4"));
  for (view, boundary, sample) in [
    (View::Program, 2100, 2100),
    (View::SourceIncoming, 2100, 2100),
    (View::FramingIncoming, 2100, 2100),
    (View::SourceFollow, 2350, 2366),
    (View::FramingFollow, 2350, 2366),
    (View::Source, 2600, 2600),
    (View::Framing, 2600, 2600),
  ] {
    let before = plan.picture(boundary - 1, view).unwrap();
    assert!(plan.next_input(&before, view, sample).is_none());
    let point = plan.next_input(&before, view, sample + 1).unwrap();
    assert_eq!(point.row, 1);
    assert_eq!(point.source_ms, (3000 + sample - 2100) as f64);
    let after = plan.picture(sample, view).unwrap();
    assert!(plan.next_input(&after, view, 4500).is_none());
  }
  plan.timeline = Timeline::new([
    (100..2701, Speed::default(), Transition::default()),
    (
      3000..5400,
      Speed {
        rate: 2.,
        ..Default::default()
      },
      Transition::default(),
    ),
  ])
  .unwrap();
  let far = plan.picture(100, View::Program).unwrap();
  assert!(plan.next_input(&far, View::Program, 2900).is_none());
  let before = plan.picture(2571, View::Program).unwrap();
  let point = plan.next_input(&before, View::Program, 2900).unwrap();
  assert_eq!(
    point.source_ms,
    plan.picture(2633, View::Program).unwrap().first.source_ms
  );
  assert!(point.source_ms > 3000.);
}

#[test]
#[ignore = "compares paused and streaming pictures on Metal"]
fn paused_pictures_match_the_renderer_in_and_around_a_dissolve() {
  let work = tempfile::tempdir().unwrap();
  let source = work.path().join("source.mp4");
  fixture(&source);
  let plan = plan(&source);
  let cancel = AtomicBool::new(false);
  for (at, view) in [
    (0, View::Program),
    (2099, View::Program),
    (2100, View::Program),
    (2143, View::FramingFollow),
    (2350, View::Program),
    (2599, View::Program),
    (2600, View::Program),
    (4499, View::Program),
  ] {
    let mut normal = Renderer::preview(&plan, 192).unwrap();
    let expected = normal.sample(at, view, &cancel).unwrap();
    let (paused, _) = Renderer::preview(&plan, 192)
      .unwrap()
      .paused(at, view, &cancel)
      .unwrap();
    assert!(expected.bgra == paused.bgra, "{view:?} at {at} ms");
  }
}

#[test]
#[ignore = "requires Metal and FFmpeg"]
fn preload_hands_off_exact_frames_at_cuts_and_overlaps() {
  let work = tempfile::tempdir().unwrap();
  let source = work.path().join("source.mp4");
  fixture(&source);
  let mut plan = plan(&source);
  let cancel = AtomicBool::new(false);
  for overlap in [true, false] {
    if !overlap {
      plan.timeline = Timeline::identity(plan.shots.iter().map(|s| s.source.clone()));
    }
    let boundary = plan.timeline.start_ms(1);
    let mut cold = Renderer::preview(&plan, 192).unwrap();
    let stats = Arc::new(Preloads::default());
    let mut count = 0;
    stream(
      &plan,
      clock::Grid::default().preview(boundary - 80..2680),
      192,
      View::Program,
      &cancel,
      &stats,
      |at, frame| {
        let expected = cold.sample(at, View::Program, &cancel)?;
        assert!(expected.bgra == frame.bgra, "different pixels at {at}");
        count += 1;
        Ok(())
      },
    )
    .unwrap();
    assert!(count > 3);
    assert_eq!(stats.started.load(Ordering::Relaxed), 1);
    assert_eq!(
      stats.hits.load(Ordering::Relaxed) + stats.late.load(Ordering::Relaxed),
      1
    );
  }
}

#[test]
fn preload_picture_key_checks_both_inputs_and_the_composited_look() {
  let work = tempfile::tempdir().unwrap();
  let a = work.path().join("first.mp4");
  let b = work.path().join("next.mp4");
  fs::write(&a, b"a").unwrap();
  fs::write(&b, b"b").unwrap();
  let mut plan = plan(&a);
  plan.shots[1].path = b.clone();
  let key = |p: &Plan| p.preview_key(2350, 1280, View::Program).unwrap();
  let first = key(&plan);
  plan
    .recipe
    .shots
    .entry("b".to_owned())
    .or_default()
    .video
    .opacity_pct = 45;
  let edited = key(&plan);
  assert_ne!(edited, first);
  fs::write(a, b"relinked outgoing").unwrap();
  let outgoing = key(&plan);
  assert_ne!(outgoing, edited);
  fs::write(b, b"relinked incoming").unwrap();
  assert_ne!(key(&plan), outgoing);
}

#[test]
fn preview_identity_rechecks_local_artwork_before_reusing_the_composite() {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path();
  let mut plan = plan(&root.join("hidden.mp4"));
  let art = |color| {
    let image = image::RgbaImage::from_pixel(32, 18, image::Rgba(color));
    let mut pixels = std::io::Cursor::new(Vec::new());
    image
      .write_to(&mut pixels, image::ImageFormat::Png)
      .unwrap();
    crate::scene::assets::put(root, pixels.get_ref(), "png").unwrap()
  };
  let hash = art([12u8, 16, 90, 235]);
  let second = art([19, 55, 78, 210]);
  let folder = crate::scene::assets::directory(root).unwrap();
  let path = crate::scene::assets::path(&folder, &hash, "png").unwrap();
  plan.recipe.scene = Some(
    serde_json::from_value(serde_json::json!({
      "primary":{"hidden":true},
      "tracks":[{"id":"art","placements":[
        {"id":"still","start_ms":0,"end_ms":800,
          "source":{"kind":"frames","files":[hash,second],"fps":2}}
      ]}]
    }))
    .unwrap(),
  );
  plan.stack = Bindings::compile(&plan.recipe, &[], root, root, None).unwrap();
  let key = || plan.preview_key(200, 1280, View::Program);
  let first = key().unwrap();
  assert_eq!(key().unwrap(), first);
  let sample = |plan: &Plan, at| plan.preview_key(at, 1280, View::Program).unwrap();
  let next = sample(&plan, 500);
  let empty = sample(&plan, 800);
  let mut changed = plan.clone();
  let stage = changed.recipe.scene.as_mut().unwrap();
  stage.tracks[0].placements[0].surface.pose.x += 0.2;
  assert_ne!(sample(&changed, 200), first);
  assert_eq!(sample(&changed, 800), empty);
  changed.recipe.scene.as_mut().unwrap().camera.zoom = 1.25;
  assert_ne!(sample(&changed, 800), empty);

  fs::rename(&path, root.join("moved.png")).unwrap();
  assert!(key().is_err());
  assert_eq!(sample(&plan, 500), next);
  assert_eq!(sample(&plan, 800), empty);
  fs::write(&path, b"new contents").unwrap();
  assert_ne!(key().unwrap(), first);
}

#[test]
#[ignore = "compares image sequence read-ahead with isolated Metal frames"]
fn image_sequence_read_ahead_follows_repeats_skips_and_both_cut_edges() {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path();
  let mut plan = plan(&root.join("hidden.mp4"));
  let files: Vec<_> = (1..=6)
    .map(|i| {
      let image = image::RgbaImage::from_pixel(32, 18, image::Rgba([i * 40u8, 16, 90, 245]));
      let mut pixels = std::io::Cursor::new(Vec::new());
      image
        .write_to(&mut pixels, image::ImageFormat::Png)
        .unwrap();
      crate::scene::assets::put(root, pixels.get_ref(), "png").unwrap()
    })
    .collect();
  let art = serde_json::json!({"kind":"frames","files":files,"fps":30});
  plan.recipe.scene = Some(
    serde_json::from_value(serde_json::json!({
      "primary":{"hidden":true},
      "tracks":[{"id":"images","placements":[
        {"id":"a","start_ms":0,"end_ms":367,"source":art,"time":{"rate":1.5,"repeat":true}},
        {"id":"b","start_ms":367,"end_ms":610,"source":art,"time":{"rate":0.5}}
      ]}]
    }))
    .unwrap(),
  );
  plan.stack = Bindings::compile(&plan.recipe, &[], root, root, None).unwrap();
  let mut stream = Renderer::preview(&plan, 160).unwrap();
  let stop = AtomicBool::new(false);
  let stats = Arc::new(Preloads::default());
  let mut colors = std::collections::BTreeSet::new();
  for at in [
    0, 33, 66, 133, 166, 200, 333, 366, 400, 433, 466, 500, 600, 633, 12, 33,
  ] {
    let live = stream
      .playback_frame(at, View::Program, 655, &stop, &stats)
      .unwrap();
    let cold = frame(&plan, at, 160, View::Program).unwrap();
    assert!(live.bgra == cold.bgra, "Wrong animation frame at {at}");
    colors.insert(live.bgra[2]);
  }
  assert!(colors.len() >= 5);
}

#[test]
#[ignore = "requires Metal and CoreText"]
fn layered_scene_renders_masks_spatial_order_and_titles() {
  let mut plan = plan(Path::new("missing.mp4"));
  plan.recipe.scene = Some(
    serde_json::from_value(serde_json::json!({
      "primary":{"hidden":true},
      "tracks":[
        {"id":"bottom","placements":[{"id":"red","start_ms":0,"end_ms":1200,
          "source":{"kind":"solid","color":[1,0,0,1]}}]},
        {"id":"top","placements":[{"id":"blue","start_ms":200,"end_ms":800,
          "source":{"kind":"solid","color":[0,0,1,1]},
          "surface":{"mask":{"shape":"ellipse"},"pose":{"width":0.5,"height":0.5,"opacity":0.5}}}]},
        {"id":"words","placements":[{"id":"label","start_ms":900,"end_ms":1200,
          "source":{"kind":"text","text":"Review","size":220}}]}
      ]
    }))
    .unwrap(),
  );
  plan.stack = Bindings::compile(&plan.recipe, &[], Path::new("."), Path::new("."), None).unwrap();
  let mut r = Renderer::preview(&plan, 320).unwrap();
  let pixel =
    |f: &Frame, x: usize, y: usize| <[u8; 4]>::try_from(&f.bgra[(y * 320 + x) * 4..][..4]).unwrap();
  let cancel = AtomicBool::new(false);
  let a = r.sample(199, View::Program, &cancel).unwrap();
  assert_eq!(pixel(&a, 160, 90), [0, 0, 255, 255]);
  let b = r.sample(200, View::Program, &cancel).unwrap();
  let blended = pixel(&b, 160, 90);
  assert!(
    blended[0].abs_diff(128) <= 1 && blended[2].abs_diff(128) <= 1,
    "{blended:?}"
  );
  assert_eq!(pixel(&b, 82, 47), [0, 0, 255, 255]);
  let c = r.sample(800, View::Program, &cancel).unwrap();
  assert_eq!(a.bgra, c.bgra);
  let text = r.sample(1000, View::Program, &cancel).unwrap();
  assert!(
    text
      .bgra
      .as_chunks::<4>()
      .0
      .iter()
      .filter(|p| p[1] > 200)
      .count()
      > 160
  );
}

#[test]
#[ignore = "checks layered decoder handoff against cold Metal pictures"]
fn scene_stream_warms_the_incoming_stack_at_the_first_visible_sample() {
  let work = tempfile::tempdir().unwrap();
  let source = work.path().join("source.mp4");
  fixture(&source);
  let mut plan = plan(&source);
  let clip: crate::library::Clip = serde_json::from_value(serde_json::json!({
    "schema_version":1,"segment_id":"input","source_collection":"Test",
    "source_file":"source.mp4","start_ms":200,"end_ms":4600,"description":"Motion"
  }))
  .unwrap();
  let mut stage: crate::scene::Stage = serde_json::from_value(serde_json::json!({
    "primary":{"hidden":true},
    "tracks":[
      {"id":"one","placements":[
        {"id":"first","start_ms":0,"end_ms":114,"source":{"kind":"clip","clip_id":"input"}},
        {"id":"next","start_ms":114,"end_ms":361,"source":{"kind":"clip","clip_id":"input"},
         "time":{"in_ms":2340,"out_ms":2540,"rate":2.0,"repeat":true}}
      ]},
      {"id":"two","placements":[
        {"id":"other","start_ms":115,"end_ms":219,"source":{"kind":"clip","clip_id":"input"},
         "surface":{"pose":{"width":0.5,"height":0.5}},"time":{"in_ms":1266}}
      ]},
      {"id":"off","hidden":true,"placements":[
        {"id":"missing","start_ms":150,"end_ms":750,"source":{"kind":"clip","clip_id":"input"}}
      ]}
    ]
  }))
  .unwrap();
  let root = work.path();
  let stop = AtomicBool::new(false);
  for hidden in [false, true] {
    stage.tracks[1].hidden = hidden;
    plan.recipe.scene = Some(Box::new(stage.clone()));
    plan.stack =
      Bindings::compile(&plan.recipe, std::slice::from_ref(&clip), root, root, None).unwrap();
    let mut cold = Renderer::preview(&plan, 192).unwrap();
    let stats = Arc::new(Preloads::default());
    let mut seen = vec![];
    stream(
      &plan,
      clock::Grid::default().preview(82..401),
      192,
      View::Program,
      &stop,
      &stats,
      |at, frame| {
        let expected = cold.sample(at, View::Program, &stop)?;
        assert!(expected.bgra == frame.bgra, "incorrect handoff at {at}");
        seen.push(at);
        Ok(())
      },
    )
    .unwrap();
    assert!(seen.contains(&133) && seen.contains(&366));
    let ahead = if hidden { 1 } else { 2 };
    assert_eq!(stats.started.load(Ordering::Relaxed), ahead);
    assert_eq!(
      stats.hits.load(Ordering::Relaxed) + stats.late.load(Ordering::Relaxed),
      ahead
    );
    let paused = Renderer::preview(&plan, 192)
      .unwrap()
      .paused(133, View::Program, &stop)
      .unwrap();
    assert!(paused.0.bgra == cold.sample(133, View::Program, &stop).unwrap().bgra);
  }
}

#[test]
#[ignore = "checks lossless RGB video and source audio with FFmpeg and AVFoundation"]
fn rgb_plates_keep_pictures_and_waveforms_without_building_a_movie() {
  let temp = tempfile::tempdir().unwrap();
  let root = temp.path();
  let mut clip: crate::library::Clip = serde_json::from_value(serde_json::json!({
    "schema_version":1,"source_collection":"Layers","source_file":"silent.mp4",
    "segment_id":"plate","start_ms":200,"end_ms":1001,"description":"RGB plate"
  }))
  .unwrap();
  for audio in [false, true] {
    if audio {
      clip.source_file = "tone.mp4".into();
    }
    let path = clip.media_path(root).unwrap();
    let mut cmd = process::ffmpeg();
    cmd.args([
      "-f",
      "lavfi",
      "-i",
      "color=c=red:s=160x90:r=30:d=1,format=rgb24",
    ]);
    if audio {
      cmd.args(["-f", "lavfi", "-i", "sine=d=1", "-c:a", "aac"]);
    }
    assert!(
      cmd
        .args(["-c:v", "libx264rgb", "-qp", "0"])
        .arg(&path)
        .status()
        .unwrap()
        .success()
    );
    let bytes = fs::read(&path).unwrap();
    for (dir, input) in [(&path as &Path, None), (root, Some(&clip))] {
      let pictures = crate::thumbnails::Pictures::open(dir, input).unwrap();
      assert_eq!(pictures.info.end_ms, 1000);
      assert_eq!(
        pictures.info.start_ms,
        if input.is_some() { 200 } else { 0 }
      );
      for at in [200, 550, 1000] {
        assert!(pictures.image(at, 240).is_some());
      }
    }
    let wave = crate::media::WaveformInput::clip(root, &clip).unwrap();
    assert_eq!(wave.range, 200..1000);
    let mut heard = false;
    assert_eq!(
      wave
        .read_audio(wave.range.clone(), |chunk| {
          heard |= chunk.samples.iter().any(|v| *v != 0);
          true
        })
        .unwrap(),
      audio
    );
    assert_eq!(heard, audio);
    assert!(!root.join(".clip-review").exists());
    let private = tempfile::tempdir().unwrap();
    let copy = proxy::movie(private.path(), &path).unwrap();
    let media = crate::media::prepare_file(&copy).unwrap();
    assert_eq!((media.start_ms, media.end_ms), (0, 1000));
    let image = media.thumbnail(600).unwrap();
    let mut span = [(255u8, 0u8); 4];
    for pixel in image.buffer().pixels() {
      for (c, value) in pixel.0.into_iter().enumerate() {
        span[c].0 = span[c].0.min(value);
        span[c].1 = span[c].1.max(value);
      }
    }
    // The native reader color-manages red for the display. A checker
    // pattern or swapped red and blue would fail even on a wide gamut panel.
    assert!(
      span[2].0 > 210 && span[0].1 < 65 && span[1].1 < 65,
      "{span:?}"
    );
    assert!(span.iter().all(|&(min, max)| max - min < 5), "{span:?}");
    assert_eq!(fs::read(&path).unwrap(), bytes);
  }
  fs::write(clip.media_path(root).unwrap(), b"broken").unwrap();
  assert!(crate::media::WaveformInput::clip(root, &clip).is_err());
  assert!(crate::thumbnails::Pictures::open(root, Some(&clip)).is_none());
}

#[test]
#[ignore = "verifies native playback of local alpha previews with FFmpeg"]
fn alpha_movie_preview_preserves_the_clock_and_never_replaces_the_source() {
  let temp = tempfile::tempdir().unwrap();
  let root = temp.path();
  let path = root.join("ink.mov");
  let encode = |value: &str| {
    let status = process::ffmpeg()
      .args([
        "-f",
        "lavfi",
        "-i",
        &format!("color=c={value}@0.5:s=160x90:r=30:d=1,format=rgba"),
      ])
      .args(["-pix_fmt", "argb", "-c:v", "qtrle"])
      .arg(&path)
      .status()
      .unwrap();
    assert!(status.success());
  };
  encode("red");
  let original = fs::read(&path).unwrap();
  let frames = crate::thumbnails::Pictures::open(&path, None).unwrap();
  assert_eq!(frames.info.end_ms, 1000);
  assert_eq!(frames.info.dimensions, [160, 90]);
  assert!(frames.image(999, 240).is_some());
  assert!(!root.join(".clip-review").exists());
  let preview = proxy::movie(root, &path).unwrap();
  assert_eq!(proxy::movie(root, &path).unwrap(), preview);
  let item = crate::media::prepare_file(&preview).unwrap();
  assert_eq!((item.start_ms, item.end_ms), (0, 1000));
  assert_eq!(item.dimensions, [160, 90]);
  assert!(item.thumbnail(999).is_some());
  assert_eq!(fs::read(&path).unwrap(), original);
  assert!(proxy::movie(root, &preview).is_none());
  fs::rename(&path, root.join("first.mov")).unwrap();
  encode("blue");
  assert_ne!(proxy::movie(root, &path).unwrap(), preview);
}

#[test]
fn original_music_failure_never_publishes_a_mix_or_encodes_video() {
  let work = tempfile::tempdir().unwrap();
  let song = work.path().join("track.m4a");
  let mut plan = plan(&work.path().join("missing.mp4"));
  plan.music = Some(Music {
    path: song.clone(),
    region: Some(Region::new(0..4500, 0, AudioClip::default())),
    curve: Default::default(),
    level: 100,
    solo: true,
  });
  let request = Video {
    range: 0..4500,
    audio: AudioMode::CopyMusic,
    width: 192,
    view: View::Program,
    output: work.path().join("song.mp4"),
    cache_dir: work.path().join("cache"),
    hardware: false,
  };
  let cancel = AtomicBool::new(false);
  for (codec, duration, reason) in [("aac", "5", "one frame"), ("alac", "4.5", "stereo AAC")] {
    assert!(
      Command::new("ffmpeg")
        .args([
          "-nostdin",
          "-v",
          "error",
          "-f",
          "lavfi",
          "-i",
          "anullsrc=r=48000:cl=stereo",
          "-t",
          duration,
          "-c:a",
          codec,
          "-y"
        ])
        .arg(&song)
        .status()
        .unwrap()
        .success()
    );
    let err = video(&plan, &request, &cancel, |_| {}).unwrap_err();
    assert!(err.contains(reason), "{err}");
    assert!(!request.output.exists());
    assert_eq!(fs::read_dir(&request.cache_dir).unwrap().count(), 0);
  }
}
