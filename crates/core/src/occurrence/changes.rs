//! A comparison can contain hundreds of changes inside a single shot.
//! Walk each placement once on each side. Match by placement ID even
//! when the shot, source, time or displayed name has changed.
use super::*;
use crate::{ComponentChange, Cut, Part};

/// One use of a shot on a particular revision's sequence clock.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ChangedUse {
  /// One-based position on this side, including repeated uses.
  pub number: usize,
  pub shot: Id,
  pub span: Span,
  /// Union of occupied intervals. A matching placement may survive on
  /// this side without containing the changed layer or input.
  pub ranges: Vec<Span>,
  /// A representative frame inside the longest affected interval.
  pub at: Option<Time>,
}

impl ChangedUse {
  pub fn covers(&self, at: Time) -> bool {
    let end = self.ranges.partition_point(|s| s.start <= at);
    end > 0 && self.ranges[end - 1].local(at).ok().flatten().is_some()
  }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ChangedShot {
  pub placement: Id,
  pub before: Option<ChangedUse>,
  pub after: Option<ChangedUse>,
  /// Picture-related indices, zero-based in the unfiltered component comparison.
  pub components: Vec<usize>,
}

impl ChangedShot {
  /// Prefer the working clock. A removed placement or a layer trimmed
  /// entirely out of the working placement still has a destination.
  pub fn destination(&self) -> Option<(bool, &ChangedUse, Time)> {
    for (earlier, side) in [(false, &self.after), (true, &self.before)] {
      if let Some(side) = side
        && let Some(at) = side.at
      {
        return Some((earlier, side, at));
      }
    }
    None
  }
}

#[derive(Default)]
struct Hit {
  components: BTreeSet<usize>,
  ranges: Vec<Span>,
}

impl Hit {
  fn add(
    &mut self,
    span: Span,
    indices: &[usize],
    budget: &mut usize,
    id: &Id,
  ) -> Result<(), Error> {
    if indices.is_empty() {
      return Ok(());
    }
    *budget = budget
      .checked_sub(indices.len())
      .ok_or_else(|| invalid(id, "too many shot changes to inspect together"))?;
    self.components.extend(indices);
    self.ranges.push(span);
    Ok(())
  }

  fn finish(
    mut self,
    number: usize,
    cut: &Cut,
    frame: Time,
  ) -> Result<(ChangedUse, BTreeSet<usize>), Error> {
    self.ranges.sort_unstable_by_key(|s| s.start);
    let mut ranges = Vec::<Span>::new();
    for span in self.ranges {
      if let Some(last) = ranges.last_mut()
        && span.start <= last.end()?
      {
        if span.end()? > last.end()? {
          last.duration = span.end()?.minus(last.start)?;
        }
      } else {
        ranges.push(span);
      }
    }
    let at = ranges
      .iter()
      .rev()
      .max_by_key(|s| s.duration)
      .map(|span| representative(*span, frame))
      .transpose()?;
    Ok((
      ChangedUse {
        number,
        shot: cut.shot.clone(),
        span: cut.span,
        ranges,
        at,
      },
      self.components,
    ))
  }
}

// Prefer an actual frame boundary. A hard cut can be shorter than a
// frame or fall between two frames, so never round out of its interval.
fn representative(span: Span, frame: Time) -> Result<Time, Error> {
  if span.duration <= frame {
    return Ok(span.start);
  }
  Ok(frame.middle_frame(span.start, span.end()?))
}

#[derive(Default)]
struct Node<'a> {
  whole: Vec<usize>,
  layers: BTreeMap<&'a Id, Vec<usize>>,
}

/// A scene layer address applies only inside that layer's occupied
/// interval. A lighting change applies throughout the scene.
fn index_nodes<'a>(p: &Project, changes: &'a [ComponentChange]) -> BTreeMap<&'a Id, Node<'a>> {
  let mut index = BTreeMap::<_, Node>::new();
  for (i, row) in changes.iter().enumerate() {
    // A global rename must not bury a one-frame insert or mark the
    // entire film. The component view still links to each of these.
    if matches!(
      row.at.part,
      Part::Name
        | Part::LayerName
        | Part::Description
        | Part::Moments
        | Part::ImageQuality
        | Part::SuggestedCamera
    ) {
      continue;
    }
    let id = &row.at.object;
    let Ok(e) = p.get(id) else {
      continue;
    };
    if matches!(e.object, Object::Sequence(_)) {
      continue;
    }
    let node = index.entry(id).or_default();
    if e.object.stage().is_some() && !matches!(row.at.part, Part::Light | Part::LightOrder) {
      if let Some(layer) = &row.at.item {
        node.layers.entry(layer).or_default().push(i);
        continue;
      }
      if let Some(order) = &row.ordered {
        for layer in order.iter() {
          node.layers.entry(layer).or_default().push(i);
        }
        continue;
      }
    }
    node.whole.push(i);
  }
  index
}

type PlacedChanges = BTreeMap<Id, (ChangedUse, BTreeSet<usize>)>;

impl Project {
  /// Picture edits to placements and authored inputs, including hidden
  /// layers. Descriptive metadata, sequence-wide finishing, audio and
  /// unused assets remain in the component list. This does not compare pixels.
  pub fn changed_shots(
    &self,
    after: &Project,
    sequence: &Id,
    changes: &[ComponentChange],
  ) -> Result<Vec<ChangedShot>, Error> {
    if self.sequence(sequence).is_err() && after.sequence(sequence).is_err() {
      return Err(invalid(
        sequence,
        "choose a sequence present in the comparison",
      ));
    }
    if changes.is_empty() {
      return Ok(Vec::new());
    }
    let mut left = self.shot_hits(sequence, changes)?;
    let right = after.shot_hits(sequence, changes)?;
    let mut rows = vec![];
    for (placement, (new, mut components)) in right {
      let before = left.remove(&placement).map(|(usage, indices)| {
        components.extend(indices);
        usage
      });
      if !components.is_empty() {
        rows.push(ChangedShot {
          placement,
          before,
          after: Some(new),
          components: components.into_iter().collect(),
        });
      }
    }
    for (placement, (old, components)) in left {
      if !components.is_empty() {
        rows.push(ChangedShot {
          placement,
          before: Some(old),
          after: None,
          components: components.into_iter().collect(),
        });
      }
    }
    rows.sort_by_key(|row| {
      row
        .destination()
        .map(|(earlier, usage, _)| (usage.span.start, earlier, usage.number))
    });
    Ok(rows)
  }

  fn shot_hits(&self, sequence: &Id, changes: &[ComponentChange]) -> Result<PlacedChanges, Error> {
    let Ok(film) = self.sequence(sequence) else {
      return Ok(BTreeMap::new());
    };
    let cuts = self.cut_list(sequence)?;
    let index = index_nodes(self, changes);
    let mut hits = vec![];
    hits.resize_with(cuts.len(), Hit::default);
    let mut budget = 1_048_576usize;
    for (i, row) in changes
      .iter()
      .enumerate()
      .filter(|(_, r)| &r.at.object == sequence)
    {
      let mut record = |pos: usize| {
        let cut = &cuts[pos];
        let span = placement_span(cut, film.frame_duration, row.at.part);
        hits[pos].add(span, &[i], &mut budget, sequence)
      };
      match row.at.part {
        Part::Placement | Part::PlacementSource | Part::Transition => {
          if let Some(pos) = row
            .at
            .item
            .as_ref()
            .and_then(|id| self.shot_position(sequence, id))
          {
            record(pos)?;
          }
        }
        Part::ShotOrder | Part::Object => {
          for (pos, cut) in cuts.iter().enumerate() {
            if row
              .ordered
              .as_ref()
              .is_none_or(|order| order.contains(&cut.placement))
            {
              record(pos)?;
            }
          }
        }
        _ => {}
      }
    }
    let mut remaining = 1_048_576;
    let mut result = PlacedChanges::new();
    for (pos, (cut, mut hit)) in cuts.iter().zip(hits).enumerate() {
      if !index.is_empty() {
        let mut trace = Trace {
          project: self,
          origin: sequence,
          remaining,
          visit: &mut |id, item| {
            let Some(node) = index.get(id) else {
              return Ok(true);
            };
            hit.add(item.span, &node.whole, &mut budget, sequence)?;
            if !node.layers.is_empty()
              && let Some(stage) = self.get(id)?.object.stage()
            {
              for layer in &stage.layers {
                if let Some(rows) = node.layers.get(&layer.id)
                  && let Some(active) = item.intersect(layer.span)?
                {
                  hit.add(active.span, rows, &mut budget, sequence)?;
                }
              }
            }
            Ok(true)
          },
        };
        trace.record(&cut.shot, Occurrence::placed(sequence, cut))?;
        remaining = trace.remaining;
      }
      result.insert(
        cut.placement.clone(),
        hit.finish(pos + 1, cut, film.frame_duration)?,
      );
    }
    Ok(result)
  }
}

/// A hard cut is the one-frame counterpart of the incoming dissolve.
pub(super) fn placement_span(cut: &Cut, frame: Time, part: Part) -> Span {
  let mut span = cut.span;
  if part == Part::Transition {
    span.duration = cut
      .transition
      .as_ref()
      .map_or(frame.min(span.duration), |t| t.duration);
  }
  span
}
