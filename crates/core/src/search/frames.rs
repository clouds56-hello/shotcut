//! Keep one row per asset or clip, even for a long animation. A file
//! query names a specific member and can land inside a trimmed first hold.
use super::{Row, SearchTerms, normalize};
use crate::{FrameMember, FrameSequence, NumberedPng, Time};

#[derive(Clone)]
pub(super) struct Render {
  step: Time,
  count: usize,
  label: Option<String>,
}

impl Render {
  pub(super) fn new(frames: &FrameSequence, label: Option<&str>) -> Self {
    Self {
      step: frames.frame_duration,
      count: frames.members.len(),
      label: label.map(normalize),
    }
  }
}

impl Row {
  pub(super) fn member(&self, terms: &SearchTerms) -> Option<(Time, FrameMember)> {
    let render = self.render.as_ref()?;
    let name = NumberedPng::parse(self.path.as_ref()?)?;
    let first = name.number(0)?;
    let start = self.facts.source_start.unwrap_or_default();
    let duration = self.facts.duration?;
    terms.0.iter().find_map(|word| {
      let literal = word.strip_prefix('#');
      let number = if let Some(digits) = literal {
        digits.parse::<u64>().ok()?
      } else {
        let stem = word.strip_suffix(".png").unwrap_or(word);
        let offset = stem.trim_end_matches(|c: char| c.is_ascii_digit()).len();
        if offset == 0 && stem == word {
          return None;
        }
        stem[offset..].parse::<u64>().ok()?
      };
      let index = usize::try_from(number.checked_sub(first)?).ok()?;
      if index >= render.count {
        return None;
      }
      let path = name.member(index)?;
      let normalized = normalize(&path);
      if literal.is_none() {
        // A number in a name or a year in a note should not turn a text
        // search into a seek. Accept #N, a matching stem or a file suffix.
        let candidate = word.strip_suffix(".png").unwrap_or(word);
        let stem = normalized.strip_suffix(".png")?;
        let qualified = |folder: &str| format!("{folder}/{stem}").ends_with(candidate);
        if !(stem.ends_with(candidate)
          || self
            .folder
            .as_ref()
            .is_some_and(|id| qualified(&normalize(id.as_str())))
          || render.label.as_deref().is_some_and(qualified))
        {
          return None;
        }
      }
      if !terms
        .0
        .iter()
        .all(|other| other == word || self.text.0.contains(other) || normalized.contains(other))
      {
        return None;
      }
      let at = render.step.times(index as u64).ok()?;
      let next = render.step.times(index as u64 + 1).ok()?;
      if next <= start {
        return None;
      }
      let local = at.max(start).boundary_since(start).ok()?;
      if local >= duration {
        return None;
      }
      Some((
        local,
        FrameMember {
          index,
          number,
          path,
          at,
        },
      ))
    })
  }
}
