//! Ownership of host HTTP streams opened by one guest, including events that arrive before the
//! guest has been told its stream id.

use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, MutexGuard};

use nativeview_http::NV_MOD_HTTP_EVENT_STREAM_CLOSED;

/// Maximum concurrent HTTP streams per guest, counting opens still in flight.
pub(crate) const MAX_ACTIVE_HTTP_STREAMS_PER_ORIGIN: usize = 64;

/// Bound on payload bytes held for streams whose open call has not been answered yet.
const MAX_EARLY_EVENT_BYTES: usize = 16 * 1024 * 1024;

/// One stream event held back until its stream id has been delivered.
pub(crate) struct EarlyEvent {
    stream_id: u64,
    pub event_id: u32,
    pub flags: u32,
    pub payload: Vec<u8>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Delivery {
    /// The guest may use the stream, but earlier events are still being handed over.
    Draining,
    Live,
}

#[derive(Default)]
struct State {
    streams: HashMap<u64, Delivery>,
    /// `open_stream` calls forwarded to the host and not answered yet.
    opening: usize,
    early: VecDeque<EarlyEvent>,
    early_bytes: usize,
}

impl State {
    fn finish_opening(&mut self) {
        self.opening = self.opening.saturating_sub(1);
        if self.opening == 0 {
            // No open call is left that could still claim these ids: they belong to someone else.
            let streams = &self.streams;
            self.early
                .retain(|e| streams.get(&e.stream_id) == Some(&Delivery::Draining));
            self.early_bytes = self.early.iter().map(|e| e.payload.len()).sum();
        }
    }
}

/// Tracks which host streams a guest owns.
///
/// The host starts a stream before it returns the id, so events can overtake the reply. While an
/// open call is in flight, events of unknown streams are held; [`Self::claim`] makes the id the
/// guest's, and [`Self::release`] hands over its held events once the reply has been delivered.
#[derive(Default)]
pub(crate) struct HttpStreamLedger(Mutex<State>);

impl HttpStreamLedger {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Reserves a slot for an `open_stream` call; answer it with `claim` or `abandon`.
    pub(crate) fn reserve(&self) -> bool {
        let mut st = self.lock();
        let free = st.streams.len() + st.opening < MAX_ACTIVE_HTTP_STREAMS_PER_ORIGIN;
        st.opening += usize::from(free);
        free
    }

    /// Ends a reserved open call that produced no stream.
    pub(crate) fn abandon(&self) {
        self.lock().finish_opening();
    }

    /// Ends a reserved open call that produced `stream_id`.
    pub(crate) fn claim(&self, stream_id: u64) {
        let mut st = self.lock();
        if stream_id != 0 {
            st.streams.insert(stream_id, Delivery::Draining);
        }
        st.finish_opening();
    }

    /// Hands the held events of `stream_id` to `deliver` in order, then lets later ones through.
    pub(crate) fn release(&self, stream_id: u64, mut deliver: impl FnMut(EarlyEvent)) {
        loop {
            let batch: Vec<EarlyEvent> = {
                let mut st = self.lock();
                let (mine, others) = std::mem::take(&mut st.early)
                    .into_iter()
                    .partition::<Vec<_>, _>(|e| e.stream_id == stream_id);
                st.early = others.into();
                st.early_bytes = st.early.iter().map(|e| e.payload.len()).sum();
                if mine.is_empty() {
                    if let Some(delivery) = st.streams.get_mut(&stream_id) {
                        *delivery = Delivery::Live;
                    }
                    return;
                }
                if mine
                    .iter()
                    .any(|e| e.event_id == NV_MOD_HTTP_EVENT_STREAM_CLOSED)
                {
                    st.streams.remove(&stream_id);
                }
                mine
            };
            // Delivered without the lock: it may wake the guest, which may call back in here.
            batch.into_iter().for_each(&mut deliver);
        }
    }

    /// Decides whether an event may be delivered now, holding it back when its stream may still
    /// turn out to belong to this guest.
    pub(crate) fn admit(&self, stream_id: u64, event_id: u32, flags: u32, payload: &[u8]) -> bool {
        let mut st = self.lock();
        match st.streams.get(&stream_id) {
            Some(Delivery::Live) => {
                if event_id == NV_MOD_HTTP_EVENT_STREAM_CLOSED {
                    st.streams.remove(&stream_id);
                }
                return true;
            }
            None if st.opening == 0 => return false,
            Some(Delivery::Draining) | None => {}
        }
        let bytes = st.early_bytes.saturating_add(payload.len());
        if bytes <= MAX_EARLY_EVENT_BYTES {
            st.early_bytes = bytes;
            st.early.push_back(EarlyEvent {
                stream_id,
                event_id,
                flags,
                payload: payload.to_vec(),
            });
        }
        false
    }

    pub(crate) fn owns(&self, stream_id: u64) -> bool {
        self.lock().streams.contains_key(&stream_id)
    }

    pub(crate) fn clear(&self) {
        *self.lock() = State::default();
    }
}
