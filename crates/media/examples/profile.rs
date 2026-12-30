//! Measure a preview worker up to the handoff of a native monitor frame.
//! Excludes UI, display refresh and file export. Use --tagged for BT.709.
use anyhow::{Result, ensure};
use review_core::*;
use review_media::{Engine, MediaRoot};
use std::{path::Path, process::Command, time::Instant};

const HD: Size = Size {
  width: 1920,
  height: 1080,
};
const END: Time = Time::seconds(4);

fn id(name: &str) -> Id {
  name.parse().unwrap()
}

fn create(name: &str, object: Object) -> Edit {
  Edit::Create {
    id: id(name),
    name: name.into(),
    object,
  }
}

fn fixture(dir: &Path) -> Result<MediaRoot> {
  let mut source = Command::new("ffmpeg");
  source.args([
    "-v",
    "error",
    "-f",
    "lavfi",
    "-i",
    "testsrc2=size=3840x2160:rate=60:duration=4",
    "-c:v",
    "libx264",
    "-threads",
    "4",
    "-pix_fmt",
    "yuv420p",
    "-g",
    "60",
    "-preset",
    "ultrafast",
    "-crf",
    "20",
  ]);
  if std::env::args().any(|s| s == "--tagged") {
    source.args([
      "-colorspace",
      "bt709",
      "-color_trc",
      "bt709",
      "-color_primaries",
      "bt709",
      "-color_range",
      "tv",
    ]);
  }
  let status = source.arg(dir.join("source.mp4")).status()?;
  ensure!(status.success(), "could not generate the test pattern");
  image::RgbaImage::from_fn(512, 512, |x, y| {
    let dx = x as f32 - 256.;
    let dy = y as f32 - 256.;
    image::Rgba([40, 194, 233, (248.0 - dx.hypot(dy)).clamp(0., 130.) as u8])
  })
  .save(dir.join("overlay.png"))?;
  MediaRoot::new(dir)
}

fn project(root: &MediaRoot, layered: bool) -> Result<Project> {
  let plane = |name: &str| Layer {
    controls: None,
    name: None,
    blend: Default::default(),
    blend_space: Default::default(),
    time_map: Default::default(),
    material: None,
    id: id(name),
    source: id(name),
    span: Span {
      start: Time::ZERO,
      duration: END,
    },
    offset: Time::ZERO,
    transform: Transform::full(HD),
    opacity: 1.,
    visible: true,
    mesh: None,
    motion: None,
  };
  let mut front = plane("overlay");
  front.transform.width = 720.;
  front.transform.height = 720.;
  front.mesh = Some(Mesh {
    columns: 3,
    rows: 3,
    amount: 0.,
    offsets: (0..9)
      .map(|i| if i == 4 { [0.23, -0.18] } else { [0., 0.] })
      .collect(),
  });
  front.motion = Some(Motion::Inline {
    animation: Animation {
      duration: END,
      channels: [(Property::Deformation, 0., 1.), (Property::X, -600., 600.)]
        .map(|(property, start, end)| Channel {
          target: None,
          property,
          keys: [(Time::ZERO, start), (END, end)]
            .map(|(at, value)| Key {
              at,
              value,
              easing: Easing::Smooth,
            })
            .into(),
        })
        .into(),
    },
  });
  let shot = |offset| {
    Object::from(Shot {
      time_map: Default::default(),
      focus_target: None,
      tracking: None,
      source: id(if layered { "scene" } else { "video" }),
      size: HD,
      duration: Time::seconds(2),
      offset,
      camera: Camera::default(),
      motion: None,
      post: if layered {
        vec![
          Effect::Exposure {
            stops: (-0.25).into(),
          },
          Effect::Contrast { amount: 1.1.into() },
        ]
      } else {
        vec![]
      },
    })
  };
  Ok(
    Project::default().edit(&[
      create("video", Object::Media(root.import("source.mp4", false)?)),
      create("overlay", Object::Media(root.import("overlay.png", false)?)),
      create(
        "scene",
        Object::Scene2D(Stage {
          rig: Default::default(),
          size: HD,
          duration: END,
          layers: vec![plane("video"), front],
        }),
      ),
      // This cut forces a backward seek in the same long-GOP decoder.
      create("late", shot(Time::seconds(2))),
      create("early", shot(Time::ZERO)),
      create(
        "film",
        Object::Sequence(Sequence {
          post: Vec::new(),
          size: HD,
          frame_duration: Time::new(1, 60)?,
          shots: ["late", "early"]
            .map(|s| Placement {
              transition: None,
              id: id(s),
              shot: id(s),
            })
            .into(),
          audio: vec![],
        }),
      ),
    ])?,
  )
}

fn stats(label: &str, mut times: Vec<f64>) {
  let n = times.len();
  let average = times.iter().sum::<f64>() / n as f64;
  let over = times.iter().filter(|t| **t > 1000. / 60.).count();
  times.sort_by(f64::total_cmp);
  let p = |percent: usize| times[(n * percent).div_ceil(100) - 1];
  println!(
    "{label}: n={n} mean_ms={average:.2} p50_ms={:.2} p95_ms={:.2} p99_ms={:.2} max_ms={:.2} over_frame_budget={over}",
    p(50),
    p(95),
    p(99),
    p(100)
  );
}

fn measure(root: MediaRoot, layered: bool) -> Result<()> {
  let project = project(&root, layered)?;
  let seq = id("film");
  let start = Instant::now();
  let mut engine = Engine::new(root)?;
  let setup = start.elapsed().as_secs_f64() * 1000.;
  let adapter = engine.renderer.gpu().device.adapter_info();
  println!(
    "adapter {:?} via {:?}",
    adapter.device_type, adapter.backend
  );
  let mut decode = Vec::new();
  let mut upload = Vec::new();
  #[cfg(windows)]
  let mut stages: [Vec<f64>; 3] = Default::default();
  #[cfg(windows)]
  let mut reused = 0;
  let mut transfer = Vec::new();
  let mut peak = 0;
  let mut planar = 0;
  let mut present = |i: u64| -> Result<f64> {
    engine.start_measurement();
    let start = Instant::now();
    let frame = project.frame(&seq, Time::new(i, 60)?)?;
    let rendered = engine.render(&project, &frame, HD)?;
    let surface = engine.display.preview(engine.renderer.gpu(), &rendered)?;
    std::hint::black_box(surface);
    let elapsed = start.elapsed().as_secs_f64() * 1000.;
    let sample = engine.finish_measurement().unwrap();
    if let Some(memory) = review_media::process_memory() {
      peak = peak.max(memory.resident);
    }
    if i != 0 && i != 120 && decode.len() < 238 {
      decode.push(sample.inputs.reader.read_us as f64 / 1000.);
      upload.push(sample.inputs.reader.import_us as f64 / 1000.);
      #[cfg(windows)]
      {
        let cost = sample.inputs.reader.upload;
        reused += cost.reused;
        for (stage, us) in stages
          .iter_mut()
          .zip([cost.allocate_us, cost.copy_us, cost.submit_us])
        {
          stage.push(us as f64 / 1000.);
        }
      }
      transfer.push(sample.presentation.wait_us as f64 / 1000.);
      planar += sample.inputs.planar_inputs;
    }
    Ok(elapsed)
  };
  let first = present(0)?;
  let mut continuous = vec![];
  let mut cut = 0.;
  for i in 1..240 {
    let ms = present(i)?;
    if i == 120 {
      cut = ms
    } else {
      continuous.push(ms);
    }
  }
  let mut seeks = vec![];
  for i in 0..24 {
    seeks.push(present((i * 83 + 55) % 240)?);
  }
  let label = if layered {
    "mesh and two image passes"
  } else {
    "direct"
  };
  println!(
    "{label}: setup_ms={setup:.2} first_ms={first:.2} cut_ms={cut:.2} intermediate_textures={}",
    engine.renderer.target_allocations()
  );
  stats("continuous", continuous);
  println!(
    "continuous planar_inputs={planar} peak_resident_mib={}",
    peak >> 20
  );
  stats("decode", decode);
  stats("upload", upload);
  #[cfg(windows)]
  {
    println!("upload buffers reused={reused}");
    for (label, times) in ["allocate", "copy", "submit"].into_iter().zip(stages) {
      stats(label, times);
    }
  }
  stats("transfer wait", transfer);
  stats("seek", seeks);
  Ok(())
}

fn main() -> Result<()> {
  let dir = tempfile::tempdir()?;
  let root = fixture(dir.path())?;
  measure(root.clone(), false)?;
  measure(root, true)
}
