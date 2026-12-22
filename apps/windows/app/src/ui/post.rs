//! Any thread -> UI thread: `post` queues a closure that a foreground task runs on the
//! gpui app.

use std::sync::OnceLock;

use futures::channel::mpsc::{unbounded, UnboundedSender};
use futures::StreamExt;
use gpui::App;

type Job = Box<dyn FnOnce(&mut App) + Send>;

static QUEUE: OnceLock<UnboundedSender<Job>> = OnceLock::new();

/// Runs `f` on the UI thread soon, in order. Before [`install`] (unit tests) it is dropped.
pub fn post(f: impl FnOnce(&mut App) + Send + 'static) {
    if let Some(tx) = QUEUE.get() {
        let _ = tx.unbounded_send(Box::new(f));
    }
}

/// Call once at startup, on the UI thread.
pub fn install(cx: &mut App) {
    let (tx, mut rx) = unbounded::<Job>();
    let _ = QUEUE.set(tx);
    cx.spawn(async move |cx| {
        while let Some(job) = rx.next().await {
            cx.update(|cx| job(cx));
        }
    })
    .detach();
}
