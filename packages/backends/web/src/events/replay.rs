//! Pre-hydration global event capture (`<script data-nv-replay>`), pre-hydration JS-SPA
//! navigation for `ReplayScope::Page`, and atomic replay into [`EventBatchBuf`] on hydration
//! handoff.
//!
//! Policy before WASM boots:
//! - Same-origin `<a href="...">` links inside a `ReplayScope::Page` mount (primary button, no
//!   modifiers, no `download`, no `data-nv-hard-nav="true"`, `target` empty/`_self`) are
//!   intercepted with `e.preventDefault()`, fetched in-place via `fetch` + `DOMParser` while
//!   WASM continues downloading/compiling uninterrupted, and swapped into `#mount_id` along with
//!   `style[data-nv-ssr]` / `style[data-nv-ssr-chunk]`, `meta[name^="nv-"]`, `script[data-nv-chunks]`
//!   (parsed into `document.__nvHost._initialChunks`), `script[data-nv-state=snapshot]`, and
//!   `document.title`. When `document.startViewTransition` is used, `updateCallbackDone` is awaited
//!   before updating history or clearing `document.__nvHost.nav[mountId]` so hydration never races
//!   an unapplied DOM swap. Clicking the same in-flight target keeps the existing `fetch` (updating
//!   only its hash); clicking a different target aborts the previous `AbortController`. Any fetch
//!   error, non-HTML response, cross-origin redirect, or missing mount falls back to
//!   `location.assign(href)`.
//! - `document.__nvHost.nav[mountId]` exposes the in-flight navigation `Promise` so the WASM
//!   bootstrap can `while (document.__nvHost?.nav?.[id]) await document.__nvHost.nav[id]` before
//!   `hydrate_into`, reusing the in-flight fetch and hydrating directly onto the target page.
//! - `<input>` / `<textarea>` / `<select>` typing is NEVER `preventDefault()`'d: browser updates
//!   `.value` at 0ms and 3-way `PreferLocal` control reconciliation preserves dirty controls on hydration.
//! - Interactive non-link clicks, form submits, and keyboard shortcuts (`Meta`/`Ctrl`/`Escape`/
//!   `Enter`) are captured in a bounded queue (`MAX_REPLAY_QUEUE_LEN = 64`).
//! - `document.__nvHost.replay[mountId]()` ([`crate::document_host`]) atomically detaches every
//!   listener of that mount (including `popstate`), aborts any unawaited navigation fetch, freezes
//!   & clears its queue, and returns the captured events once — guaranteeing zero double-firing
//!   across hydration, independently per mount.

use nativeview_abi::{EventBatchBuf, EventFlags, NodeId, SurfaceId, TimestampUs};

/// Maximum age (in milliseconds) of a pre-hydration event eligible for replay.
/// Events older than this threshold are dropped as stale.
pub const MAX_REPLAY_AGE_MS: u64 = 10_000;

/// Maximum number of pre-hydration events buffered by `<script data-nv-replay>`.
pub const MAX_REPLAY_QUEUE_LEN: usize = 64;

/// What a mount's pre-hydration script captures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplayScope {
    /// The page's root surface: clicks, pre-hydration JS-SPA `<a href>` navigation + `popstate`,
    /// submits, keys inside the mount, and shortcut keys aimed at `<body>`.
    Page,
    /// A lazily hydrated island inside a live host page: clicks and submits inside the mount
    /// only. Keys and page navigation stay with the hydrated host, which routes them once the
    /// island is live; intercepting them here would conflict with the host.
    Island,
}

/// Upper bound of [`pre_hydration_replay_script_tag`]'s output for a 64-byte mount id
/// (~3.8 KiB raw / ~1.5 KiB brotli, covering pre-hydration capture, JS-SPA navigation,
/// `script[data-nv-chunks]` + `meta[name^="nv-"]` transfer, and `startViewTransition` sync).
pub const REPLAY_SCRIPT_MAX_BYTES: usize = 4096;

const REPLAY_PAGE_FN: &str = include_str!(concat!(env!("OUT_DIR"), "/replay_page.min.js"));
const REPLAY_ISLAND_FN: &str = include_str!(concat!(env!("OUT_DIR"), "/replay_island.min.js"));

/// Minified, self-contained inline `<script data-nv-replay>` tag compiled from
/// `packages/backends/web/js/replay_{page,island}.js` at build time via `oxc`. Captures
/// pre-hydration interactions inside `#mount_id` (emitted right after the mount element) and
/// registers its drain as `document.__nvHost.replay[mount_id]` (plus
/// `document.__nvHost.nav[mount_id]` for in-flight pre-hydration JS-SPA navigations in
/// `ReplayScope::Page`). Non-identifier characters of `mount_id` are dropped.
pub fn pre_hydration_replay_script_tag(mount_id: &str, scope: ReplayScope) -> String {
    let id: String = mount_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .take(64)
        .collect();
    match scope {
        ReplayScope::Page => format!(
            "<script data-nv-replay>({REPLAY_PAGE_FN})('{id}','{esc}');</script>",
            esc = nativeview_abi::CLOSE_KEY_ESCAPE,
        ),
        ReplayScope::Island => format!("<script data-nv-replay>({REPLAY_ISLAND_FN})('{id}');</script>"),
    }
}

/// Typed pre-hydration user interaction drained atomically from `window.__nvReplayDrain()`.
#[derive(Debug, Clone, PartialEq)]
pub enum CapturedPreHydrationEvent {
    /// Captured click / pointer press before WASM hydration completed.
    Press {
        /// SSR `data-nv-id` (later remapped to client [`NodeId`]).
        node_id: NodeId,
        /// Viewport X coordinate in CSS pixels.
        x: f32,
        /// Viewport Y coordinate in CSS pixels.
        y: f32,
        /// Elapsed age in milliseconds since capture.
        age_ms: u64,
    },
    /// Captured shortcut / navigation `keydown` before WASM hydration completed.
    KeyDown {
        /// SSR `data-nv-id` (later remapped to client [`NodeId`]).
        node_id: NodeId,
        /// W3C `KeyboardEvent.key` string.
        key: String,
        /// Whether the Meta / Command modifier was held.
        meta: bool,
        /// Whether the Control modifier was held.
        ctrl: bool,
        /// Whether the Shift modifier was held.
        shift: bool,
        /// Whether the Alt / Option modifier was held.
        alt: bool,
        /// Elapsed age in milliseconds since capture.
        age_ms: u64,
    },
    /// Captured form submission before WASM hydration completed.
    Submit {
        /// SSR `data-nv-id` (later remapped to client [`NodeId`]).
        node_id: NodeId,
        /// Submitted input/form control value string.
        value: String,
        /// Elapsed age in milliseconds since capture.
        age_ms: u64,
    },
}

impl CapturedPreHydrationEvent {
    /// Returns the target [`NodeId`] associated with this captured event.
    #[inline]
    pub fn node_id(&self) -> NodeId {
        match self {
            Self::Press { node_id, .. }
            | Self::KeyDown { node_id, .. }
            | Self::Submit { node_id, .. } => *node_id,
        }
    }

    /// Returns this event retargeted at `node_id` (SSR -> client `NodeId` remapping).
    #[inline]
    pub fn with_node_id(mut self, node_id: NodeId) -> Self {
        match &mut self {
            Self::Press { node_id: n, .. }
            | Self::KeyDown { node_id: n, .. }
            | Self::Submit { node_id: n, .. } => *n = node_id,
        }
        self
    }

    /// Returns the elapsed age of this event in milliseconds since capture.
    #[inline]
    pub fn age_ms(&self) -> u64 {
        match self {
            Self::Press { age_ms, .. }
            | Self::KeyDown { age_ms, .. }
            | Self::Submit { age_ms, .. } => *age_ms,
        }
    }
}

/// Pure-Rust pre-hydration replay filter: preserves chronological order while dropping events
/// older than [`MAX_REPLAY_AGE_MS`] or targeting nodes absent from the hydrated tree.
pub fn drain_valid_pre_hydration_events(
    events: Vec<CapturedPreHydrationEvent>,
    mut node_exists: impl FnMut(NodeId) -> bool,
) -> Vec<CapturedPreHydrationEvent> {
    events
        .into_iter()
        .filter(|ev| ev.age_ms() <= MAX_REPLAY_AGE_MS && node_exists(ev.node_id()))
        .collect()
}

/// Appends a validated [`CapturedPreHydrationEvent`] into `out`.
#[allow(clippy::too_many_arguments)] pub fn push_pre_hydration_event(
    ev: &CapturedPreHydrationEvent, store: &nativeview_store::NodeStore, state: &crate::events::WebEventState,
    registry: &crate::table_system::WebTableRegistry, surface_id: SurfaceId, timestamp: TimestampUs,
    target_node_id: NodeId, out: &mut EventBatchBuf,
) {
    match ev {
        CapturedPreHydrationEvent::Press { x, y, .. } => {
            out.push_press(surface_id, target_node_id, timestamp, *x, *y);
        }
        CapturedPreHydrationEvent::KeyDown {
            key,
            meta,
            ctrl,
            shift,
            alt,
            ..
        } => {
            let flags = EventFlags::from_modifiers(*meta, *ctrl, *shift, *alt, false);
            out.push_key_down(nativeview_abi::KeyEventInput { surface: surface_id, node: target_node_id, timestamp, key, code: "", flags, key_code: 0 });
        }
        CapturedPreHydrationEvent::Submit { value, .. } => {
            let _ = registry.push_submit_replay(store, state, surface_id, target_node_id, timestamp, value, out);
        }
    }
}

#[cfg(all(target_arch = "wasm32", feature = "hydrate"))]
#[wasm_bindgen::prelude::wasm_bindgen(inline_js = "
export function nv_drain_pre_hydration_replay(container, push_press, push_key, push_submit) {
  try {
    const replay = container.ownerDocument.__nvHost?.replay;
    const fn = replay && replay[container.id];
    if (typeof fn !== 'function') return;
    delete replay[container.id];
    const now = Date.now();
    const list = fn() || [];
    for (let i = 0; i < list.length; i++) {
      const e = list[i];
      if (!e || typeof e !== 'object') continue;
      const age = Math.max(0, now - (Number(e.t) || 0));
      const id = (Number(e.id) || 0) >>> 0;
      if (e.k === 'p') {
        push_press(id, Number(e.x) || 0, Number(e.y) || 0, age);
      } else if (e.k === 'k') {
        push_key(id, String(e.key || ''), !!e.m, !!e.c, !!e.sh, !!e.a, age);
      } else if (e.k === 's') {
        push_submit(id, String(e.v || ''), age);
      }
    }
  } catch (_) {}
}
")]
extern "C" {
    fn nv_drain_pre_hydration_replay(
        container: &web_sys::Element,
        push_press: &mut dyn FnMut(u32, f32, f32, f64),
        push_key: &mut dyn FnMut(u32, String, bool, bool, bool, bool, f64),
        push_submit: &mut dyn FnMut(u32, String, f64),
    );
}

/// Atomically invokes `container`'s pre-hydration drain on `wasm32`, detaching its listeners
/// and returning all captured events as typed [`CapturedPreHydrationEvent`] values.
#[cfg(all(target_arch = "wasm32", feature = "hydrate"))]
pub(crate) fn drain_browser_pre_hydration_events(
    container: &web_sys::Element,
) -> Vec<CapturedPreHydrationEvent> {
    let out = std::cell::RefCell::new(Vec::new());
    let mut push_press = |node_id: u32, x: f32, y: f32, age_ms: f64| {
        let Some(node_id) = NodeId::from_raw(node_id) else {
            return;
        };
        out.borrow_mut().push(CapturedPreHydrationEvent::Press {
            node_id,
            x,
            y,
            age_ms: if age_ms.is_finite() && age_ms >= 0.0 {
                age_ms as u64
            } else {
                u64::MAX
            },
        });
    };
    let mut push_key =
        |node_id: u32, key: String, meta: bool, ctrl: bool, shift: bool, alt: bool, age_ms: f64| {
            let Some(node_id) = NodeId::from_raw(node_id) else {
                return;
            };
            out.borrow_mut().push(CapturedPreHydrationEvent::KeyDown {
                node_id,
                key,
                meta,
                ctrl,
                shift,
                alt,
                age_ms: if age_ms.is_finite() && age_ms >= 0.0 {
                    age_ms as u64
                } else {
                    u64::MAX
                },
            });
        };
    let mut push_submit = |node_id: u32, value: String, age_ms: f64| {
        let Some(node_id) = NodeId::from_raw(node_id) else {
            return;
        };
        out.borrow_mut().push(CapturedPreHydrationEvent::Submit {
            node_id,
            value,
            age_ms: if age_ms.is_finite() && age_ms >= 0.0 {
                age_ms as u64
            } else {
                u64::MAX
            },
        });
    };
    nv_drain_pre_hydration_replay(container, &mut push_press, &mut push_key, &mut push_submit);
    out.into_inner()
}
