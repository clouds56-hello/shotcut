//! Route a request by its top-level name. The native and headless
//! protocols are disjoint. A bad field must never change the recipient.
use super::{Edit, Error, MAX_REQUEST, Request, Result};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::borrow::Cow;
use strum::VariantNames;

#[derive(Deserialize)]
struct Header<'a> {
  #[serde(borrow)]
  op: Cow<'a, str>,
}

/// Keep the original bytes for strict decoding, including duplicate
/// fields. Ignoring the body here avoids allocating a second JSON tree.
pub struct Command<'a> {
  name: Cow<'a, str>,
  bytes: &'a [u8],
}

impl<'a> Command<'a> {
  pub fn read(bytes: &'a [u8]) -> Result<Self> {
    limit(bytes)?;
    let header: Header<'_> = serde_json::from_slice(bytes).map_err(Error::Request)?;
    Ok(Self {
      name: header.op,
      bytes,
    })
  }

  pub fn name(&self) -> &str {
    &self.name
  }

  pub fn accepts<T: VariantNames>(&self) -> bool {
    T::VARIANTS.contains(&self.name())
  }

  pub fn decode<T: VariantNames + DeserializeOwned>(&self) -> Result<T> {
    if !self.accepts::<T>() {
      return Err(unknown(self.name()));
    }
    serde_json::from_slice(self.bytes).map_err(|e| self.invalid(e))
  }

  fn invalid(&self, error: serde_json::Error) -> Error {
    let op = self.name();
    if op == "apply"
      && let Some(problem) = bad_edit(self.bytes)
    {
      return problem;
    }
    invalid(op, error)
  }
}

fn limit(bytes: &[u8]) -> Result<()> {
  if bytes.len() > MAX_REQUEST {
    Err(Error::TooLarge)
  } else {
    Ok(())
  }
}

/// A standalone caller only has one protocol. Keep valid transactions
/// on the direct typed decoding path.
pub(super) fn parse_request(bytes: &[u8]) -> Result<Request> {
  limit(bytes)?;
  match serde_json::from_slice(bytes) {
    Ok(request) => Ok(request),
    Err(e) if e.is_data() => {
      let command = Command::read(bytes)?;
      Err(if command.accepts::<Request>() {
        command.invalid(e)
      } else {
        unknown(command.name())
      })
    }
    Err(e) => Err(Error::Request(e)),
  }
}

fn abbreviated(s: &str, limit: usize) -> String {
  match s.char_indices().nth(limit) {
    Some((end, _)) => format!("{}…", &s[..end]),
    None => s.to_owned(),
  }
}

fn quoted_name(name: &str) -> String {
  abbreviated(&format!("{:?}", abbreviated(name, 80)), 88)
}

fn unknown(name: &str) -> Error {
  let name = quoted_name(name);
  Error::Arguments(format!(
    "Unknown operation {name}. Use operations to list available names."
  ))
}

fn invalid(op: &str, error: serde_json::Error) -> Error {
  let detail = abbreviated(&error.to_string(), 220);
  Error::Arguments(format!("{op} · {detail}"))
}

/// Revisit only failed batches. Raw elements retain duplicate keys,
/// exact numbers and field order. No edits are applied during diagnosis.
fn bad_edit(bytes: &[u8]) -> Option<Error> {
  #[derive(Deserialize)]
  struct Batch<'a> {
    #[serde(borrow)]
    edits: Vec<&'a serde_json::value::RawValue>,
  }
  let batch: Batch<'_> = serde_json::from_slice(bytes).ok()?;
  for (index, raw) in batch.edits.into_iter().enumerate() {
    let Err(e) = serde_json::from_str::<Edit>(raw.get()) else {
      continue;
    };
    let location = format!("apply.edits[{index}]");
    let Ok(command) = Command::read(raw.get().as_bytes()) else {
      return Some(invalid(&location, e));
    };
    if !command.accepts::<Edit>() {
      let label = quoted_name(command.name());
      return Some(Error::Arguments(format!(
        "{location} · Unknown edit {label}. Use operations to list edits."
      )));
    }
    return Some(invalid(&format!("{location}.{}", command.name()), e));
  }
  None
}

/// A viewer is bound to open documents. New paths can only be
/// supplied to the host executable, never in a socket request.
/// Use one rule for discovery and dispatch.
pub fn direct_only(name: &str) -> Option<&'static str> {
  match name {
    "init" => Some("Use a direct call with --project pointing to a new file"),
    "checkout" | "checkout_delivery" => {
      Some("Use a direct call with --working pointing to a new file")
    }
    "check_folder" | "connect_folder" => Some("Use a direct call with --source-folder"),
    "render_source" | "render_frame" | "export" => Some("Use a direct call with --output"),
    "match_movie" | "recover_movie" => Some("Use a direct call with --movie"),
    "analyze_panorama" | "reconnect_panorama" => Some("Use a direct call for panorama analysis"),
    "prepare_proxies" => {
      Some("Use start_proxies in the viewer or prepare_proxies in a direct call")
    }
    _ => None,
  }
}

/// Return only operations routed through this connection.
pub fn list(prefix: &str, viewer: Option<&[&str]>) -> Value {
  fn matches<'a>(names: &[&'a str], prefix: &str, native: bool) -> Vec<&'a str> {
    let mut available = names
      .iter()
      .copied()
      .filter(|name| name.starts_with(prefix) && (!native || direct_only(name).is_none()))
      .collect::<Vec<_>>();
    available.sort_unstable();
    available
  }
  json!({
    "agent":matches(Request::VARIANTS,prefix,viewer.is_some()),
    "viewer":matches(viewer.unwrap_or_default(),prefix,false),
    "edits":matches(Edit::VARIANTS,prefix,false),
  })
}
