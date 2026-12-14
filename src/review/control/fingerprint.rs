use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fmt::Write;

pub(in crate::review) fn hex(digest: Sha256) -> String {
  let mut id = String::with_capacity(64);
  for byte in digest.finalize() {
    write!(id, "{byte:02x}").unwrap();
  }
  id
}

// Use only for fixed schemas with deterministic field ordering, such as
// notes. Keep the underlying content out of change tokens.
pub(in crate::review) fn fingerprint(value: &impl Serialize) -> String {
  let mut digest = Sha256::new();
  digest.update(serde_json::to_vec(value).expect("serializable viewer state"));
  hex(digest)
}
