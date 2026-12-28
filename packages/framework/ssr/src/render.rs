//! Core pre-headers shell pass, adaptive Light-DOM fast path, and cancellation-safe out-of-order
//! Declarative Shadow DOM streaming loop executed on a `LocalSet` worker.

use core::pin::Pin;

use bytes::Bytes;
use tokio::sync::mpsc;

pub(crate) async fn send_chunk_until_deadline(
    tx: &mpsc::Sender<Bytes>,
    deadline: &mut Pin<&mut tokio::time::Sleep>,
    chunk: Bytes,
) -> bool {
    tokio::select! {
        biased;
        res = tx.send(chunk) => res.is_ok(),
        _ = &mut *deadline => false,
    }
}

