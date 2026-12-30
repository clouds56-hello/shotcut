//! Asynchronous calls can run on any Tokio runtime. The synchronous media
//! workers share one runtime, including the lifetime of remote connections.
use std::{future::Future, io, sync::OnceLock, time::Duration};
use tokio::{runtime::Runtime, sync::Semaphore};

static NETWORK: Semaphore = Semaphore::const_new(16);
static BROWSE: Semaphore = Semaphore::const_new(3);
static FILES: Semaphore = Semaphore::const_new(12);

fn executor() -> io::Result<&'static Runtime> {
  static EXECUTOR: OnceLock<io::Result<Runtime>> = OnceLock::new();
  EXECUTOR
    .get_or_init(|| {
      tokio::runtime::Builder::new_multi_thread()
        .worker_threads(3)
        .max_blocking_threads(16)
        .thread_name("original media")
        .enable_all()
        .build()
    })
    .as_ref()
    .map_err(|_| io::Error::other("Cannot start media I/O"))
}

pub(crate) fn wait<T>(op: impl Future<Output = io::Result<T>>) -> io::Result<T> {
  if tokio::runtime::Handle::try_current().is_ok() {
    return Err(io::Error::other(
      "Use async media reads inside an async task",
    ));
  }
  executor()?.block_on(op)
}

pub(crate) fn still_current(mut current: impl FnMut() -> bool) -> io::Result<()> {
  if !current() {
    return Err(io::Error::new(
      io::ErrorKind::Interrupted,
      "Media operation cancelled",
    ));
  }
  Ok(())
}

// Keep polling the same future so a slow service sees just one request.
// Dropping the operation on cancellation also frees its network permits.
pub(crate) fn wait_while<T>(
  op: impl Future<Output = io::Result<T>>,
  current: impl Fn() -> bool,
) -> io::Result<T> {
  wait(run_while(op, current))
}

pub(crate) async fn run_while<T>(
  op: impl Future<Output = io::Result<T>>,
  mut current: impl FnMut() -> bool,
) -> io::Result<T> {
  tokio::pin!(op);
  loop {
    still_current(&mut current)?;
    if let Ok(answer) = tokio::time::timeout(Duration::from_millis(50), op.as_mut()).await {
      still_current(&mut current)?;
      return answer;
    }
  }
}

pub(crate) async fn network<T>(
  browse: bool,
  op: impl Future<Output = io::Result<T>>,
) -> io::Result<T> {
  let run = async {
    let _directory = if browse {
      Some(BROWSE.acquire().await.map_err(io::Error::other)?)
    } else {
      None
    };
    let _permit = NETWORK.acquire().await.map_err(io::Error::other)?;
    op.await
  };
  tokio::time::timeout(Duration::from_secs(if browse { 30 } else { 15 }), run)
    .await
    .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "Remote folder timed out"))?
}

pub(crate) async fn blocking<T: Send + 'static>(
  op: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> io::Result<T> {
  let permit = FILES.acquire().await.map_err(io::Error::other)?;
  tokio::task::spawn_blocking(move || {
    let _permit = permit;
    op()
  })
  .await
  .map_err(|_| io::Error::other("File worker stopped"))?
}

pub(crate) fn cleanup(op: impl Future<Output = ()> + Send + 'static) {
  if let Ok(rt) = executor() {
    rt.spawn(async move {
      let _ = tokio::time::timeout(Duration::from_secs(4), op).await;
    });
  }
}

/// Unlike a detached runtime task, a job lives only for its owning
/// decoder or frame request. Dropping queued work cancels it.
pub(crate) struct Job<T>(tokio::task::JoinHandle<io::Result<T>>);

pub(crate) fn start<T: Send + 'static>(
  op: impl Future<Output = io::Result<T>> + Send + 'static,
) -> io::Result<Job<T>> {
  Ok(Job(executor()?.spawn(op)))
}

impl<T> Job<T> {
  pub fn is_finished(&self) -> bool {
    self.0.is_finished()
  }

  async fn result(&mut self) -> io::Result<T> {
    (&mut self.0)
      .await
      .map_err(|_| io::Error::other("Media request stopped"))?
  }

  pub fn finish(&mut self) -> io::Result<T> {
    wait(self.result())
  }

  pub fn on_stall(&mut self, delay: Duration, action: impl FnOnce()) -> io::Result<T> {
    wait(async {
      let answer = self.result();
      tokio::pin!(answer);
      match tokio::time::timeout(delay, answer.as_mut()).await {
        Ok(result) => result,
        Err(_) => {
          action();
          answer.await
        }
      }
    })
  }
}

impl<T> Drop for Job<T> {
  fn drop(&mut self) {
    self.0.abort();
  }
}
