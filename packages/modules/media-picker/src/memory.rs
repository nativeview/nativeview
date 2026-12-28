//! Deterministic in-memory [`MediaPickerBackend`] / [`MediaPickerAsyncBackend`] for headless
//! tests, CI, and simulated previews.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};

use nativeview_abi::{NvModStatus, SurfaceToken};

use crate::policy::{
    validate_asset_ids, validate_capture_options, validate_embedded_options,
    validate_picker_options,
};
use crate::spec::{
    EmbeddedCloseReason, EmbeddedPickerOptions, MediaPickerAsyncBackend, MediaPickerBackend,
    MediaPickerCapabilities, MediaPickerOptions, PickedMedia, SystemCaptureOptions,
};

use crate::table::MediaPickerId;

/// Snapshot of an active embedded inline picker session in [`MemoryMediaPicker`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryEmbeddedSessionSnapshot {
    pub picker_id: MediaPickerId,
    pub owner_surface: SurfaceToken,
    pub options: EmbeddedPickerOptions,
    pub selected: Vec<PickedMedia>,
}

/// Recorded push event emitted by [`MemoryMediaPicker`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MemoryMediaPickerEvent {
    SelectionChanged {
        picker_id: u32,
        items: Vec<PickedMedia>,
    },
    EmbeddedClosed {
        picker_id: u32,
        reason: EmbeddedCloseReason,
    },
    Error {
        picker_id: u32,
        code: i32,
        message: String,
    },
}

type EventListener = Arc<dyn Fn(MemoryMediaPickerEvent) + Send + Sync>;

struct Inner {
    capabilities: MediaPickerCapabilities,
    pick_queue: VecDeque<Result<Vec<PickedMedia>, NvModStatus>>,
    capture_queue: VecDeque<Result<Option<PickedMedia>, NvModStatus>>,
    next_picker_id: u32,
    sessions: BTreeMap<u32, MemoryEmbeddedSessionSnapshot>,
    events: Vec<MemoryMediaPickerEvent>,
    listeners: Vec<EventListener>,
}

/// Thread-safe deterministic in-memory media picker host for tests and simulated showcases.
#[derive(Clone)]
pub struct MemoryMediaPicker {
    inner: Arc<Mutex<Inner>>,
}

impl Default for MemoryMediaPicker {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryMediaPicker {
    /// Creates an in-memory media picker with all capabilities enabled.
    #[must_use]
    pub fn new() -> Self {
        Self::with_capabilities(MediaPickerCapabilities {
            supports_photo_picker: true,
            supports_embedded_picker: true,
            supports_system_camera: true,
            supports_video: true,
            supports_multi_select: true,
            supports_ordered_selection: true,
            reserved0: 0,
            reserved1: 0,
        })
    }

    /// Creates an in-memory media picker with custom advertised capabilities.
    #[must_use]
    pub fn with_capabilities(capabilities: MediaPickerCapabilities) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                capabilities,
                pick_queue: VecDeque::new(),
                capture_queue: VecDeque::new(),
                next_picker_id: 1,
                sessions: BTreeMap::new(),
                events: Vec::new(),
                listeners: Vec::new(),
            })),
        }
    }

    /// Enqueues the next result returned by [`MediaPickerAsyncBackend::pick_media`].
    pub fn enqueue_pick_result(&self, result: Result<Vec<PickedMedia>, NvModStatus>) {
        self.inner.lock().expect("lock").pick_queue.push_back(result);
    }

    /// Enqueues the next result returned by [`MediaPickerAsyncBackend::capture_media`].
    pub fn enqueue_capture_result(&self, result: Result<Option<PickedMedia>, NvModStatus>) {
        self.inner
            .lock()
            .expect("lock")
            .capture_queue
            .push_back(result);
    }

    /// Registers a listener invoked whenever an embedded picker event is emitted.
    pub fn on_event(&self, listener: impl Fn(MemoryMediaPickerEvent) + Send + Sync + 'static) {
        self.inner
            .lock()
            .expect("lock")
            .listeners
            .push(Arc::new(listener));
    }

    /// Simulates the user updating selection inside an open embedded picker session.
    pub fn simulate_selection(
        &self,
        picker_id: u32,
        items: Vec<PickedMedia>,
    ) -> Result<(), NvModStatus> {
        let listeners = {
            let mut g = self.inner.lock().expect("lock");
            let session = g.sessions.get_mut(&picker_id).ok_or(NvModStatus::NotFound)?;
            if session.options.max_selection > 0
                && items.len() > session.options.max_selection as usize
            {
                return Err(NvModStatus::InvalidArg);
            }
            session.selected = items.clone();
            let ev = MemoryMediaPickerEvent::SelectionChanged { picker_id, items };
            g.events.push(ev.clone());
            (g.listeners.clone(), ev)
        };
        for l in listeners.0 {
            l(listeners.1.clone());
        }
        Ok(())
    }

    /// Simulates the user dismissing an open embedded picker session.
    pub fn simulate_dismiss(&self, picker_id: u32) -> Result<(), NvModStatus> {
        self.close_with_reason(None, picker_id, EmbeddedCloseReason::UserDismissed)
    }

    /// Returns a snapshot of an open embedded session, if present.
    #[must_use]
    pub fn session_snapshot(&self, picker_id: u32) -> Option<MemoryEmbeddedSessionSnapshot> {
        self.inner.lock().expect("lock").sessions.get(&picker_id).cloned()
    }

    /// Returns all events emitted so far.
    #[must_use]
    pub fn events(&self) -> Vec<MemoryMediaPickerEvent> {
        self.inner.lock().expect("lock").events.clone()
    }

    fn close_with_reason(
        &self,
        surface: Option<SurfaceToken>,
        picker_id: u32,
        reason: EmbeddedCloseReason,
    ) -> Result<(), NvModStatus> {
        let (listeners, ev) = {
            let mut g = self.inner.lock().expect("lock");
            if let Some(s) = surface {
                let owner = g
                    .sessions
                    .get(&picker_id)
                    .ok_or(NvModStatus::NotFound)?
                    .owner_surface;
                if owner != s {
                    return Err(NvModStatus::NotFound);
                }
            }
            if g.sessions.remove(&picker_id).is_none() {
                return Err(NvModStatus::NotFound);
            }
            let ev = MemoryMediaPickerEvent::EmbeddedClosed { picker_id, reason };
            g.events.push(ev.clone());
            (g.listeners.clone(), ev)
        };
        for l in listeners {
            l(ev.clone());
        }
        Ok(())
    }
}

impl MediaPickerBackend for MemoryMediaPicker {
    fn capabilities(&self, _surface: SurfaceToken) -> Result<MediaPickerCapabilities, NvModStatus> {
        Ok(self.inner.lock().expect("lock").capabilities)
    }

    fn open_embedded(
        &self,
        surface: SurfaceToken,
        opts: EmbeddedPickerOptions,
    ) -> Result<u32, NvModStatus> {
        validate_embedded_options(&opts)?;
        let mut g = self.inner.lock().expect("lock");
        if !g.capabilities.supports_embedded_picker {
            return Err(NvModStatus::Unsupported);
        }
        let mut id = g.next_picker_id.max(1);
        while g.sessions.contains_key(&id) {
            id = id.wrapping_add(1).max(1);
        }
        g.next_picker_id = id.wrapping_add(1).max(1);
        g.sessions.insert(
            id,
            MemoryEmbeddedSessionSnapshot {
                picker_id: MediaPickerId(id),
                owner_surface: surface,
                options: opts,
                selected: Vec::new(),
            },
        );
        Ok(id)
    }

    fn update_embedded(
        &self,
        surface: SurfaceToken,
        picker_id: u32,
        opts: EmbeddedPickerOptions,
    ) -> Result<(), NvModStatus> {
        if picker_id == 0 {
            return Err(NvModStatus::InvalidArg);
        }
        validate_embedded_options(&opts)?;
        let mut g = self.inner.lock().expect("lock");
        let session = g.sessions.get_mut(&picker_id).ok_or(NvModStatus::NotFound)?;
        if session.owner_surface != surface {
            return Err(NvModStatus::NotFound);
        }
        if opts.max_selection > 0 && session.selected.len() > opts.max_selection as usize {
            session.selected.truncate(opts.max_selection as usize);
        }
        session.options = opts;
        Ok(())
    }

    fn deselect_items(
        &self,
        surface: SurfaceToken,
        picker_id: u32,
        asset_ids: Vec<String>,
    ) -> Result<(), NvModStatus> {
        if picker_id == 0 || asset_ids.is_empty() {
            return Err(NvModStatus::InvalidArg);
        }
        validate_asset_ids(&asset_ids)?;
        let (listeners, ev) = {
            let mut g = self.inner.lock().expect("lock");
            let session = g.sessions.get_mut(&picker_id).ok_or(NvModStatus::NotFound)?;
            if session.owner_surface != surface {
                return Err(NvModStatus::NotFound);
            }
            session
                .selected
                .retain(|item| !asset_ids.iter().any(|id| id == &item.asset_id));
            let ev = MemoryMediaPickerEvent::SelectionChanged {
                picker_id,
                items: session.selected.clone(),
            };
            g.events.push(ev.clone());
            (g.listeners.clone(), ev)
        };
        for l in listeners {
            l(ev.clone());
        }
        Ok(())
    }

    fn close_embedded(&self, surface: SurfaceToken, picker_id: u32) -> Result<(), NvModStatus> {
        if picker_id == 0 {
            return Err(NvModStatus::InvalidArg);
        }
        self.close_with_reason(Some(surface), picker_id, EmbeddedCloseReason::Programmatic)
    }
}

impl MediaPickerAsyncBackend for MemoryMediaPicker {
    fn pick_media(
        &self,
        _surface: SurfaceToken,
        opts: MediaPickerOptions,
        on_done: Box<dyn FnOnce(Result<Vec<PickedMedia>, NvModStatus>) + Send>,
    ) -> Option<u64> {
        if let Err(st) = validate_picker_options(&opts) {
            on_done(Err(st));
            return None;
        }
        let res = {
            let mut g = self.inner.lock().expect("lock");
            if !g.capabilities.supports_photo_picker {
                Err(NvModStatus::Unsupported)
            } else {
                g.pick_queue.pop_front().unwrap_or_else(|| Ok(Vec::new()))
            }
        };
        on_done(res);
        None
    }

    fn capture_media(
        &self,
        _surface: SurfaceToken,
        opts: SystemCaptureOptions,
        on_done: Box<dyn FnOnce(Result<Option<PickedMedia>, NvModStatus>) + Send>,
    ) -> Option<u64> {
        if let Err(st) = validate_capture_options(&opts) {
            on_done(Err(st));
            return None;
        }
        let res = {
            let mut g = self.inner.lock().expect("lock");
            if !g.capabilities.supports_system_camera {
                Err(NvModStatus::Unsupported)
            } else {
                g.capture_queue.pop_front().unwrap_or(Ok(None))
            }
        };
        on_done(res);
        None
    }
}
