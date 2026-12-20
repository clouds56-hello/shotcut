use crate::*;
use serde::Serialize;

/// A complete sample in sequence time. Renderers consume only resolved data.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Frame {
  pub sequence: Id,
  pub at: Time,
  pub size: Size,
  pub placement: Id,
  pub picture: Picture,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub transition: Option<Outgoing>,
  pub audio: Vec<AudioSample>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Picture {
  pub shot: Id,
  pub at: Time,
  pub size: Size,
  pub camera: Camera,
  pub content: Content,
  pub post: Vec<Effect>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Content {
  Media {
    input: Sample,
    size: Size,
  },
  Scene {
    scene: Id,
    at: Time,
    size: Size,
    layers: Vec<Plane>,
  },
  Filmed {
    clip: Id,
    picture: Box<Picture>,
  },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Plane {
  pub layer: Id,
  pub mesh: Option<Mesh>,
  pub transform: Transform,
  pub opacity: f64,
  pub content: Content,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Sample {
  pub media: Id,
  pub clip: Option<Id>,
  pub at: Time,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AudioSample {
  pub placement: Id,
  pub input: Sample,
  pub gain: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SoundRegion {
  pub placement: Id,
  pub span: Span,
  pub source: Sample,
  pub gain: f64,
}

impl Content {
  pub fn size(&self) -> Size {
    match self {
      Self::Media { size, .. } | Self::Scene { size, .. } => *size,
      Self::Filmed { picture, .. } => picture.size,
    }
  }

  fn collect<'a>(&'a self, inputs: &mut Vec<&'a Sample>) {
    match self {
      Self::Media { input, .. } => inputs.push(input),
      Self::Scene { layers, .. } => {
        for layer in layers {
          layer.content.collect(inputs)
        }
      }
      Self::Filmed { picture, .. } => picture.content.collect(inputs),
    }
  }
}

impl Picture {
  pub fn sources(&self) -> Vec<&Sample> {
    let mut inputs = Vec::new();
    self.content.collect(&mut inputs);
    inputs
  }
}

/// During an overlap the incoming placement owns the sequence cursor.
/// The outgoing clock continues from the tail of its original full span.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Outgoing {
  pub placement: Id,
  pub picture: Picture,
  pub blend: Blend,
  pub duration: Time,
  pub progress: f64,
}

impl Frame {
  pub fn sources(&self) -> Vec<&Sample> {
    let mut sources = vec![];
    if let Some(transition) = &self.transition {
      transition.picture.content.collect(&mut sources);
      if transition.progress <= 0. {
        return sources;
      }
    }
    self.picture.content.collect(&mut sources);
    sources
  }
}

impl Project {
  pub fn frame(&self, sequence: &Id, at: Time) -> Result<Frame, Error> {
    let seq = self.sequence(sequence)?;
    let current = self.cut_at(sequence, at)?;
    let local = at.minus(current.span.start)?;
    let mut evaluator = Evaluator {
      project: self,
      remaining: 65_536,
    };
    let transition = if let Some((t, progress)) = current.transition_at(at) {
      let previous = self.placement(sequence, &t.from)?;
      Some(Outgoing {
        placement: t.from.clone(),
        picture: evaluator.picture(&previous.shot, at.minus(previous.span.start)?)?,
        blend: t.blend,
        duration: t.duration,
        progress,
      })
    } else {
      None
    };
    Ok(Frame {
      sequence: sequence.clone(),
      at,
      size: seq.size,
      placement: current.placement.clone(),
      picture: evaluator.picture(&current.shot, local)?,
      transition,
      audio: self.audio(sequence, at)?,
    })
  }

  pub fn audio(&self, sequence: &Id, at: Time) -> Result<Vec<AudioSample>, Error> {
    let mut result = vec![];
    for sound in &self.sequence(sequence)?.audio {
      if let Some(local) = sound.span.local(at)? {
        let input = self.sample(&sound.source, sound.offset.plus(local)?)?;
        result.push(AudioSample {
          placement: sound.id.clone(),
          input,
          gain: sound.gain,
        });
      }
    }
    Ok(result)
  }

  pub fn sound_regions(&self, sequence: &Id) -> Result<Vec<SoundRegion>, Error> {
    self
      .sequence(sequence)?
      .audio
      .iter()
      .map(|a| {
        Ok(SoundRegion {
          placement: a.id.clone(),
          span: a.span,
          source: self.sample(&a.source, a.offset)?,
          gain: a.gain,
        })
      })
      .collect()
  }

  /// Inspect an individual asset or selection without adding a synthetic
  /// shot to the document. Source inspection has its own local clock.
  pub fn source_at(&self, id: &Id, at: Time) -> Result<Content, Error> {
    if self.duration(id)?.is_some_and(|end| at >= end) {
      return Err(invalid(id, "outside source duration"));
    }
    if !matches!(
      &self.get(id)?.object,
      Object::Media(_) | Object::Scene2D(_) | Object::Clip(_)
    ) {
      return Err(invalid(id, "expected visual media, a clip or a scene"));
    }
    Evaluator {
      project: self,
      remaining: 65_536,
    }
    .content(id, at)
  }

  /// Select the sound in a single recording or saved selection.
  pub fn source_sound(&self, id: &Id) -> Result<Option<SoundRegion>, Error> {
    let input = self.sample(id, Time::ZERO)?;
    if !matches!(
      &self.get(&input.media)?.object,
      Object::Media(Media {
        media: MediaKind::Audio { .. }
          | MediaKind::Video {
            has_audio: true,
            ..
          },
        ..
      })
    ) {
      return Ok(None);
    }
    Ok(Some(SoundRegion {
      placement: id.clone(),
      span: Span {
        start: Time::ZERO,
        duration: self
          .duration(id)?
          .ok_or_else(|| invalid(id, "missing sound duration"))?,
      },
      source: input,
      gain: 1.,
    }))
  }

  fn sample(&self, id: &Id, at: Time) -> Result<Sample, Error> {
    if let Object::Clip(c) = &self.get(id)?.object {
      Ok(Sample {
        media: c.source.clone(),
        clip: Some(id.clone()),
        at: c.span.start.plus(at)?,
      })
    } else {
      Ok(Sample {
        media: id.clone(),
        clip: None,
        at,
      })
    }
  }

  pub fn picture(&self, shot: &Id, at: Time) -> Result<Picture, Error> {
    // Bound expansion of graphs in which repeated placements share inputs.
    Evaluator {
      project: self,
      remaining: 65_536,
    }
    .picture(shot, at)
  }
}

struct Evaluator<'a> {
  project: &'a Project,
  remaining: usize,
}

impl Evaluator<'_> {
  fn picture(&mut self, id: &Id, at: Time) -> Result<Picture, Error> {
    let shot = self.project.shot(id)?;
    if at >= shot.duration {
      return Err(invalid(id, "time outside the shot"));
    }
    Ok(Picture {
      shot: id.clone(),
      at,
      size: shot.size,
      camera: self.project.camera_at(shot, at)?,
      content: self.content(&shot.source, shot.offset.plus(at)?)?,
      post: shot.post.clone(),
    })
  }

  fn content(&mut self, id: &Id, at: Time) -> Result<Content, Error> {
    self.remaining = self
      .remaining
      .checked_sub(1)
      .ok_or_else(|| invalid(id, "too many inputs in one frame"))?;
    let input = self.project.sample(id, at)?;
    match &self.project.get(&input.media)?.object {
      Object::Media(m) => {
        let size = match m.media {
          MediaKind::Video { size, .. } => size,
          MediaKind::Image { size } => size,
          MediaKind::Audio { .. } => return Err(invalid(id, "expected picture input")),
        };
        Ok(Content::Media { input, size })
      }
      Object::Scene2D(s) => {
        let mut layers = Vec::new();
        for layer in &s.layers {
          if layer.visible
            && let Some(local) = layer.span.local(at)?
          {
            let (transform, opacity, mesh) = self.project.layer_at(layer, local)?;
            if opacity == 0. {
              continue;
            }
            layers.push(Plane {
              layer: layer.id.clone(),
              transform,
              opacity,
              mesh,
              content: self.content(&layer.source, layer.offset.plus(local)?)?,
            });
          }
        }
        // Stable sort preserves the authored paint order at equal depth.
        layers.sort_by(|a, b| a.transform.z.total_cmp(&b.transform.z));
        Ok(Content::Scene {
          scene: id.clone(),
          at,
          size: s.size,
          layers,
        })
      }
      Object::Shot(_) => Ok(Content::Filmed {
        clip: id.clone(),
        picture: Box::new(self.picture(&input.media, input.at)?),
      }),
      _ => Err(invalid(id, "unsupported picture input")),
    }
  }
}
