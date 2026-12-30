//! Constrain the HTTP response before OpenDAL can collect its body. A
//! successful status alone doesn't establish which bytes the server sent.
use crate::MAX_READ;
use futures_util::StreamExt;
use http::{Request, Response, StatusCode, header};
use opendal::{Buffer, Error, ErrorKind, HttpBody, HttpTransport, Result};
use opendal_http_transport_reqwest::ReqwestTransport;

pub(super) struct ReadOnly(pub ReqwestTransport);
const MAX_LIST: usize = 16 * 1024 * 1024;

fn invalid_range() -> Error {
  Error::new(ErrorKind::RangeNotSatisfied, "Invalid byte range")
}

fn bounds(value: &str) -> Option<(u64, u64)> {
  let (first, last) = value.split_once('-')?;
  let first = first.parse().ok()?;
  let last = last.parse().ok()?;
  (last >= first).then_some((first, last))
}

fn limit(body: HttpBody, mut left: usize) -> HttpBody {
  body.map_inner(|stream| {
    Box::new(stream.map(move |next| {
      let chunk = next?;
      left = left.checked_sub(chunk.len()).ok_or_else(|| {
        Error::new(
          ErrorKind::Unexpected,
          "Storage response exceeds the read budget",
        )
      })?;
      Ok(chunk)
    }))
  })
}

impl HttpTransport for ReadOnly {
  async fn fetch(&self, request: Request<Buffer>) -> Result<Response<HttpBody>> {
    if !matches!(request.method().as_str(), "HEAD" | "GET" | "PROPFIND") {
      return Err(Error::new(
        ErrorKind::PermissionDenied,
        "Read-only media grant",
      ));
    }
    let range = request
      .headers()
      .get(header::RANGE)
      .map(|value| {
        value
          .to_str()
          .ok()
          .and_then(|s| s.strip_prefix("bytes="))
          .and_then(bounds)
          .ok_or_else(invalid_range)
      })
      .transpose()?;
    let tag = request.headers().get(header::IF_MATCH).cloned();
    let response = self.0.fetch(request).await?;
    let Some((first, last)) = range.filter(|_| response.status().is_success()) else {
      return Ok(response.map(|body| limit(body, MAX_LIST)));
    };
    let len = last
      .checked_sub(first)
      .filter(|n| *n < MAX_READ as u64)
      .ok_or_else(invalid_range)?
      + 1;
    let headers = response.headers();
    let length = headers
      .get(header::CONTENT_LENGTH)
      .and_then(|s| s.to_str().ok()?.parse::<u64>().ok());
    let valid = match response.status() {
      StatusCode::PARTIAL_CONTENT => {
        let actual = headers
          .get(header::CONTENT_RANGE)
          .and_then(|s| s.to_str().ok()?.strip_prefix("bytes ")?.split_once('/'))
          .and_then(|(s, size)| {
            if size != "*" && size.parse::<u64>().ok()? <= last {
              return None;
            }
            bounds(s)
          });
        actual == range && length.is_none_or(|n| n == len)
      }
      StatusCode::OK => first == 0 && length == Some(len),
      _ => false,
    };
    if !valid {
      return Err(invalid_range());
    }
    if let (Some(expected), Some(actual)) = (tag, headers.get(header::ETAG))
      && actual != expected
    {
      return Err(Error::new(
        ErrorKind::ConditionNotMatch,
        "Remote revision changed",
      ));
    }
    Ok(response.map(|body| limit(body, len as usize)))
  }
}
