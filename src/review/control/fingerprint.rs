pub(in crate::review) use crate::library::storage::hex;
use serde::Serialize;
use sha2::{Digest, Sha256};

// Use only for fixed schemas with deterministic field ordering, such as
// notes. Keep the underlying content out of change tokens.
pub(in crate::review) fn fingerprint(value: &impl Serialize) -> String {
  let mut digest = Sha256::new();
  digest.update(serde_json::to_vec(value).expect("serializable viewer state"));
  hex(digest)
}

// Keep live timeline guards and archived render checks byte-for-byte
// compatible. Neither includes the separately edited soundtrack.
pub(in crate::review) struct TimelineHash(Sha256);

impl TimelineHash {
  pub(in crate::review) fn new(sequence: Option<&str>) -> Self {
    let mut digest = Sha256::new();
    digest.update(b"clip-review/timeline/v2");
    let name = sequence.unwrap_or_default();
    digest.update((name.len() as u64).to_be_bytes());
    digest.update(name.as_bytes());
    Self(digest)
  }
  pub(in crate::review) fn shot(&mut self, names: [&str; 4], edges: [u64; 4]) {
    for text in names {
      self.0.update((text.len() as u64).to_be_bytes());
      self.0.update(text.as_bytes());
    }
    for edge in edges {
      self.0.update(edge.to_be_bytes());
    }
  }
  pub(in crate::review) fn finish(mut self, recipe: &crate::effects::Recipe) -> String {
    if !recipe.is_empty() {
      self.0.update(fingerprint(recipe))
    }
    hex(self.0)
  }
}
