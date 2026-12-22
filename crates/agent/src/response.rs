use super::{Result, Value, json};
use review_store::Error as Store;
use serde::{Deserialize, Serialize};

#[derive(Debug, thiserror::Error)]
pub enum Error {
  #[error(
    "movie saved, export record {id} is pending. Use recover_movie with the selected movie. {reason}"
  )]
  Pending { id: uuid::Uuid, reason: Store },
  #[error("{0:#}")]
  Media(#[from] anyhow::Error),
  #[error("{0}")]
  Invalid(&'static str),
  #[error("request exceeds the size limit")]
  TooLarge,
  #[error("missing {0} for this operation")]
  Path(&'static str),
  #[error(transparent)]
  Request(serde_json::Error),
  #[error("{0}")]
  Arguments(String),
  #[error(transparent)]
  Format(#[from] serde_json::Error),
  #[error(transparent)]
  Edit(#[from] review_core::Error),
  #[error(transparent)]
  Store(#[from] Store),
  #[error(transparent)]
  Io(#[from] std::io::Error),
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Response {
  pub ok: bool,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub data: Option<Value>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub error: Option<Value>,
}

impl From<Result<Value>> for Response {
  fn from(result: Result<Value>) -> Self {
    match result {
      Ok(data) => Self {
        ok: true,
        data: Some(data),
        error: None,
      },
      Err(err) => {
        let mut info = match &err {
          Error::Store(Store::Stale { current }) => {
            json!({"code":"stale_working_copy","current":current})
          }
          Error::Store(Store::ThreadChanged { id, version }) => {
            json!({"code":"stale_thread","id":id,"version":version})
          }
          Error::Store(Store::Thread(id)) => {
            json!({"code":"missing_thread","id":id})
          }
          Error::Store(Store::BranchMoved { branch, base, head }) => {
            json!({"code":"branch_moved","branch":branch,"base":base,"head":head})
          }
          Error::Store(Store::Unrelated) => json!({"code":"wrong_project"}),
          Error::Store(Store::Diverged) => json!({"code":"diverged_history"}),
          Error::Store(Store::UpToDate) => json!({"code":"already_current"}),
          Error::Store(Store::Unresolved(remaining)) => {
            json!({"code":"unresolved_conflicts","remaining":remaining})
          }
          Error::Store(Store::Incompatible(reason)) => {
            json!({"code":"incompatible_changes","reason":reason})
          }
          Error::Store(Store::Clean) => json!({"code":"no_changes"}),
          Error::Store(Store::NoStep(_)) => json!({"code":"no_step"}),
          Error::Store(Store::Edit(_)) | Error::Edit(_) => json!({"code":"invalid_edit"}),
          Error::Pending { id, .. } => json!({"code":"delivery_pending","delivery":id}),
          Error::Store(Store::Revision(_) | Store::Branch(_) | Store::Delivery(_)) => {
            json!({"code":"unknown_reference"})
          }
          Error::Store(_) => json!({"code":"document_error"}),
          Error::TooLarge | Error::Request(_) | Error::Arguments(_) | Error::Path(_) => {
            json!({"code":"invalid_request"})
          }
          Error::Media(_) => json!({"code":"media_error"}),
          Error::Invalid(_) => json!({"code":"invalid_request"}),
          Error::Format(_) => json!({"code":"encoding_error"}),
          Error::Io(_) => json!({"code":"io_error"}),
        };
        info["message"] = Value::String(err.to_string());
        Self {
          ok: false,
          error: Some(info),
          data: None,
        }
      }
    }
  }
}
