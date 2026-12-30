//! One IOCP dispatcher owns the completion port. A dropped waiter never
//! releases a slot until its in-flight operation really finishes.
use crate::{Stamp, changed};
use compio::{BufResult, dispatcher::Dispatcher, fs::File, io::AsyncReadAt};
use std::{io, num::NonZeroUsize, path::Path, sync::OnceLock, time::Duration};
use tokio::sync::Semaphore;

fn unavailable() -> io::Error {
  io::Error::other("Windows media reader is unavailable")
}

async fn run<T: Send + 'static, F: Future<Output = io::Result<T>> + 'static>(
  op: impl FnOnce() -> F + Send + 'static,
) -> io::Result<T> {
  static DISPATCHER: OnceLock<io::Result<Dispatcher>> = OnceLock::new();
  static SLOTS: Semaphore = Semaphore::const_new(16);
  let dispatcher = DISPATCHER
    .get_or_init(|| {
      Dispatcher::builder()
        .worker_threads(NonZeroUsize::MIN)
        .thread_names(|_| "media IOCP".into())
        .build()
    })
    .as_ref()
    .map_err(|_| unavailable())?;
  tokio::time::timeout(Duration::from_secs(15), async {
    let permit = SLOTS.acquire().await.map_err(|_| unavailable())?;
    dispatcher
      .dispatch(move || async move {
        let _permit = permit;
        op().await
      })
      .map_err(|_| unavailable())?
      .await
      .map_err(|_| unavailable())?
  })
  .await
  .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "Windows media read timed out"))?
}

pub(super) async fn open(path: &Path, expected: Stamp) -> io::Result<File> {
  let path = path.to_owned();
  run(move || async move {
    let file = File::open(&path).await?;
    if Stamp::final_path(&file)? != path || Stamp::handle(&file)? != expected {
      return Err(changed());
    }
    Ok(file)
  })
  .await
}

pub(super) async fn read(file: &File, offset: u64, len: usize) -> io::Result<bytes::Bytes> {
  let file = file.clone();
  run(move || async move {
    let BufResult(n, mut data) = file.read_at(Vec::<u8>::with_capacity(len), offset).await;
    data.truncate(n?);
    Ok(bytes::Bytes::from(data))
  })
  .await
}
