/// Simultaneous process values in bytes. Their accounting overlaps.
#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
pub struct Memory {
  pub resident: u64,
  pub footprint: u64,
  pub compressed: u64,
}

pub fn process_memory() -> Option<Memory> {
  let mut size = Memory::default();
  // SAFETY: The helper writes three distinct u64s owned by this call.
  // It does not retain any pointers.
  let ok = unsafe {
    rv_memory(
      &mut size.resident,
      &mut size.footprint,
      &mut size.compressed,
    )
  };
  (ok != 0).then_some(size)
}

unsafe extern "C" {
  fn rv_memory(resident: *mut u64, footprint: *mut u64, compressed: *mut u64) -> i32;
}
