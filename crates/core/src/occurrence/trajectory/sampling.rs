use super::route::Filming;
use crate::{Error, Time, invalid};

/// Include the first instant and the last playable frame. An edit may
/// start between grid positions or be shorter than a frame. An optional
/// inspection time is preserved exactly, even in a long, sparse trail.
impl Filming {
  pub(super) fn times(
    &self,
    count: u16,
    inspect: Option<Time>,
    pose_cost: usize,
  ) -> Result<(Vec<Time>, bool), Error> {
    if !(2..=512).contains(&count) {
      return Err(invalid(
        &self.owner,
        "choose between 2 and 512 motion samples",
      ));
    }
    // A large set can cost thousands of layer and role evaluations
    // per pose. Trade density for a bounded amount of work, preserving
    // endpoints and the optional exact inspection independently.
    let limit = (524_288 / pose_cost.max(1)).clamp(2, 512);
    let count = count.min(limit as u16);
    if let Some(t) = inspect
      && self.span.local(t)?.is_none()
    {
      return Err(invalid(&self.owner, "inspection time outside this filming"));
    }
    let first = self.span.start.index_of(self.step)?;
    let end = self.span.end()?;
    let mut last = end.index_of(self.step)?;
    if self.step.times(last)? == end {
      last = last.saturating_sub(1);
    }
    let span = last.saturating_sub(first);
    let hops = span.min(u64::from(count - 1));
    let mut times = Vec::with_capacity(usize::from(count) + 1);
    times.push(self.span.start);
    for i in 1..=hops {
      let n = (u128::from(span) * u128::from(i) / u128::from(hops)) as u64;
      times.push(self.step.times(first + n)?);
    }
    if let Some(at) = inspect
      && let Err(i) = times.binary_search(&at)
    {
      times.insert(i, at);
    }
    Ok((times, hops < span))
  }
}
