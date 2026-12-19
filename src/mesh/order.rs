//! Part IDs, textures and visibility stay in declaration order. Only the
//! draw packets and front-to-back picking follow the posed stack.
use super::*;

#[derive(Default)]
pub(super) struct Stack {
  changes: Vec<usize>,
  orders: Vec<Box<[usize]>>,
}

impl Stack {
  // Called after layer keys have been validated. Most shots have one
  // order for their entire duration, even when individual depths change.
  pub(super) fn build(shot: &Shot) -> Result<Self> {
    let slots = 0..shot.layers.len();
    let animated = shot
      .layers
      .iter()
      .any(|l| l.keys.iter().any(|k| k.z_index.is_some()));
    if !animated {
      return Ok(Self {
        changes: vec![],
        orders: vec![slots.collect()],
      });
    }
    ensure!(
      shot.schema_version >= 3,
      "Per-frame z_index requires motion scene version 3."
    );
    let mut stack = Self::default();
    let mut order: Vec<_> = slots.collect();
    for frame in 0..shot.frames {
      // Equal depths always resolve by the original slot, including
      // after a crossing. Playback direction must not affect the result.
      order.sort_unstable_by_key(|&slot| (shot.layers[slot].pose(frame).z_index, slot));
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
