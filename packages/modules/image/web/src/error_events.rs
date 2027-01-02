//! `wasm32` image load-error sink registration, pre-hydration failed-image probing, and
//! deduplicated custom `"error"` event emission for [`super::ImageWebSystem`].

use std::cell::RefCell;

use nativeview_backend_web::WebRootEventSinks;
use nativeview_store::{NodeId, ResourceId};
use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlImageElement};

struct ErrorRecord {
    system: u64,
    node: NodeId,
    source_sig: (ResourceId, u64),
    /// The first commit finds errors before it has attached the events of the surface.
    sent: bool,
}

thread_local! {
    static SINKS: RefCell<Vec<(u64, WebRootEventSinks)>> = const { RefCell::new(Vec::new()) };
    static REPORTED_ERRORS: RefCell<Vec<ErrorRecord>> = const { RefCell::new(Vec::new()) };
}

/// Registers the active surface's [`WebRootEventSinks`] for `system` so connected probes and
/// corrupt inline payloads can emit `"error"` custom events back into the reactive tree, and sends the
/// errors that were found before.
pub(crate) fn set_event_sinks(system: u64, sinks: WebRootEventSinks) {
    SINKS.with(|cell| {
        let mut list = cell.borrow_mut();
        if let Some((_, slot)) = list.iter_mut().find(|(id, _)| *id == system) {
            *slot = sinks;
        } else {
            list.push((system, sinks));
        }
    });
    send_errors(system);
}

fn send_errors(system: u64) {
    let Some(sinks) =
        SINKS.with(|cell| cell.borrow().iter().find(|(id, _)| *id == system).map(|(_, sinks)| sinks.clone()))
    else {
        return;
    };
    let unsent: Vec<NodeId> = REPORTED_ERRORS.with(|cell| {
        let mut list = cell.borrow_mut();
        list.iter_mut()
            .filter(|e| e.system == system && !e.sent)
            .map(|e| {
                e.sent = true;
                e.node
            })
            .collect()
    });
    for node in unsent {
        sinks.emit(|q, sid, ts| q.push_custom(sid, node, ts, "error", &[]));
    }
}

/// Emits a custom `"error"` event on `node` once per `(system, node, source_sig)`.
pub(crate) fn emit_error_once(system: u64, node: NodeId, source_sig: (ResourceId, u64)) {
    REPORTED_ERRORS.with(|cell| {
        let mut list = cell.borrow_mut();
        list.retain(|e| e.system != system || e.node != node || e.source_sig == source_sig);
        if !list.iter().any(|e| e.system == system && e.node == node) {
            list.push(ErrorRecord { system, node, source_sig, sent: false });
        }
    });
    send_errors(system);
}

fn clear_reported_error(system: u64, node: NodeId) {
    REPORTED_ERRORS.with(|cell| {
        let mut list = cell.borrow_mut();
        if let Some(pos) = list.iter().position(|e| e.system == system && e.node == node) {
            list.swap_remove(pos);
        }
    });
}

/// Detects `<img>` elements that already failed before WASM attached its capture-phase
/// `"error"` listener (e.g. an SSR-adopted broken URL) and emits `"error"` once.
pub(crate) fn probe_failed_image(
    system: u64,
    node: NodeId,
    el: &Element,
    source_sig: (ResourceId, u64),
    has_source: bool,
) {
    let Some(img) = el.dyn_ref::<HtmlImageElement>() else { return };
    if img.complete() {
        if img.natural_width() > 0 {
            clear_reported_error(system, node);
        } else if has_source {
            emit_error_once(system, node, source_sig);
        }
    }
}

/// Prunes error records for unmounted nodes after each live commit.
pub(crate) fn after_commit(
    system: u64,
    live: &nativeview_abi::hash::HashMap<NodeId, Element>,
) {
    REPORTED_ERRORS.with(|cell| {
        let mut list = cell.borrow_mut();
        let mut i = 0;
        while i < list.len() {
            let keep = list[i].system != system || live.contains_key(&list[i].node);
            if !keep {
                list.swap_remove(i);
            } else {
                i += 1;
            }
        }
    });
}

/// Releases error sinks and records owned by `system` when its backend drops.
pub(crate) fn dispose_system(system: u64) {
    SINKS.with(|cell| {
        let mut list = cell.borrow_mut();
        if let Some(pos) = list.iter().position(|(id, _)| *id == system) {
            list.swap_remove(pos);
        }
    });
    REPORTED_ERRORS.with(|cell| {
        let mut list = cell.borrow_mut();
        let mut i = 0;
        while i < list.len() {
            if list[i].system == system {
                list.swap_remove(i);
            } else {
                i += 1;
            }
        }
    });
}
