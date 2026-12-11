//! Bridge between the tokio runtime (HTTP) and the GLib main loop (UI).
//!
//! Network futures run on a small tokio runtime; the awaiting side is a
//! `glib::spawn_future_local` task, so the UI thread never blocks and widget
//! code can stay single-threaded.

use std::future::Future;
use std::sync::OnceLock;

use tokio::runtime::Runtime;

fn runtime() -> &'static Runtime {
    static RT: OnceLock<Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .thread_name("stereo-net")
            .build()
            .expect("tokio runtime")
    })
}

/// Run `fut` on the network runtime; the returned future resolves on whatever executor awaits it
/// (the GLib main context).
pub async fn net<T, F>(fut: F) -> T
where
    T: Send + 'static,
    F: Future<Output = T> + Send + 'static,
{
    let (tx, rx) = futures_channel::oneshot::channel();
    runtime().spawn(async move {
        let _ = tx.send(fut.await);
    });
    rx.await.expect("network task dropped")
}

/// Fire and forget on the network runtime.
pub fn spawn_bg<F: Future<Output = ()> + Send + 'static>(fut: F) {
    runtime().spawn(fut);
}

/// Run `fut` to completion from a non-async thread, giving up after `limit` (used once, on the way out).
pub fn block_with_timeout<T, F: Future<Output = T>>(fut: F, limit: std::time::Duration) -> Option<T> {
    runtime().block_on(async { tokio::time::timeout(limit, fut).await.ok() })
}
