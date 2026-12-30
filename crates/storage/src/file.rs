use crate::{Stamp, changed, dal, native, runtime, smb};
use bytes::Bytes;
#[cfg(windows)]
use std::sync::Mutex;
use std::{
  fs::File,
  io::{self, Read, Seek, SeekFrom},
  path::Path,
  sync::Arc,
};

pub const MAX_READ: usize = 1024 * 1024;

pub(crate) enum Reader {
  #[cfg(unix)]
  Native(File),
  #[cfg(windows)]
  Native(Mutex<File>),
  #[cfg(windows)]
  Compio(compio::fs::File),
  Dal(dal::File),
  Smb(smb::File),
}

pub(crate) fn overlapped() -> bool {
  #[cfg(windows)]
  {
    static IO: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *IO.get_or_init(|| std::env::var("CLIP_REVIEW_WINDOWS_IO").is_ok_and(|s| s == "compio"))
  }
  #[cfg(not(windows))]
  false
}

pub(crate) fn open_standard(path: &Path, stamp: Stamp) -> io::Result<OpenFile> {
  let file = native::open(path, stamp)?;
  #[cfg(windows)]
  let file = Mutex::new(file);
  Ok(OpenFile::new(Reader::Native(file), stamp))
}

pub(crate) async fn open_native(path: &Path, stamp: Stamp) -> io::Result<OpenFile> {
  #[cfg(windows)]
  if overlapped() {
    return Ok(OpenFile::new(
      Reader::Compio(crate::windows::open(path, stamp).await?),
      stamp,
    ));
  }
  let path = path.to_owned();
  runtime::blocking(move || open_standard(&path, stamp)).await
}

/// Cloning shares an immutable offset-based source. Each decoder or
/// sampler has its own cursor and can safely seek without moving another.
#[derive(Clone)]
pub struct OpenFile {
  reader: Arc<Reader>,
  stamp: Stamp,
}
impl OpenFile {
  pub(crate) fn new(reader: Reader, stamp: Stamp) -> Self {
    Self {
      reader: Arc::new(reader),
      stamp,
    }
  }
  pub fn stamp(&self) -> Stamp {
    self.stamp
  }
  pub fn len(&self) -> u64 {
    self.stamp.len
  }
  pub fn is_empty(&self) -> bool {
    self.len() == 0
  }
  pub fn cursor(&self) -> Cursor {
    Cursor {
      file: self.clone(),
      pos: 0,
      start: 0,
      buffer: Bytes::new(),
    }
  }

  fn local_revision(&self) -> io::Result<Stamp> {
    let now = match self.reader.as_ref() {
      #[cfg(unix)]
      Reader::Native(file) => Stamp::file(file)?,
      #[cfg(windows)]
      Reader::Native(file) => Stamp::file(
        &*file
          .lock()
          .map_err(|_| io::Error::other("File unavailable"))?,
      )?,
      #[cfg(windows)]
      Reader::Compio(file) => Stamp::handle(file)?,
      _ => unreachable!(),
    };
    Ok(now)
  }

  fn compare(&self, current: Stamp) -> io::Result<()> {
    if current != self.stamp {
      return Err(changed());
    }
    Ok(())
  }

  pub async fn check(&self) -> io::Result<()> {
    let now = match self.reader.as_ref() {
      Reader::Dal(file) => runtime::network(false, file.stat()).await?,
      Reader::Smb(file) => runtime::network(false, file.stat()).await?,
      _ => {
        let handle = self.clone();
        runtime::blocking(move || handle.local_revision()).await?
      }
    };
    self.compare(now)
  }

  pub fn check_blocking(&self) -> io::Result<()> {
    if self.is_remote() {
      runtime::wait(self.check())
    } else {
      self.compare(self.local_revision()?)
    }
  }

  pub(super) fn is_remote(&self) -> bool {
    matches!(self.reader.as_ref(), Reader::Dal(_) | Reader::Smb(_))
  }

  pub(super) fn size(&self, offset: u64, requested: usize) -> usize {
    self
      .len()
      .saturating_sub(offset)
      .min(MAX_READ as u64)
      .min(requested as u64) as usize
  }

  fn native_into(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
    let Reader::Native(file) = self.reader.as_ref() else {
      unreachable!()
    };
    #[cfg(unix)]
    {
      use std::os::unix::fs::FileExt;
      file.read_at(buf, offset)
    }
    #[cfg(windows)]
    {
      use std::os::windows::fs::FileExt;
      file
        .lock()
        .map_err(|_| io::Error::other("File unavailable"))?
        .seek_read(buf, offset)
    }
  }

  /// A single call may be short, and returns zero bytes only for an empty
  /// request or EOF. No allocation depends on the object's total length.
  pub async fn read_at(&self, offset: u64, requested: usize) -> io::Result<Bytes> {
    let len = self.size(offset, requested);
    if len == 0 {
      return Ok(Bytes::new());
    }
    let data = match self.reader.as_ref() {
      Reader::Native(_) => {
        let file = self.clone();
        runtime::blocking(move || {
          let mut buffer = vec![0; len];
          let n = file.native_into(offset, &mut buffer)?;
          buffer.truncate(n);
          Ok(Bytes::from(buffer))
        })
        .await?
      }
      #[cfg(windows)]
      Reader::Compio(file) => crate::windows::read(file, offset, len).await?,
      Reader::Dal(file) => runtime::network(false, file.read(offset, len)).await?,
      Reader::Smb(file) => runtime::network(false, file.read(offset, len)).await?,
    };
    if data.is_empty() || data.len() > len {
      return Err(changed());
    }
    Ok(data)
  }

  fn require_range(&self, offset: u64, len: usize) -> io::Result<()> {
    if len > MAX_READ || offset > self.len() || self.size(offset, len) != len {
      return Err(crate::invalid("Invalid or excessive media range"));
    }
    Ok(())
  }

  pub(super) async fn exact(&self, offset: u64, len: usize) -> io::Result<Bytes> {
    self.require_range(offset, len)?;
    let first = self.read_at(offset, len).await?;
    if first.len() == len {
      return Ok(first);
    }
    let mut output = Vec::with_capacity(len);
    output.extend_from_slice(&first);
    while output.len() < len {
      let more = self
        .read_at(offset + output.len() as u64, len - output.len())
        .await?;
      output.extend_from_slice(&more);
    }
    Ok(output.into())
  }

  /// Feed a verifier in the requested order with at most four reads in
  /// flight. Never retain the entire source or a list of all its ranges.
  pub async fn visit_ranges(
    &self,
    ranges: impl IntoIterator<Item = (u64, usize)>,
    visit: impl FnMut(u64, &[u8]) -> io::Result<()>,
  ) -> io::Result<()> {
    self.visit_ranges_while(ranges, || true, visit).await
  }

  async fn visit_ranges_while(
    &self,
    ranges: impl IntoIterator<Item = (u64, usize)>,
    mut current: impl FnMut() -> bool,
    mut visit: impl FnMut(u64, &[u8]) -> io::Result<()>,
  ) -> io::Result<()> {
    use futures_util::{StreamExt, TryStreamExt, stream};
    let requests = stream::iter(ranges)
      .map(|(offset, len)| async move { self.exact(offset, len).await.map(|data| (offset, data)) })
      .buffered(4);
    futures_util::pin_mut!(requests);
    while let Some((offset, data)) = runtime::run_while(requests.try_next(), &mut current).await? {
      visit(offset, &data)?;
    }
    Ok(())
  }

  pub fn visit_ranges_blocking(
    &self,
    ranges: impl IntoIterator<Item = (u64, usize)>,
    visit: impl FnMut(u64, &[u8]) -> io::Result<()>,
  ) -> io::Result<()> {
    self.visit_ranges_blocking_while(ranges, || true, visit)
  }

  /// Check the owning import or folder proposal between ranges and
  /// while waiting for the next service response.
  pub fn visit_ranges_blocking_while(
    &self,
    ranges: impl IntoIterator<Item = (u64, usize)>,
    mut current: impl FnMut() -> bool,
    mut visit: impl FnMut(u64, &[u8]) -> io::Result<()>,
  ) -> io::Result<()> {
    if !matches!(self.reader.as_ref(), Reader::Native(_)) {
      return runtime::wait(self.visit_ranges_while(ranges, current, visit));
    }
    let mut buf = Vec::new();
    for (offset, len) in ranges {
      runtime::still_current(&mut current)?;
      self.require_range(offset, len)?;
      buf.resize(len, 0);
      self.read_exact_at(&mut buf, offset)?;
      runtime::still_current(&mut current)?;
      visit(offset, &buf)?;
    }
    Ok(())
  }

  pub fn read_into_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
    let len = self.size(offset, buf.len());
    if len == 0 {
      return Ok(0);
    }
    if matches!(self.reader.as_ref(), Reader::Native(_)) {
      let n = self.native_into(offset, &mut buf[..len])?;
      return if n == 0 { Err(changed()) } else { Ok(n) };
    }
    let data = runtime::wait(self.read_at(offset, len))?;
    buf[..data.len()].copy_from_slice(&data);
    Ok(data.len())
  }

  pub fn read_exact_at(&self, mut buf: &mut [u8], mut offset: u64) -> io::Result<()> {
    while !buf.is_empty() {
      let n = self.read_into_at(offset, buf)?;
      if n == 0 {
        return Err(io::ErrorKind::UnexpectedEof.into());
      }
      buf = &mut buf[n..];
      offset += n as u64;
    }
    Ok(())
  }
}

pub struct Cursor {
  file: OpenFile,
  pos: u64,
  start: u64,
  buffer: Bytes,
}

impl Read for Cursor {
  fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
    if out.is_empty() || self.pos >= self.file.len() {
      return Ok(0);
    }
    let n = if self.pos >= self.start && self.pos - self.start < self.buffer.len() as u64 {
      let mut cached = &self.buffer[(self.pos - self.start) as usize..];
      cached.read(out)?
    } else if out.len() < 65536 && !matches!(self.file.reader.as_ref(), Reader::Native(_)) {
      self.buffer = runtime::wait(self.file.read_at(self.pos, 65536))?;
      self.start = self.pos;
      (&self.buffer[..]).read(out)?
    } else {
      self.file.read_into_at(self.pos, out)?
    };
    self.pos += n as u64;
    Ok(n)
  }
}
impl Seek for Cursor {
  fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
    self.pos = match from {
      SeekFrom::Start(pos) => Some(pos),
      SeekFrom::End(delta) => self.file.len().checked_add_signed(delta),
      SeekFrom::Current(delta) => self.pos.checked_add_signed(delta),
    }
    .ok_or_else(|| crate::invalid("Invalid media offset"))?;
    Ok(self.pos)
  }
}
