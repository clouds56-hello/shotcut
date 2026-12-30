//! Bounded sequential read-ahead for the decoder. Independent AVIO
//! cursors can share pages of one open file. Other consumers, including
//! sample verification, use the exact requested ranges.
use crate::{MAX_READ, OpenFile, runtime};
use bytes::Bytes;
use std::{
  collections::VecDeque,
  io,
  sync::{Arc, Mutex},
};
use tokio::sync::Semaphore;

// A seek can briefly leave a reader on the previous page. Limit the
// retained set to four MiB per recording and reserve network slots for
// demand reads and metadata even with several concurrent recordings.
const RETAIN: usize = 4;
const AHEAD: u64 = 2;
static SPECULATIVE: Semaphore = Semaphore::const_new(6);
const PAGE: u64 = MAX_READ as u64;

enum State {
  Pending(runtime::Job<Bytes>),
  Ready(Bytes),
  Failed(io::ErrorKind),
}

struct Part {
  start: u64,
  content: Mutex<State>,
}

impl Part {
  fn bytes(&self) -> io::Result<Bytes> {
    let mut state = self
      .content
      .lock()
      .map_err(|_| io::Error::other("Reader unavailable"))?;
    match &mut *state {
      State::Ready(data) => Ok(data.clone()),
      State::Failed(kind) => Err((*kind).into()),
      State::Pending(job) => {
        let result = job.finish();
        *state = match &result {
          Ok(bytes) => State::Ready(bytes.clone()),
          Err(e) => State::Failed(e.kind()),
        };
        result
      }
    }
  }
}

#[derive(Default)]
struct Cache {
  next: Option<u64>,
  pages: VecDeque<Arc<Part>>,
}

impl Cache {
  fn page(&mut self, file: &OpenFile, offset: u64, consumed: usize) -> io::Result<Arc<Part>> {
    let start = offset / PAGE * PAGE;
    let sequential = self.next == Some(offset);
    self.next = Some(offset + consumed as u64);
    let current = if let Some(index) = self.pages.iter().position(|p| p.start == start) {
      self.pages.remove(index).unwrap()
    } else {
      let source = file.clone();
      let len = file.size(start, MAX_READ);
      Arc::new(Part {
        start,
        content: Mutex::new(State::Pending(runtime::start(async move {
          source.exact(start, len).await
        })?)),
      })
    };
    self.pages.push_back(current.clone());
    if sequential {
      for n in 1..=AHEAD {
        let Some(start) = start.checked_add(n * PAGE).filter(|s| *s < file.len()) else {
          break;
        };
        if self.pages.iter().any(|p| p.start == start) {
          continue;
        }
        let Ok(permit) = SPECULATIVE.try_acquire() else {
          break;
        };
        let source = file.clone();
        let len = file.size(start, MAX_READ);
        let pending = runtime::start(async move {
          let _permit = permit;
          source.exact(start, len).await
        })?;
        self.pages.push_back(Arc::new(Part {
          start,
          content: Mutex::new(State::Pending(pending)),
        }));
      }
    }
    // Eviction drops the last owner of an unused pending request.
    while self.pages.len() > RETAIN {
      self.pages.pop_front();
    }
    Ok(current)
  }
}

pub struct DecoderStream {
  file: OpenFile,
  cache: Mutex<Cache>,
}

impl OpenFile {
  pub fn into_stream(self) -> DecoderStream {
    DecoderStream {
      file: self,
      cache: Default::default(),
    }
  }
}

impl DecoderStream {
  pub fn file(&self) -> &OpenFile {
    &self.file
  }

  /// Return a short read at a page boundary. No job captures the caller's
  /// buffer. Only reads of the same page wait on the same completion.
  pub fn read_into_at(&self, offset: u64, out: &mut [u8]) -> io::Result<usize> {
    if !self.file.is_remote() {
      return self.file.read_into_at(offset, out);
    }
    let index = (offset % PAGE) as usize;
    let len = self.file.size(offset, out.len().min(MAX_READ - index));
    if len == 0 {
      return Ok(0);
    }
    let page = self
      .cache
      .lock()
      .map_err(|_| io::Error::other("Reader unavailable"))?
      .page(&self.file, offset, len)?;
    let data = page.bytes().inspect_err(|_| {
      if let Ok(mut cache) = self.cache.lock() {
        cache.pages.retain(|p| !Arc::ptr_eq(p, &page));
      }
    })?;
    out[..len].copy_from_slice(&data[index..index + len]);
    Ok(len)
  }
}
