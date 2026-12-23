//! The owning scene has already been filtered by its eyes and solo. An
//! active subject can reach the screen through more than one filmed
//! insert, overlay or side of a transition. Keep all of those paths.
use super::*;

pub(super) struct Subject<'a>(&'a Id);

impl Filter<'_> {
  pub(super) fn subject(&self) -> Option<Subject<'_>> {
    // An unmatched shot or revision keeps its normal context. Output
    // solos only filter siblings in their own overlay stack.
    if !self.reading?.inspect_alpha() {
      return None;
    }
    let owner = self.settings.solo.as_ref()?.key().0;
    self.project.get(owner).ok()?.object.stage()?;
    Some(Subject(owner))
  }
}

impl Subject<'_> {
  pub(super) fn frame(&self, frame: &mut Frame) {
    for (_, picture) in frame.pictures_mut() {
      self.picture(picture);
    }
    self.post(&mut frame.post);
  }

  pub(super) fn picture(&self, picture: &mut Picture) -> bool {
    let filmed = self.content(&mut picture.content);
    if !filmed {
      // The subject may only occur in a screen overlay or in the
      // other shot. Retain gate size, both clocks and the blend.
      picture.content = Content::Transparent {
        size: picture.content.size(),
      };
    }
    let overlaid = self.post(&mut picture.post);
    filmed || overlaid
  }

  fn post(&self, post: &mut Vec<ResolvedEffect>) -> bool {
    let mut found = false;
    post.retain_mut(|effect| {
      let Effect::Overlay { layer } = effect else {
        return true;
      };
      let keep = self.content(&mut layer.content);
      found |= keep;
      keep
    });
    found
  }

  fn content(&self, content: &mut Content) -> bool {
    match content {
      Content::Scene {
        scene,
        layers,
        links,
        ..
      } => {
        if scene == self.0 {
          // Keep the whole performance inside the selected placement,
          // including its own processing. Parts with closed eyes stay hidden.
          return true;
        }
        layers.retain_mut(|layer| self.content(&mut layer.content));
        if !links.is_empty() {
          let kept: BTreeSet<_> = layers.iter().map(|l| &l.layer).collect();
          links.retain(|link| kept.contains(&link.layer));
        }
        !layers.is_empty()
      }
      Content::Geometry { texture, .. } => texture.as_deref_mut().is_some_and(|t| self.content(t)),
      Content::Filmed { picture, .. } => self.picture(picture),
      Content::Transparent { .. }
      | Content::Media { .. }
      | Content::Panorama { .. }
      | Content::Chart { .. } => false,
    }
  }
}
