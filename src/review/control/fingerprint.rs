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
