//! Part IDs, textures and visibility stay in declaration order. Only the
//! draw packets and front-to-back picking follow the posed stack.
use super::*;

#[derive(Default)]
pub(super) struct Stack {
  grouped: Box<[usize]>,
  changes: Vec<usize>,
  orders: Vec<Box<[usize]>>,
}

impl Stack {
  // Called after layer keys have been validated. Most shots have one
  // order for their entire duration, even when individual depths change.
  pub(super) fn build(shot: &Shot) -> Result<Self> {
    // Each independent part and its paint move as one through depth changes.
    // A stroke can be declared before its support or after other groups.
    let group_key = |slot: usize| {
      let parent = shot.layers[slot].support();
      (parent.unwrap_or(slot), parent.is_some(), slot)
    };
    let mut grouped = (0..shot.layers.len()).collect::<Box<[_]>>();
    grouped.sort_unstable_by_key(|&slot| group_key(slot));
    let animated = shot
      .layers
      .iter()
      .any(|l| l.keys.iter().any(|k| k.z_index.is_some()));
    if !animated {
      return Ok(Self {
        changes: vec![],
        orders: vec![grouped.clone()],
        grouped,
      });
    }
    ensure!(
      shot.schema_version >= 3,
      "Per-frame z_index requires motion scene version 3."
    );
    let mut order = grouped.to_vec();
    let mut stack = Self {
      grouped,
      ..Self::default()
    };
    for frame in 0..shot.frames {
      // Equal depths always resolve by the original slot, including
      // after a crossing. Playback direction must not affect the result.
      order.sort_unstable_by_key(|&slot| (shot.layers[slot].pose(frame).z_index, group_key(slot)));
      if stack.orders.last().map(AsRef::as_ref) != Some(&order[..]) {
        if frame > 0 {
          stack.changes.push(frame);
        }
        stack.orders.push(order.clone().into_boxed_slice());
      }
    }
    Ok(stack)
  }
}

impl Shot {
  /// A stable list for inspection, even when a surface changes depth.
  pub fn layer_slots(&self) -> &[usize] {
    &self.stack.grouped
  }

  /// All slots from back to front, independent of the current preview filters.
  pub fn draw_order(&self, frame: usize) -> &[usize] {
    &self.stack.orders[self
      .stack
      .changes
      .partition_point(|&change| change <= frame)]
  }

  pub fn order_changes(&self) -> &[usize] {
    &self.stack.changes
  }

  pub fn draw_rank(&self, frame: usize, slot: usize) -> usize {
    self
      .draw_order(frame)
      .iter()
      .position(|&i| i == slot)
      .expect("validated part")
      + 1
  }
}
