//! Plugin-owned trailing DOM decoration child API on [`super::WebSystemCommitCtx`]
//! (`WebTableCaps::DECORATION`).

use nativeview_store::NodeId;

use super::ctx::WebSystemCommitCtx;
use super::registry::DECORATION_ATTR;
use super::slot_store::NodeSlotDecoration;

impl WebSystemCommitCtx<'_> {
    /// Attaches (or replaces) the current slot's trailing DOM decoration element on `node`.
    /// Sets `data-nv-decoration`, appends `el` as a trailing child of `live_element` if not already
    /// attached there, and registers `el` in Rust so child reconciliation skips it without DOM
    /// attribute read-back (`[INV:web-no-dom-readback]`).
    #[cfg(target_arch = "wasm32")]
    pub fn set_decoration_element(&mut self, node: NodeId, tag: &str, el: web_sys::Element) {
        let _ = el.set_attribute(DECORATION_ATTR, "");
        if let Some(parent) = self.live_element
            && el.parent_element().as_ref() != Some(parent)
        {
            let _ = parent.append_child(&el);
        }
        let d = self.slot_data.entry_mut(node);
        if let Some(entry) = d.decorations.iter_mut().find(|e| e.slot == self.current_slot) {
            if let Some(old) = entry.element.as_ref()
                && old != &el
            {
                old.remove();
            }
            entry.tag.clear();
            entry.tag.push_str(tag);
            entry.element = Some(el);
        } else {
            d.decorations.push(NodeSlotDecoration {
                slot: self.current_slot,
                tag: tag.to_owned(),
                element: Some(el),
            });
        }
    }

    /// Attaches a decorative `aria-hidden="true"` trailing child with inline `css` (`[INV:web-plugin-dom-ownership]`).
    #[cfg(target_arch = "wasm32")]
    pub fn set_styled_decoration_element(&mut self, node: NodeId, tag: &str, el: web_sys::Element, css: &str) {
        let _ = el.set_attribute("aria-hidden", "true");
        crate::events::wasm_helpers::set_style_text(&el, css);
        self.set_decoration_element(node, tag, el);
    }

    /// Headless/native mirror of `set_decoration_element` recording `tag` for the current
    /// plugin slot on `node` (used by native unit tests simulating live DOM commits).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn set_decoration_mirror(&mut self, node: NodeId, tag: &str) {
        let _ = DECORATION_ATTR;
        let d = self.slot_data.entry_mut(node);
        if let Some(entry) = d.decorations.iter_mut().find(|e| e.slot == self.current_slot) {
            entry.tag.clear();
            entry.tag.push_str(tag);
        } else {
            d.decorations.push(NodeSlotDecoration {
                slot: self.current_slot,
                tag: tag.to_owned(),
            });
        }
    }

    /// Returns the current slot's attached decoration element on `node`, if any.
    #[cfg(target_arch = "wasm32")]
    #[inline]
    pub fn current_decoration_element(&self, node: NodeId) -> Option<web_sys::Element> {
        self.slot_data.decoration_element(node, self.current_slot).cloned()
    }

    /// Returns the current slot's attached decoration tag mirror on `node`, if any.
    #[inline]
    pub fn current_decoration_tag(&self, node: NodeId) -> Option<&str> {
        self.slot_data.decoration_tag(node, self.current_slot)
    }

    /// Detaches and returns the current slot's decoration element from `node` (for element pooling).
    #[cfg(target_arch = "wasm32")]
    pub fn take_decoration_element(&mut self, node: NodeId) -> Option<web_sys::Element> {
        let d = self.slot_data.get_mut(node)?;
        let pos = d.decorations.iter().position(|e| e.slot == self.current_slot)?;
        let removed = d.decorations.swap_remove(pos);
        if let Some(el) = removed.element {
            el.remove();
            return Some(el);
        }
        None
    }

    /// Detaches and removes the current slot's decoration from `node`, returning `true` if one existed.
    pub fn clear_decoration(&mut self, node: NodeId) -> bool {
        let Some(d) = self.slot_data.get_mut(node) else {
            return false;
        };
        let Some(pos) = d.decorations.iter().position(|e| e.slot == self.current_slot) else {
            return false;
        };
        let removed = d.decorations.swap_remove(pos);
        #[cfg(target_arch = "wasm32")]
        if let Some(el) = removed.element {
            el.remove();
        }
        let _ = removed;
        true
    }
}
