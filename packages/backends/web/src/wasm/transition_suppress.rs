//! Single-frame CSS transition suppression on live `wasm32` DOM commits (e.g. theme skin or
//! polarity switches): applies `.nv-no-transition` to the surface mount root before styles flush
//! and clears it after the suppressed frame has painted via double-`requestAnimationFrame`.

use std::cell::Cell;
use std::rc::Rc;

use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;

/// CSS class toggled on the mount root during a `ChangeSet::suppress_transitions` commit frame.
pub(crate) const NO_TRANSITION_CLASS: &str = "nv-no-transition";

/// Advances `epoch_cell` and applies `.nv-no-transition` to `mount_root` before palette/style
/// mutations flush so the browser snaps properties immediately instead of interpolating across a
/// theme switch.
pub(crate) fn begin(mount_root: &web_sys::Element, epoch_cell: &Cell<u64>) -> u64 {
    let epoch = epoch_cell.get().wrapping_add(1).max(1);
    epoch_cell.set(epoch);
    let _ = mount_root.class_list().add_1(NO_TRANSITION_CLASS);
    epoch
}

/// Immediately clears `.nv-no-transition` and invalidates any pending rAF clear callbacks
/// (called on surface detach so unmounted roots are never left suppressed).
pub(crate) fn clear_now(mount_root: Option<&web_sys::Element>, epoch_cell: &Cell<u64>) {
    epoch_cell.set(epoch_cell.get().wrapping_add(1).max(1));
    if let Some(root) = mount_root {
        let _ = root.class_list().remove_1(NO_TRANSITION_CLASS);
    }
}

/// Schedules removal of `.nv-no-transition` via double-`requestAnimationFrame` (`rAF` -> `rAF`):
/// the first callback runs before style recalc & paint of the suppressed frame, so scheduling the
/// removal in the nested `rAF` guarantees the switched frame commits and paints with transitions
/// disabled before `.nv-no-transition` is removed.
///
/// Uses the per-surface `epoch_cell` so independent mounted surfaces never interfere with each
/// other and back-to-back switches or `detach_dom` never clear early or get stuck.
/// Keeps a callback of the browser until it has run.
type CallbackSlot = Rc<Cell<Option<Closure<dyn FnMut()>>>>;

pub(crate) fn schedule_clear(
    mount_root: &web_sys::Element,
    epoch_cell: &Rc<Cell<u64>>,
    epoch: u64,
) {
    let Some(win) = web_sys::window() else {
        let _ = mount_root.class_list().remove_1(NO_TRANSITION_CLASS);
        return;
    };
    let root = mount_root.clone();
    let epoch_ref = Rc::clone(epoch_cell);
    let outer_slot: CallbackSlot = Rc::new(Cell::new(None));
    let outer_drop = Rc::clone(&outer_slot);
    let outer_cb = Closure::once(move || {
        if epoch_ref.get() == epoch {
            if let Some(win2) = web_sys::window() {
                let root2 = root.clone();
                let epoch_ref2 = Rc::clone(&epoch_ref);
                let inner_slot: CallbackSlot = Rc::new(Cell::new(None));
                let inner_drop = Rc::clone(&inner_slot);
                let inner_cb = Closure::once(move || {
                    if epoch_ref2.get() == epoch {
                        let _ = root2.class_list().remove_1(NO_TRANSITION_CLASS);
                    }
                    let _ = inner_drop.take();
                });
                if win2
                    .request_animation_frame(inner_cb.as_ref().unchecked_ref())
                    .is_ok()
                {
                    inner_slot.set(Some(inner_cb));
                } else {
                    let _ = root.class_list().remove_1(NO_TRANSITION_CLASS);
                }
            } else {
                let _ = root.class_list().remove_1(NO_TRANSITION_CLASS);
            }
        }
        let _ = outer_drop.take();
    });
    if win
        .request_animation_frame(outer_cb.as_ref().unchecked_ref())
        .is_err()
    {
        let _ = mount_root.class_list().remove_1(NO_TRANSITION_CLASS);
        return;
    }
    outer_slot.set(Some(outer_cb));
}
