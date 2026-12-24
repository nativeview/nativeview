//! Bounded reliable outbound queue of one peer, from which the waiting frames of a channel can be
//! withdrawn.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use bytes::Bytes;
use tokio::sync::mpsc;
use tokio::sync::mpsc::error::TrySendError;

use nativeview_wire_core::{MAX_WIRE_FRAME_BYTES, NvWireChannel, NvWireHeader};

/// Number of [`NvWireChannel`] ids.
const CHANNELS: usize = NvWireChannel::Push as usize + 1;

#[derive(Default)]
struct Withdrawn {
    /// Number of the next frame.
    next: AtomicU64,
    /// Per channel: frames below this number must not go out.
    before: [AtomicU64; CHANNELS],
}

/// Sending half. Never waits.
#[derive(Clone)]
pub(crate) struct ReliableSender {
    tx: mpsc::Sender<(u64, Bytes)>,
    withdrawn: Arc<Withdrawn>,
}

/// Receiving half, owned by the writer task of the peer.
pub(crate) struct ReliableReceiver {
    rx: mpsc::Receiver<(u64, Bytes)>,
    withdrawn: Arc<Withdrawn>,
}

pub(crate) fn reliable_queue(cap: usize) -> (ReliableSender, ReliableReceiver) {
    let (tx, rx) = mpsc::channel(cap.max(1));
    let withdrawn = Arc::new(Withdrawn::default());
    let sender = ReliableSender {
        tx,
        withdrawn: Arc::clone(&withdrawn),
    };
    (sender, ReliableReceiver { rx, withdrawn })
}

impl ReliableSender {
    /// Queues an encoded frame, or gives it back.
    pub(crate) fn try_send(&self, frame: Bytes) -> Result<(), TrySendError<Bytes>> {
        let number = self.withdrawn.next.fetch_add(1, Ordering::AcqRel);
        self.tx.try_send((number, frame)).map_err(|err| match err {
            TrySendError::Full((_, frame)) => TrySendError::Full(frame),
            TrySendError::Closed((_, frame)) => TrySendError::Closed(frame),
        })
    }

    #[inline]
    pub(crate) fn capacity(&self) -> usize {
        self.tx.capacity()
    }

    /// Withdraws every frame of `channel` that is queued now. Later ones are not affected.
    pub(crate) fn withdraw(&self, channel: NvWireChannel) {
        let next = self.withdrawn.next.load(Ordering::Acquire);
        self.withdrawn.before[channel as usize].fetch_max(next, Ordering::AcqRel);
    }
}

impl ReliableReceiver {
    /// Waits for the next frame that was not withdrawn. `None` once all senders are gone.
    pub(crate) async fn recv(&mut self) -> Option<Bytes> {
        loop {
            let (number, frame) = self.rx.recv().await?;
            let is_withdrawn = NvWireHeader::decode(&frame, MAX_WIRE_FRAME_BYTES).is_ok_and(|h| {
                number < self.withdrawn.before[h.channel as usize].load(Ordering::Acquire)
            });
            if !is_withdrawn {
                return Some(frame);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::framing::encode_wire_frame_parts;
    use nativeview_wire_core::NvWireKind;

    fn frame(channel: NvWireChannel, kind: NvWireKind, mark: u8) -> Bytes {
        encode_wire_frame_parts(channel, kind, 0, u32::from(mark), &[mark]).expect("frame")
    }

    fn sync(mark: u8) -> Bytes {
        frame(NvWireChannel::StateSync, NvWireKind::CrdtDelta, mark)
    }

    #[tokio::test]
    async fn withdrawing_takes_the_waiting_frames_of_one_channel_only() {
        let (tx, mut rx) = reliable_queue(8);
        let scene = frame(NvWireChannel::UiScene, NvWireKind::CommandDelta, 9);
        let presence = frame(NvWireChannel::Presence, NvWireKind::Presence, 8);
        for bytes in [sync(1), scene.clone(), sync(2), presence.clone()] {
            tx.try_send(bytes).expect("room");
        }
        tx.withdraw(NvWireChannel::StateSync);
        // Another handle of the same queue counts on.
        tx.clone().try_send(sync(3)).expect("room");
        drop(tx);
        let mut out = Vec::new();
        while let Some(bytes) = rx.recv().await {
            out.push(bytes);
        }
        assert_eq!(out, [scene, presence, sync(3)]);
    }

    #[test]
    fn a_full_queue_gives_the_frame_back() {
        let (tx, rx) = reliable_queue(1);
        tx.try_send(sync(1)).expect("room");
        assert_eq!(tx.capacity(), 0);
        assert!(matches!(tx.try_send(sync(2)), Err(TrySendError::Full(f)) if f == sync(2)));
        drop(rx);
        assert!(matches!(tx.try_send(sync(3)), Err(TrySendError::Closed(_))));
    }
}
