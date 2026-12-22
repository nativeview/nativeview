//! Single-frame CSS transition suppression on live `wasm32` DOM commits (e.g. theme skin or
//! polarity switches): applies `.nv-no-transition` to the surface mount root before styles flush
//! and clears it on the next `requestAnimationFrame`.

use std::cell::Cell;
use std::rc::Rc;

use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;

/// CSS class toggled on the mount root during a `ChangeSet::suppress_transitions` commit frame.
pub(crate) const NO_TRANSITION_CLASS: &str = "nv-no-transition";

thread_local! {
    static NEXT_GEN: Cell<u64> = const { Cell::new(0) };
}

/// Applies `.nv-no-transition` to `mount_root` before palette/style mutations flush so the browser
/// snaps properties immediately instead of interpolating across a theme switch.
pub(crate) fn begin(mount_root: &web_sys::Element) -> u64 {
    let epoch = NEXT_GEN.with(|g| {
        let next = g.get().wrapping_add(1).max(1);
        g.set(next);
        next
    });
    let _ = mount_root.class_list().add_1(NO_TRANSITION_CLASS);
    epoch
}

/// Schedules removal of `.nv-no-transition` on the next `requestAnimationFrame` once `epoch` is
/// still the latest suppression epoch (back-to-back theme switches never clear early).
pub(crate) fn schedule_clear(mount_root: &web_sys::Element, epoch: u64) {
    let Some(win) = web_sys::window() else {
        let _ = mount_root.class_list().remove_1(NO_TRANSITION_CLASS);
        return;
    };
    let root = mount_root.clone();
    let slot: Rc<Cell<Option<Closure<dyn FnMut()>>>> = Rc::new(Cell::new(None));
    let slot_cb = Rc::clone(&slot);
    let cb = Closure::once(move || {
        let is_latest = NEXT_GEN.with(|g| g.get() == epoch);
        if is_latest {
            let _ = root.class_list().remove_1(NO_TRANSITION_CLASS);
        }
        let _ = slot_cb.take();
    });
    if win
        .request_animation_frame(cb.as_ref().unchecked_ref())
        .is_err()
    {
        let _ = mount_root.class_list().remove_1(NO_TRANSITION_CLASS);
        return;
    }
    slot.set(Some(cb));
}
