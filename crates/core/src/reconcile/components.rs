use super::{Owner, Part as P, order::Member, summary as show};
use crate::*;

impl Owner<'_> {
  pub(super) fn entry(&mut self, v: [&Entry; 3]) -> Entry {
    let name = self.field(P::Name, v.map(|e| &e.name), Clone::clone);
    let object = match v.map(|e| &e.object) {
      [Object::Scene2D(a), Object::Scene2D(b), Object::Scene2D(c)] => {
        Object::Scene2D(self.stage([a, b, c]))
      }
      [Object::Scene3D(a), Object::Scene3D(b), Object::Scene3D(c)] => Object::Scene3D(Scene3D {
        stage: self.stage([&a.stage, &b.stage, &c.stage]),
        lighting: self.lighting([&a.lighting, &b.lighting, &c.lighting]),
      }),
      [Object::Shot(a), Object::Shot(b), Object::Shot(c)] => Object::from(self.shot([a, b, c])),
      [
        Object::Sequence(a),
        Object::Sequence(b),
        Object::Sequence(c),
      ] => Object::Sequence(self.sequence([a, b, c])),
      [Object::Clip(a), Object::Clip(b), Object::Clip(c)] => Object::Clip(self.clip([a, b, c])),
      [Object::Title(a), Object::Title(b), Object::Title(c)] => {
        Object::Title(self.title([a, b, c]))
      }
      [Object::Media(a), Object::Media(b), Object::Media(c)] => {
        Object::Media(self.field(P::Media, [a, b, c], |m| show::media([a, b, c], m)))
      }
      [
        Object::Geometry(a),
        Object::Geometry(b),
        Object::Geometry(c),
      ] => Object::Geometry(self.field(P::Geometry, [a, b, c], |g| show::geometry([a, b, c], g))),
      [
        Object::Animation(a),
        Object::Animation(b),
        Object::Animation(c),
      ] => {
        Object::Animation(self.field(P::Animation, [a, b, c], |m| show::animation([a, b, c], m)))
      }
      _ => unreachable!("same object kind checked before descent"),
    };
    Entry { name, object }
  }

  fn stage(&mut self, v: [&Stage; 3]) -> Stage {
    Stage {
      size: self.field(P::Canvas, v.map(|s| &s.size), show::size),
      duration: self.field(P::Duration, v.map(|s| &s.duration), show::time),
      rig: self.field(P::Rig, v.map(|s| &s.rig), |r| {
        show::rig(v.map(|s| &s.rig), r)
      }),
      layers: self.list(v.map(|s| s.layers.as_slice())),
    }
  }

  fn lighting(&mut self, v: [&Lighting; 3]) -> Lighting {
    let environment = v.map(|l| (l.use_parent, l.ambient));
    let (use_parent, ambient) =
      environment[self.pick(P::Environment, &environment, |(parent, rgb)| {
        Some(format!(
          "{} · {}",
          if *parent { "Inherit" } else { "Local" },
          show::rgb(*rgb)
        ))
      })];
    Lighting {
      use_parent,
      ambient,
      lights: self.list(v.map(|l| l.lights.as_slice())),
    }
  }

  /// Compare named controls independently when the pass exists in all
  /// three versions. Its position remains part of the ordered post stack.
  /// Removing a grade on one side and changing it on the other must still
  /// present the complete alternatives to the reviewer.
  fn post(&mut self, v: [&Vec<Effect>; 3]) -> Vec<Effect> {
    use std::collections::BTreeMap;
    let stack = |values: [&Vec<Effect>; 3], this: &mut Owner| {
      this.field(P::Post, values, |p| {
        show::post(values.map(Vec::as_slice), p)
      })
    };
    let maps = v.map(|list| {
      list
        .iter()
        .filter_map(Effect::grade)
        .collect::<BTreeMap<_, _>>()
    });
    let mut grades = BTreeMap::new();
    for (&id, &grade) in &maps[0] {
      if let (Some(&work), Some(&head)) = (maps[1].get(id), maps[2].get(id))
        && (work != grade || head != grade)
      {
        let mut item = Owner {
          review: self.review,
          object: self.object,
          item: Some(id),
        };
        let all = [grade, work, head];
        let merged = item.field(P::Grade, all, |g| show::grade(all, g));
        grades.insert(id, merged);
      }
    }
    if grades.is_empty() {
      return stack(v, self);
    }
    let normalized = v.map(|original| {
      let mut items = original.clone();
      for effect in &mut items {
        if let Effect::Grade { id, grade } = effect
          && grades.contains_key(id)
        {
          **grade = maps[0][id].clone();
        }
      }
      items
    });
    let mut post = stack(normalized.each_ref(), self);
    for effect in &mut post {
      if let Effect::Grade { id, grade } = effect
        && let Some(value) = grades.remove(id)
      {
        **grade = value;
      }
    }
    post
  }

  fn shot(&mut self, v: [&Shot; 3]) -> Shot {
    let input = v.map(|s| (&s.source, s.offset, s.duration));
    let (source, offset, duration) = input[self.pick(P::ShotInput, &input, |(id, t, d)| {
      Some(show::input(id, *t, *d))
    })];
    let cameras = v.map(|s| Camera {
      lens: None,
      ..s.camera
    });
    let mut camera = self.field(P::Camera, cameras.each_ref(), |c| {
      show::camera(cameras.each_ref(), c)
    });
    let focus = v.map(|s| (s.camera.lens, &s.focus_target));
    let (lens, target) =
      focus[self.pick(P::Lens, &focus, |(l, a)| Some(show::lens(*l, a.as_ref())))];
    camera.lens = lens;
    Shot {
      time_map: self.field(P::TimeMap, v.map(|s| &s.time_map), |m| {
        show::time_map(v.map(|s| &s.time_map), m)
      }),
      source: source.clone(),
      offset,
      duration,
      camera,
      focus_target: target.clone(),
      size: self.field(P::Canvas, v.map(|s| &s.size), show::size),
      tracking: self.field(P::Tracking, v.map(|s| &s.tracking), |t| {
        show::tracking(t.as_ref())
      }),
      motion: self.field(P::Motion, v.map(|s| &s.motion), |m| {
        show::motion(v.map(|s| s.motion.as_ref()), m.as_ref())
      }),
      post: self.post(v.map(|s| &s.post)),
    }
  }

  fn sequence(&mut self, v: [&Sequence; 3]) -> Sequence {
    Sequence {
      size: self.field(P::Canvas, v.map(|s| &s.size), show::size),
      frame_duration: self.field(P::FrameDuration, v.map(|s| &s.frame_duration), |t| {
        format!("{:.3} fps", 1. / t.as_seconds())
      }),
      shots: self.list(v.map(|s| s.shots.as_slice())),
      audio: self.list(v.map(|s| s.audio.as_slice())),
      post: self.post(v.map(|s| &s.post)),
    }
  }

  fn clip(&mut self, v: [&Clip; 3]) -> Clip {
    let input = v.map(|c| (&c.source, c.span));
    let (source, span) = input[self.pick(P::Selection, &input, |(id, s)| {
      Some(show::input(id, s.start, s.duration))
    })];
    Clip {
      source: source.clone(),
      span,
      description: self.field(P::Description, v.map(|c| &c.description), Clone::clone),
      moments: self.field(P::Moments, v.map(|c| &c.moments), |m| {
        show::moments(v.map(|c| c.moments.as_slice()), m)
      }),
      suggested_camera: self.field(P::SuggestedCamera, v.map(|c| &c.suggested_camera), |path| {
        show::suggestion(v.map(|c| c.suggested_camera.as_ref()), path.as_ref())
      }),
      image_quality: self.field(P::ImageQuality, v.map(|c| &c.image_quality), |q| {
        q.map_or_else(|| "Unrated".to_owned(), |v| v.to_string())
      }),
    }
  }

  fn title(&mut self, v: [&Title; 3]) -> Title {
    let styles = v.map(|t| {
      (
        &t.font,
        t.font_size,
        t.color,
        t.align,
        t.line_height,
        t.tracking,
      )
    });
    let (font, font_size, color, align, line_height, tracking) =
      styles[self.pick(P::Style, &styles, |s| {
        Some(show::style(styles.each_ref(), s))
      })];
    Title {
      text: self.field(P::TitleText, v.map(|t| &t.text), Clone::clone),
      size: self.field(P::Canvas, v.map(|t| &t.size), show::size),
      font: font.clone(),
      font_size,
      color,
      align,
      line_height,
      tracking,
    }
  }
}

impl Member for Layer {
  const ITEM: P = P::Layer;
  const ORDER: P = P::LayerOrder;
  fn id(&self) -> &Id {
    &self.id
  }
  fn label(&self) -> String {
    let input = show::input(&self.source, self.offset, self.span.duration);
    match &self.name {
      Some(name) => format!("{name} · {input}"),
      None => input,
    }
  }
  fn combine(owner: &mut Owner<'_>, v: [&Self; 3]) -> Self {
    let inputs = v.map(|l| (&l.source, l.span, l.offset));
    let (source, span, offset) = inputs[owner.pick(P::LayerInput, &inputs, |s| {
      Some(show::timed(inputs.each_ref(), s))
    })];
    Self {
      id: v[0].id.clone(),
      source: source.clone(),
      span,
      offset,
      time_map: owner.field(P::TimeMap, v.map(|s| &s.time_map), |m| {
        show::time_map(v.map(|s| &s.time_map), m)
      }),
      transform: owner.field(P::Transform, v.map(|l| &l.transform), |t| {
        show::transform(v.map(|l| &l.transform), t)
      }),
      controls: owner.field(P::LayerControls, v.map(|l| &l.controls), |set| {
        show::controls(v.map(|l| l.controls.as_ref()), set.as_ref())
      }),
      name: owner.field(P::LayerName, v.map(|l| &l.name), |name| {
        name.clone().unwrap_or_else(|| "Automatic".to_owned())
      }),
      blend_space: owner.field(P::BlendSpace, v.map(|l| &l.blend_space), |s| {
        s.label().to_owned()
      }),
      blend: owner.field(P::Blend, v.map(|l| &l.blend), |mode| format!("{mode:?}")),
      opacity: owner.field(P::Opacity, v.map(|l| &l.opacity), |v| {
        format!("{:.1}%", v * 100.)
      }),
      visible: owner.field(P::Visibility, v.map(|l| &l.visible), |v| {
        if *v {
          "Visible".into()
        } else {
          "Hidden".into()
        }
      }),
      mesh: owner.field(P::Mesh, v.map(|l| &l.mesh), |m| {
        show::mesh(v.map(|s| s.mesh.as_ref()), m.as_ref())
      }),
      motion: owner.field(P::Motion, v.map(|l| &l.motion), |m| {
        show::motion(v.map(|s| s.motion.as_ref()), m.as_ref())
      }),
      material: owner.field(P::Material, v.map(|l| &l.material), |m| {
        show::material_changes(v.map(|l| &l.material), m.as_ref())
      }),
    }
  }
}

impl Member for Light {
  const ITEM: P = P::Light;
  const ORDER: P = P::LightOrder;
  fn id(&self) -> &Id {
    &self.id
  }
  fn label(&self) -> String {
    show::light(self)
  }
  fn combine(owner: &mut Owner<'_>, v: [&Self; 3]) -> Self {
    owner.field(P::Light, v, |l| show::light_changes(v, l))
  }
}

impl Member for Placement {
  const ITEM: P = P::Placement;
  const ORDER: P = P::ShotOrder;
  fn id(&self) -> &Id {
    &self.id
  }
  fn label(&self) -> String {
    self.shot.to_string()
  }
  fn combine(owner: &mut Owner<'_>, v: [&Self; 3]) -> Self {
    Self {
      id: v[0].id.clone(),
      shot: owner.field(P::PlacementSource, v.map(|p| &p.shot), ToString::to_string),
      transition: owner.field(P::Transition, v.map(|p| &p.transition), |t| {
        show::transition(t.as_ref())
      }),
    }
  }
}

impl Member for Sound {
  const ITEM: P = P::Sound;
  const ORDER: P = P::AudioOrder;
  fn id(&self) -> &Id {
    &self.id
  }
  fn label(&self) -> String {
    show::input(&self.source, self.offset, self.span.duration)
  }
  fn combine(owner: &mut Owner<'_>, v: [&Self; 3]) -> Self {
    let inputs = v.map(|s| (&s.source, s.span, s.offset));
    let (source, span, offset) = inputs[owner.pick(P::SoundInput, &inputs, |s| {
      Some(show::timed(inputs.each_ref(), s))
    })];
    Self {
      id: v[0].id.clone(),
      source: source.clone(),
      span,
      offset,
      gain: owner.field(P::Gain, v.map(|s| &s.gain), |gain| format!("{gain}×")),
      balance: owner.field(P::Balance, v.map(|s| &s.balance), |b| format!("{b:+}")),
      low_cut_hz: owner.field(P::LowCut, v.map(|s| &s.low_cut_hz), |hz| {
        if *hz == 0 {
          "Off".into()
        } else {
          format!("{hz} Hz")
        }
      }),
      envelope: owner.field(P::Envelope, v.map(|s| &s.envelope), |current| {
        show::envelope(v.map(|s| &s.envelope), current)
      }),
    }
  }
}
