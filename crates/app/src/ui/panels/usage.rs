//! Direct clips in a recording and authored uses in sequences have
//! different meanings. Counts belong to the edit, independent of the
//! frame currently under the playhead or inspected in the monitor.
use super::*;
use crate::library::{Selection, UseCounts};
use crate::model::UseSummary;
use review_core::SourceUsage;

impl UseSummary {
  pub(in crate::ui) fn matching_label(self) -> String {
    let shots = count_label(self.matching_shots, "shot");
    if self.matches != self.project_uses {
      format!("{shots} · {} of {} uses", self.matches, self.project_uses)
    } else if self.matches != self.matching_shots {
      format!("{shots} · {}", count_label(self.matches, "use"))
    } else {
      shots
    }
  }

  pub(in crate::ui) fn exclusions(self) -> String {
    let e = self.excluded;
    [
      (e.zero_opacity, "transparent"),
      (e.disabled, "disabled"),
      (e.outside_sample, "outside this frame"),
      (e.other_sequences, "in other sequences"),
      (e.outside_shots, "outside shots"),
    ]
    .into_iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, why)| format!("{n} {why}"))
    .collect::<Vec<_>>()
    .join(" · ")
  }
}

impl UseCounts {
  pub(super) fn describe(self, text: &mut String) {
    if let Some(total) = self.project {
      text.push_str(&format!(" · {} in project", count_label(total, "use")));
    }
    if let Some(here) = self.sequence {
      text.push_str(&format!(" · {} in this sequence", count_label(here, "use")));
    }
  }

  /// The default is the project total. Explicit usage filters and sort
  /// orders follow their own scope and can include a meaningful zero.
  fn displayed(self, filter: Option<&Selection>) -> Option<usize> {
    let selection = filter.filter(|s| s.counts());
    if selection.is_some_and(|s| s.usage == Some(SourceUsage::Unused)) {
      return None;
    }
    if selection.is_some_and(|s| s.here) {
      self.sequence
    } else {
      self.project.filter(|n| *n > 0 || selection.is_some())
    }
  }
}

impl Review {
  pub(super) fn use_badge(
    &self,
    id: &Id,
    uses: UseCounts,
    filter: Option<&Selection>,
  ) -> Option<Div> {
    let n = uses.displayed(filter)?;
    let checked = uses.sequence.is_some_and(|count| count > 0);
    let number = if n > 999 {
      "×999+".to_owned()
    } else {
      format!("×{n}")
    };
    let mark = row()
      .flex_none()
      .gap(px(1.))
      .when(checked, |el| el.child(Icon::Check.draw(MINT, 11.)))
      .child(mono(number, if checked { MINT } else { TEXT }, 10.));
    let location = if filter.is_some() { "source" } else { "trim" };
    let state = if checked { "here" } else { "total" };
    Some(self.trace_control(format!("{location}-{state}-{n}-{id}"), mark))
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use review_core::SourceOrder;

  #[test]
  fn pending_uses_are_distinct_from_zero_and_from_a_scoped_count() {
    let mut s = Selection::default();
    let mut uses = UseCounts::default();
    assert_eq!(uses.displayed(None), None);
    uses.project = Some(4);
    assert_eq!(uses.displayed(Some(&s)), Some(4));
    s.order = SourceOrder::Uses;
    s.here = true;
    assert_eq!(uses.displayed(Some(&s)), None);
    uses.sequence = Some(0);
    assert_eq!(uses.displayed(Some(&s)), Some(0));
    s.usage = Some(SourceUsage::Unused);
    assert_eq!(uses.displayed(Some(&s)), None);
    assert_eq!(uses.displayed(None), Some(4));
    uses.project = Some(0);
    assert_eq!(uses.displayed(None), None);
    s.here = false;
    s.usage = None;
    assert_eq!(uses.displayed(Some(&s)), Some(0));
  }
}
