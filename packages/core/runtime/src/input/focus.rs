//! What the runtime knows of the focus of a surface: which node has it, and whether people came to
//! it with keys. The host reports the first, the input that went through here tells the second.

use nativeview_abi::{InteractionEvent, NodeId, ValidatedEvent, ValidatedEvents};
use nativeview_engine::ext::input::modality_after;
use nativeview_layout::{DynLayoutEngine, FocusMove, LaidOutScene};
use nativeview_store::NodeStore;
use nativeview_tables::interaction::{FocusModality, InteractionState};

/// Remembers whether people use keys or a pointer, and ends a series of clicks at every key.
/// Returns what they used before `events`.
pub(crate) fn observe_modality(
    scene: &mut LaidOutScene<DynLayoutEngine>,
    events: ValidatedEvents<'_>,
) -> FocusModality {
    let before = scene.interaction_tracker().last_input_modality();
    let mut modality = before;
    for ev in events.iter() {
        if ev.interaction() == Some(InteractionEvent::KeyDown) {
            scene.reset_click_count();
        }
        modality = modality_after(modality, &ev);
    }
    scene.record_input_modality(modality);
    before
}

/// Whether a host that asks for the next element in this `direction` does so for a key. It may keep that key to itself
/// when nobody listens for it. The first element is what an overlay gives the focus to when it opens.
#[inline]
pub(crate) fn is_key_move(direction: FocusMove) -> bool {
    direction != FocusMove::First
}

/// Applies `(target, modality)` to the scene via [`LaidOutScene::set_focus_in_store`] (or the
/// headless fallback), returning `true` only when focus or modality actually changed.
#[inline]
pub(crate) fn sync_focus_in_store(
    store: &NodeStore,
    scene: Option<&mut LaidOutScene<DynLayoutEngine>>,
    headless_focused: &mut Option<NodeId>,
    target: Option<NodeId>,
    modality: FocusModality,
) -> bool {
    if let Some(scene) = scene {
        let tracker = scene.interaction_tracker();
        if tracker.focused() == target && tracker.focus_modality() == modality {
            return false;
        }
        let _ = scene.set_focus_in_store(store, target, modality);
        true
    } else if *headless_focused != target {
        *headless_focused = target;
        true
    } else {
        false
    }
}

/// Synchronizes one incoming `Focus` or `Blur` event into the scene/headless focus tracker.
/// Returns `true` when scene focus/modality actually changed (only when a scene is present).
#[inline]
pub(crate) fn sync_incoming_focus_event(
    store: &NodeStore,
    scene: Option<&mut LaidOutScene<DynLayoutEngine>>,
    headless_focused: &mut Option<NodeId>,
    ev: &ValidatedEvent<'_>,
) -> bool {
    let has_scene = scene.is_some();
    let changed = match ev.interaction() {
        Some(InteractionEvent::Focus) => {
            let target = ev.node();
            // A host that repeats a focus move of the engine says nothing new: the move keeps its focus ring.
            let repeats = scene.as_deref().is_some_and(|scene| {
                let tracker = scene.interaction_tracker();
                tracker.focused() == Some(target)
                    && tracker.focus_modality() == FocusModality::Programmatic
                    && (!ev.focus_visible() || tracker.state(target).contains(InteractionState::FOCUS_VISIBLE))
            });
            if repeats {
                false
            } else if !target.is_null() && store.is_live(target) {
                let modality = if ev.focus_visible() {
                    FocusModality::Keyboard
                } else {
                    FocusModality::Pointer
                };
                sync_focus_in_store(store, scene, headless_focused, Some(target), modality)
            } else {
                false
            }
        }
        Some(InteractionEvent::Blur) => {
            let target = ev.node();
            let current = scene
                .as_deref()
                .map_or(*headless_focused, |s| s.interaction_tracker().focused());
            if current == Some(target) {
                sync_focus_in_store(store, scene, headless_focused, None, FocusModality::Programmatic)
            } else {
                false
            }
        }
        _ => false,
    };
    has_scene && changed
}

/// [`sync_incoming_focus_event`] for every event of a batch.
#[inline]
pub(crate) fn sync_focus_batch(
    store: &NodeStore,
    mut scene: Option<&mut LaidOutScene<DynLayoutEngine>>,
    headless_focused: &mut Option<NodeId>,
    events: ValidatedEvents<'_>,
) -> bool {
    let mut changed = false;
    for ev in events.iter() {
        changed |= sync_incoming_focus_event(store, scene.as_deref_mut(), headless_focused, &ev);
    }
    changed
}
