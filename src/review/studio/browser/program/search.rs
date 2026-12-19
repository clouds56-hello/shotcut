//! Intersect the authored layer intervals with each shot's dominant range.
//! Keep one poster per shot, even for a query with several valid intervals.
use super::*;
use crate::scene::Placement;
use std::{cmp::Reverse, collections::BTreeMap, ops::Range};

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub(in crate::review::studio::browser) struct Match {
  pub(super) start_ms: u64,
  pub(super) end_ms: u64,
  pub(super) placement_ids: Vec<String>,
}

impl Match {
  pub(super) fn time(&self, default: u64) -> u64 {
    if (self.start_ms..self.end_ms).contains(&default) {
      default
    } else {
      self.start_ms + (self.end_ms - self.start_ms) / 2
    }
  }
}

struct Span<'a> {
  range: Range<u64>,
  number: usize,
  id: &'a str,
  terms: Rc<[usize]>,
}

// Opacity is non-negative and linearly interpolated between keys. A zero
// key can turn the picture off for one millisecond or for an entire hold.
// Test the same pose as the renderer on either side of each such boundary.
fn visible_intervals(p: &Placement, shot: &Range<u64>) -> Vec<Range<u64>> {
  let start = shot.start.max(p.start_ms);
  let end = shot.end.min(p.end_ms);
  opacity_intervals(&p.surface, p.start_ms, start..end)
}

pub(super) fn opacity_intervals(
  surface: &crate::scene::Surface,
  origin: u64,
  range: Range<u64>,
) -> Vec<Range<u64>> {
  let Range { start, end } = range;
  if surface.hidden || start >= end {
    return vec![];
  }
  let mut edges = vec![start];
  let mut zero = |at: u64| {
    if at >= start && at < end {
      edges.extend([at, at + 1]);
    }
  };
  if surface.pose.opacity == 0. {
    zero(origin);
  }
  let first = surface
    .keys
    .partition_point(|key| key.time_ms < start - origin);
  for key in &surface.keys[first..] {
    if key.time_ms >= end - origin {
      break;
    }
    if key.pose.opacity == 0. {
      zero(origin + key.time_ms);
    }
  }
  edges.push(end);
  edges.sort_unstable();
  edges.dedup();
  let mut intervals: Vec<Range<u64>> = Vec::new();
  for pair in edges.windows(2) {
    let (a, b) = (pair[0], pair[1]);
    if surface.pose_at(a + (b - a) / 2 - origin).opacity > 0. {
      if let Some(last) = intervals.last_mut()
        && last.end == a
      {
        last.end = b;
      } else {
        intervals.push(a..b);
      }
    }
  }
  intervals
}

// Only inputs that match the query participate in the sweep. An unrelated
// flash or lyric must not move another layer's representative time.
fn choose(mut spans: Vec<Span<'_>>, count: usize, middle: u64) -> Option<Match> {
  spans.sort_unstable_by_key(|s| s.range.start);
  let mut next = spans.into_iter().peekable();
  let mut at = next.peek()?.range.start;
  let mut active: Vec<Span<'_>> = Vec::new();
  let mut best = None;
  let mut hits = vec![false; count];
  loop {
    active.retain(|s| s.range.end > at);
    while let Some(s) = next.next_if(|s| s.range.start == at) {
      active.push(s);
    }
    let Some(end) = active
      .iter()
      .map(|s| s.range.end)
      .chain(next.peek().map(|s| s.range.start))
      .min()
    else {
      break;
    };
    hits.fill(false);
    for span in &active {
      for &index in span.terms.iter() {
        hits[index] = true;
      }
    }
    if hits.iter().all(|&ok| ok) {
      let rank = (
        (at..end).contains(&middle),
        end - at,
        Reverse((at + (end - at) / 2).abs_diff(middle)),
      );
      if best.as_ref().is_none_or(|(score, _)| rank > *score) {
        active.sort_unstable_by_key(|s| s.number);
        best = Some((
          rank,
          Match {
            start_ms: at,
            end_ms: end,
            placement_ids: active.iter().map(|s| s.id.to_string()).collect(),
          },
        ));
        if rank.0 {
          break;
        }
      }
    }
    at = end;
  }
  best.map(|(_, found)| found)
}

struct Query<'a> {
  terms: Vec<&'a str>,
  numbers: Vec<&'a str>,
  tracks: BTreeMap<&'a str, Vec<usize>>,
}

impl<'a> Query<'a> {
  fn new(query: &'a str, editor: &Review) -> Self {
    let (numbers, terms): (Vec<_>, Vec<_>) =
      layers::search_terms(query).partition(|term| term.bytes().all(|b| b.is_ascii_digit()));
    let mut tracks = BTreeMap::new();
    for &term in &terms {
      if let Some(n) = term.strip_prefix('v').and_then(|s| s.parse::<usize>().ok()) {
        tracks.insert(term, vec![n]);
      } else if !numbers.is_empty()
        && let Some(stage) = editor.tape.recipe.scene.as_deref()
      {
        // A numbered track label is more specific than a mention of that
        // track in the background clip's editorial notes.
        let named: Vec<_> = stage
          .tracks
          .iter()
          .enumerate()
          .filter(|(_, t)| {
            layers::matches_term(&t.name.to_lowercase(), term) || t.id.to_lowercase() == term
          })
          .map(|(i, _)| i + 2)
          .collect();
        if !named.is_empty() {
          tracks.insert(term, named);
        }
      }
    }
    Self {
      terms,
      numbers,
      tracks,
    }
  }
}

impl Review {
  pub(in crate::review::studio::browser) fn program_rows(
    &self,
    query: &str,
    matches: &mut BTreeMap<usize, Match>,
  ) -> Vec<usize> {
    let filter = Query::new(query, self);
    let summary = self.program_outline();
    (0..self.visible.len())
      .filter(|&row| self.board_accepts(&summary.shots[row]))
      .filter(|&row| {
        query.is_empty() || self.program_matches(row, &summary.shots[row], &filter, matches)
      })
      .collect()
  }

  fn program_matches(
    &self,
    row: usize,
    shot_info: &Shot,
    filter: &Query<'_>,
    matches: &mut BTreeMap<usize, Match>,
  ) -> bool {
    let key = self.visible[row];
    let middle = self.program_time(row);
    let stamp = format_time(middle);
    let title = self.shot_id(key).to_lowercase();
    let caption = format!(
      "{} {} {}",
      shot_info.title,
      shot_info.chapter,
      shot_info.keywords.join(" ")
    )
    .to_lowercase();
    let clip = &self.search_index[self.tape.placements.source(key)];
    let primary_matches = |term: &str| {
      if let Some(tracks) = filter.tracks.get(term) {
        return tracks.contains(&1);
      }
      if let Some(number) = term.strip_prefix('#').and_then(|n| n.parse::<usize>().ok()) {
        return number == row + 1;
      }
      (term.contains([':', '.']) && stamp.contains(term))
        || layers::matches_term(&caption, term)
        || layers::matches_term(&title, term)
        || layers::matches_term(clip, term)
    };
    let mut needed: Vec<_> = filter
      .terms
      .iter()
      .copied()
      .filter(|term| !primary_matches(term))
      .collect();
    let mut numbers = filter.numbers.as_slice();
    // A number qualified by a layer name or track must belong to that
    // input. Caption 24 must not find shot 24 with a different caption,
    // or a matching number supplied by a simultaneous light effect.
    if needed.is_empty() {
      needed.extend(
        numbers
          .iter()
          .copied()
          .filter(|term| !primary_matches(term)),
      );
      numbers = &[];
    }
    if needed.is_empty() {
      return true;
    }
    let Some(stage) = self.tape.recipe.scene.as_deref() else {
      return false;
    };
    let shot = self.tape.timing().dominant_range(row);
    let mut spans = Vec::new();
    for (i, t) in stage.tracks.iter().enumerate() {
      if t.hidden {
        continue;
      }
      let number = i + 2;
      let first = t.placements.partition_point(|p| p.end_ms <= shot.start);
      for p in &t.placements[first..] {
        if p.start_ms >= shot.end {
          break;
        }
        if p.surface.hidden {
          continue;
        }
        let mut text = layers::search_text(t, p);
        if let Some(input) = shot_info
          .inputs
          .iter()
          .find(|l| l.placement_id.as_deref() == Some(p.id.as_str()))
        {
          text.push(' ');
          text.push_str(&input.terms());
        }
        let source = self
          .layer_clip_row(&p.source)
          .and_then(|i| self.search_index.get(i));
        let has = |term: &str| {
          layers::matches_term(&text, term) || source.is_some_and(|s| layers::matches_term(s, term))
        };
        let mut found: Vec<usize> = needed
          .iter()
          .enumerate()
          .filter_map(|(i, term)| {
            let matched = match filter.tracks.get(term) {
              Some(tracks) => tracks.contains(&number),
              None => has(term),
            };
            matched.then_some(i)
          })
          .collect();
        if found.is_empty() {
          continue;
        }
        if !numbers.is_empty() && numbers.iter().all(|term| has(term)) {
          found.push(needed.len());
        }
        let found: Rc<[usize]> = found.into();
        for range in visible_intervals(p, &shot) {
          spans.push(Span {
            range,
            number,
            id: &p.id,
            terms: found.clone(),
          });
        }
      }
    }
    if let Some(hit) = choose(
      spans,
      needed.len() + usize::from(!numbers.is_empty()),
      middle,
    ) {
      matches.insert(row, hit);
      true
    } else {
      false
    }
  }

  // Both the virtual list and clips.pool resolve their rows first. Ignore a
  // cached query after clearing the field or switching comparison sides.
  pub(super) fn program_match(&self, row: usize, cx: &App) -> Option<Match> {
    let cache = self.studio.source_matches.borrow();
    let cached = cache.as_ref()?;
    if cached.scope != Scope::Program
      || cached.query != self.pool_search.read(cx).query().trim().to_lowercase()
      || !Arc::ptr_eq(cached.picture.as_ref()?, self.tape.picture_token())
    {
      return None;
    }
    cached.program.get(&row).cloned()
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::scene::{Pose, PoseKey, Track};

  #[test]
  fn opacity_windows_match_rendered_visibility_on_both_sides_of_each_cut() {
    let mut track: Track = serde_json::from_value(json!({"id":"art","placements":[{
      "id":"card","start_ms":100,"end_ms":126,
      "source":{"kind":"solid","color":[1,1,1,1]}
    }]}))
    .unwrap();
    for times in [[0, 1, 5, 18, 19], [1, 3, 8, 12, 24]] {
      for mask in 0..64 {
        let opacity = |bit| if mask & (1u32 << bit) == 0 { 0. } else { 1. };
        let s = &mut track.placements[0].surface;
        s.pose.opacity = opacity(0);
        s.keys = times
          .iter()
          .enumerate()
          .map(|(i, &time_ms)| PoseKey {
            time_ms,
            pose: Pose {
              opacity: opacity(i + 1),
              ..Default::default()
            },
          })
          .collect();
        for start in 98..126 {
          for end in [start + 1, start + 5, 130] {
            if end <= 100 {
              continue;
            }
            let actual = visible_intervals(&track.placements[0], &(start..end));
            let expected: Vec<_> = (start..end)
              .filter(|&ms| track.active_at(ms).is_some())
              .collect();
            assert_eq!(actual.into_iter().flatten().collect::<Vec<_>>(), expected);
          }
        }
      }
    }
  }

  #[test]
  fn program_time_prefers_the_original_poster_then_the_longest_valid_intersection() {
    let at = |middle| {
      choose(
        vec![
          Span {
            range: 30..60,
            number: 3,
            id: "top",
            terms: Rc::from([1]),
          },
          Span {
            range: 4..55,
            number: 2,
            id: "bottom",
            terms: Rc::from([0]),
          },
          Span {
            range: 4..5,
            number: 3,
            id: "short",
            terms: Rc::from([1]),
          },
        ],
        2,
        middle,
      )
      .unwrap()
    };
    assert_eq!(at(4).time(4), 4);
    assert_eq!(at(5).time(5), 42);
    assert_eq!(at(35).time(35), 35);
    let after = at(90);
    assert_eq!((after.start_ms, after.end_ms), (30, 55));
    assert_eq!(after.placement_ids, ["bottom", "top"]);
  }
}
