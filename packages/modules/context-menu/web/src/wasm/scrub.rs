//! `wasm32` [`ScrubSurface`] of an open `nv.context_menu`: the contact that opened it drags over
//! menu rows, highlighted by focusing them (the menu's own highlight), and interactive accessory
//! controls. The gesture itself is [`nativeview_backend_web::menu_scrub`].

use std::rc::Rc;

use nativeview_backend_web::menu_scrub::{Contact, ScrubHit, ScrubSurface, begin_scrub, closest_control, element_at};
use nativeview_backend_web::owned_child_index;
use wasm_bindgen::JsCast;

use crate::wasm::triggers::focus_in_place;
use crate::wasm::{ActivePopover, with_active_popover};

const ROW_SELECTOR: &str = ".nv-cm-item:not([disabled]):not([aria-disabled='true']),.nv-cm-back";

struct Popover {
    root: web_sys::Element,
}

/// Starts scrubbing the just opened popover of `root` with the `contact` that opened it.
pub(crate) fn begin(root: &web_sys::Element, contact: Contact) {
    // Receives focus when no row is highlighted, keeping arrow keys and Escape on the menu.
    with_active_popover(|active| {
        active.element.set_tab_index(-1);
        Some(())
    });
    begin_scrub(contact, Rc::new(Popover { root: root.clone() }));
}

impl ScrubSurface for Popover {
    fn root(&self) -> &web_sys::Element {
        &self.root
    }

    fn hit_test(&self, at: [f32; 2]) -> Option<ScrubHit> {
        let el = element_at(&self.root, at)?;
        with_active_popover(|active| hit_test(active, &el))
    }

    fn sampled(&self, _contact: Contact, target: Option<&ScrubHit>, changed: bool) {
        if !changed {
            return;
        }
        let row = target.filter(|t| t.row.is_some()).map(|t| t.el.clone());
        if let Some(el) = row.or_else(|| with_active_popover(|active| Some(active.element.clone()))) {
            focus_in_place(&el);
        }
    }
}

fn hit_test(active: &ActivePopover, el: &web_sys::Element) -> Option<ScrubHit> {
    let panels = [Some(&active.element), active.cascade.panel()];
    for (panel, cascade) in panels.into_iter().zip([false, true]) {
        let Some(panel) = panel.filter(|p| p.contains(Some(el))) else { continue };
        let row = el.closest(ROW_SELECTOR).ok().flatten()?.dyn_into::<web_sys::HtmlElement>().ok()?;
        let child = owned_child_index(panel, &row)?;
        let child_el = panel.children().item(child as u32)?;
        // A cell of a palette row is its own target.
        let cell = (!child_el.is_same_node(Some(&row))).then(|| owned_child_index(&child_el, &row)).flatten();
        return Some(ScrubHit { el: row, row: Some(row_key(cascade, child, cell)) });
    }
    let (_, slot) = active.hoisted_accessories.iter().find(|(i, slot)| {
        active.accessories_snapshot.get(*i).is_some_and(|a| a.interactive) && slot.slot_el.contains(Some(el))
    })?;
    let control = closest_control(el).filter(|c| slot.slot_el.contains(Some(c)))?;
    Some(ScrubHit { el: control, row: None })
}

/// Identifies a row by its position in its panel: a live menu update replaces its element.
fn row_key(cascade: bool, child: usize, cell: Option<usize>) -> u64 {
    u64::from(cascade) | (cell.map_or(0, |c| c as u64 + 1) << 1) | ((child as u64) << 32)
}
