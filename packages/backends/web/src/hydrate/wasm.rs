//! `wasm32` Declarative Shadow DOM atomic stream-host promotion, SSR stylesheet hash seeding,
//! `WebBackend::hydrate_into`, and live-DOM positional pairing (`crate::hydrate::pair_ssr_dom`).

use nativeview_abi::NodeId;
use nativeview_store::NodeStore;
use wasm_bindgen::JsCast;

use crate::hydrate::{
    collapse_ascii_whitespace, pair_ssr_dom, listbox_display_size_is_one, HydratedControlState,
    HydrationPass, HydrationReport, SsrDomTree,
};
use crate::WebBackend;

#[wasm_bindgen::prelude::wasm_bindgen(inline_js = "
export function nv_promote_dsd_stream_host(container, canMove) {
  const host = container && container.querySelector('[data-nv-dsd-host]');
  if (!host) return false;
  const doc = container.ownerDocument || document;
  // Browsers without Declarative Shadow DOM keep `<template shadowrootmode>` as an inert template.
  const tmpl = host.shadowRoot ? null : host.querySelector(':scope > template[shadowrootmode]');
  const shadow = host.shadowRoot || (tmpl && tmpl.content);
  // An element is parser-complete once the parser moved past it (or the document finished).
  const isComplete = (el) => doc.readyState !== 'loading' || el.nextSibling !== null;
  // A chunk `<style>` is always followed by its `<div slot>`, so only a next sibling proves its
  // CSS is whole: a stream truncated mid-`<style>` must never hoist (or seed) partial rules.
  const isChunkStyleComplete = (el) => el.nextSibling !== null;

  let active = doc.activeElement;
  while (active && active.shadowRoot && active.shadowRoot.activeElement) {
    active = active.shadowRoot.activeElement;
  }
  let selStart = null, selEnd = null, selDir = null;
  try {
    if (active && typeof active.selectionStart === 'number') {
      selStart = active.selectionStart;
      selEnd = active.selectionEnd;
      selDir = active.selectionDirection || 'none';
    }
  } catch (_) {}

  const scrolls = [];
  const collectScrolls = (root) => {
    if (!root || !root.querySelectorAll) return;
    const list = root.querySelectorAll('.nv-s');
    for (let i = 0; i < list.length; i++) {
      const el = list[i];
      if (el.scrollTop || el.scrollLeft) scrolls.push([el, el.scrollTop, el.scrollLeft]);
    }
  };
  collectScrolls(shadow);
  collectScrolls(host);

  const head = doc.head || doc.documentElement;
  if (head) {
    const chunkStyles = host.querySelectorAll(':scope > style[data-nv-ssr-chunk]');
    for (let i = 0; i < chunkStyles.length; i++) {
      if (isChunkStyleComplete(chunkStyles[i])) head.appendChild(chunkStyles[i]);
    }
  }

  const moveNode = (parent, node, refNode) => {
    if (canMove) {
      try { parent.moveBefore(node, refNode || null); return; } catch (_) {}
    }
    if (refNode) parent.insertBefore(node, refNode);
    else parent.appendChild(node);
  };

  if (shadow) {
    const slots = Array.from(shadow.querySelectorAll('slot[name^=\"nv-slot-\"]'));
    for (let i = 0; i < slots.length; i++) {
      const slot = slots[i];
      const parent = slot.parentNode;
      if (!parent) continue;
      const slotId = (slot.getAttribute('name') || '').slice('nv-slot-'.length);
      // Only a chunk directly followed by its `data-nv-slot-ack` may win (never a closed-but-
      // unacked or truncated `<div>`); an unacked chunk stays in the hidden host for the drain.
      let winner = null;
      for (let c = host.firstElementChild; c; c = c.nextElementSibling) {
        const ack = c.nextElementSibling;
        if (c.getAttribute('data-nv-slot') === slotId && ack
            && ack.getAttribute('data-nv-slot-ack') === slotId) winner = c;
      }
      if (winner) {
        while (winner.firstChild) moveNode(parent, winner.firstChild, slot);
        const done = [];
        for (let c = host.firstElementChild; c; c = c.nextElementSibling) {
          if ((c.getAttribute('data-nv-slot-ack') === slotId
              || c.getAttribute('data-nv-slot') === slotId) && isComplete(c)) done.push(c);
          // The adopted markup's slot-bound query payload is now safe to ingest.
          if (c.getAttribute('data-nv-slot-for') === slotId) c.removeAttribute('data-nv-slot-for');
        }
        for (let j = 0; j < done.length; j++) done[j].remove();
      } else {
        while (slot.firstChild) moveNode(parent, slot.firstChild, slot);
      }
      slot.remove();
    }

    const rootEl = shadow.querySelector('[data-nv-id=\"1\"]');
    if (rootEl && rootEl.parentNode === shadow) {
      moveNode(container, rootEl, host);
    } else {
      const kids = Array.from(shadow.children);
      for (let i = 0; i < kids.length; i++) {
        const k = kids[i];
        const t = k.tagName;
        if (t === 'STYLE' || t === 'SCRIPT' || t === 'TEMPLATE') continue;
        moveNode(container, k, host);
      }
    }
    if (tmpl) tmpl.remove();
  }

  // Keep the (hidden) host while the stream is open or it still holds unconsumed payloads,
  // unhoisted chunk styles, or unfinished elements for the mid-stream drain.
  let pending = !host.querySelector(':scope > template[data-nv-stream-end]');
  for (let c = host.firstElementChild; c && !pending; c = c.nextElementSibling) {
    pending = !isComplete(c)
      || c.matches('script[type=\"application/x-nv-query\"],style[data-nv-ssr-chunk],[data-nv-slot]');
  }
  if (pending) host.setAttribute('hidden', '');
  else host.remove();

  for (let i = 0; i < scrolls.length; i++) {
    const [el, top, left] = scrolls[i];
    if (el.isConnected) { el.scrollTop = top; el.scrollLeft = left; }
  }
  if (active && active.isConnected && doc.activeElement !== active && typeof active.focus === 'function') {
    try { active.focus({ preventScroll: true }); } catch (_) { try { active.focus(); } catch (_) {} }
    if (selStart !== null && typeof active.setSelectionRange === 'function') {
      try { active.setSelectionRange(selStart, selEnd, selDir); } catch (_) {}
    }
  }
  return true;
}
")]
extern "C" {
    fn nv_promote_dsd_stream_host(container: &web_sys::Element, can_move: bool) -> bool;
}

/// Whether an SSR `<style>`'s rules are whole. A `data-nv-ssr-chunk` style still inside the
/// `[data-nv-dsd-host]` is whole only once its `<div slot>` follows it (the server always emits
/// the chunk `<style>` strictly before the slot markup); a truncated one is never seeded, so the
/// client re-inserts those rules itself.
fn is_ssr_style_complete(el: &web_sys::Element) -> bool {
    !el.has_attribute("data-nv-ssr-chunk")
        || el.next_sibling().is_some()
        || !el
            .parent_element()
            .is_some_and(|p| p.has_attribute("data-nv-dsd-host"))
}

fn seed_all_ssr_styles(
    container: &web_sys::Element,
    stylesheet: &mut dyn crate::wasm::hooks::StyleSheetHook,
) -> usize {
    const SEL: &str = "style[data-nv-ssr],style[data-nv-ssr-chunk],link[data-nv-ssr]";
    let before = stylesheet.rule_count();
    let mut seed_list = |list: web_sys::NodeList| {
        for i in 0..list.length() {
            if let Some(el) = list
                .item(i)
                .and_then(|n| n.dyn_into::<web_sys::Element>().ok())
                && is_ssr_style_complete(&el)
                && let Some(hashes) = el.get_attribute("data-nv-hashes")
            {
                stylesheet.seed_ssr_hashes_csv(&hashes);
            }
        }
    };
    if let Some(Ok(list)) = web_sys::window()
        .and_then(|w| w.document())
        .map(|d| d.query_selector_all(SEL))
    {
        seed_list(list);
    }
    if let Ok(list) = container.query_selector_all(SEL) {
        seed_list(list);
    }
    if let Some(Ok(list)) = container
        .query_selector("[data-nv-dsd-host]")
        .ok()
        .flatten()
        .and_then(|host| host.shadow_root())
        .map(|shadow| shadow.query_selector_all(SEL))
    {
        seed_list(list);
    }
    stylesheet.rule_count().saturating_sub(before)
}

#[inline]
fn is_ignored_dom_element(el: &web_sys::Element) -> bool {
    let tag = el.tag_name();
    tag.eq_ignore_ascii_case("style")
        || tag.eq_ignore_ascii_case("script")
        || tag.eq_ignore_ascii_case("template")
        || el.has_attribute("data-nv-dsd-host")
        || el.has_attribute(crate::table_system::DECORATION_ATTR)
        || el.has_attribute(crate::css::box_shape::SHAPE_CHROME_ATTR)
}

/// Removes vector border overlays a DOM snapshot of a running app carried over: the live
/// `BoxShapeOverlayManager` creates its own, so an adopted one would paint twice.
fn strip_shape_chrome(el: &web_sys::Element) {
    let mut cur = el.first_element_child();
    while let Some(child) = cur {
        cur = child.next_element_sibling();
        if child.has_attribute(crate::css::box_shape::SHAPE_CHROME_ATTR) {
            child.remove();
        }
    }
}

fn parse_ssr_id(el: &web_sys::Element) -> Option<NodeId> {
    crate::key_events::parse_dom_node_id(&el.get_attribute("data-nv-id")?)
}

/// The promoted SSR root element: `container` itself or its UI child carrying the root
/// `data-nv-id`, else its first UI child carrying any `data-nv-id`.
fn find_hydrate_root(container: &web_sys::Element) -> Option<web_sys::Element> {
    // Mounts whose container IS the SSR root (`<div id="app" data-nv-id="1">`).
    if parse_ssr_id(container) == Some(NodeId::ROOT) {
        return Some(container.clone());
    }
    let mut first_ui: Option<web_sys::Element> = None;
    let mut cur = container.first_element_child();
    while let Some(el) = cur {
        if !is_ignored_dom_element(&el) && let Some(id) = parse_ssr_id(&el) {
            if id == NodeId::ROOT {
                return Some(el);
            }
            first_ui.get_or_insert(el.clone());
        }
        cur = el.next_element_sibling();
    }
    first_ui
}

/// Server-rendered `<select>` value from its markup alone (HTML selectedness algorithm, zero `Vec`
/// allocations and at most one JS string read on the single winning `<option>`).
fn listbox_markup_value(select: &web_sys::Element) -> String {
    let multiple = select.has_attribute("multiple");
    let display_size_one = listbox_display_size_is_one(select.get_attribute("size").as_deref());
    let mut winner: Option<web_sys::Element> = None;
    let mut winner_selected = false;

    let mut visit = |opt: &web_sys::Element, group_disabled: bool| -> bool {
        if opt.has_attribute("selected") {
            winner = Some(opt.clone());
            winner_selected = true;
            return multiple;
        }
        if !multiple
            && !winner_selected
            && winner.is_none()
            && display_size_one
            && !(group_disabled || opt.has_attribute("disabled"))
        {
            winner = Some(opt.clone());
        }
        false
    };

    let mut cur = select.first_element_child();
    'walk: while let Some(child) = cur {
        let tag = child.tag_name();
        if tag.eq_ignore_ascii_case("option") {
            if visit(&child, false) {
                break 'walk;
            }
        } else if tag.eq_ignore_ascii_case("optgroup") {
            let group_disabled = child.has_attribute("disabled");
            let mut opt = child.first_element_child();
            while let Some(o) = opt {
                if o.tag_name().eq_ignore_ascii_case("option") && visit(&o, group_disabled) {
                    break 'walk;
                }
                opt = o.next_element_sibling();
            }
        }
        cur = child.next_element_sibling();
    }

    let Some(opt) = winner else {
        return String::new();
    };
    if let Some(value) = opt.get_attribute("value") {
        return value;
    }
    // `option.text`: descendant text without `<script>`, read at most once for the winning option.
    match opt.dyn_ref::<web_sys::HtmlOptionElement>() {
        Some(o) => collapse_ascii_whitespace(&o.text()),
        None => String::new(),
    }
}

/// Consume the one-shot marker and split the owned prefix from any tokens the
/// component appended before adoption. Never read classes during live updates.
fn take_server_classes(el: &web_sys::Element) -> Option<(String, usize)> {
    let hex = el.get_attribute(crate::html::CUSTOM_CLASS_HASH_ATTR)?;
    let _ = el.remove_attribute(crate::html::CUSTOM_CLASS_HASH_ATTR);
    let hash = u64::from_str_radix(&hex, 16).ok()?;
    let classes = el.get_attribute("class")?;
    let owned = super::server_class_prefix(&classes, hash)?.len();
    Some((classes, owned))
}

/// Detaches a stale SSR root that is the mount container itself: keeps `#app` connected and its
/// `id`, drops its server content (text and UI children, keeping styles/scripts/templates/DSD
/// hosts), SSR identity, and SSR `class`/`style` so the client root rebuilds inside it.
fn demote_mount_root(mount: &web_sys::Element) {
    let mut cur = mount.first_child();
    while let Some(node) = cur {
        cur = node.next_sibling();
        let keep = node
            .dyn_ref::<web_sys::Element>()
            .is_some_and(is_ignored_dom_element);
        if !keep {
            let _ = mount.remove_child(&node);
        }
    }
    if let Some((classes, owned)) = take_server_classes(mount)
        && let extra = classes[owned..].trim_ascii_start()
        && !extra.is_empty()
    {
        let _ = mount.set_attribute("class", extra);
    } else {
        let _ = mount.remove_attribute("class");
    }
    for attr in ["data-nv-id", "data-nv-ssr-hash", crate::table_system::INNER_HTML_HASH_ATTR, "style"] {
        let _ = mount.remove_attribute(attr);
    }
}

/// Live browser DOM view for positional pairing.
struct LiveDom;

const XHTML: &str = "http://www.w3.org/1999/xhtml";

impl SsrDomTree for LiveDom {
    type El = web_sys::Element;

    fn tag(&self, el: &web_sys::Element) -> String {
        el.local_name()
    }

    fn matches_tag(&self, el: &web_sys::Element, expected: &str, ns: Option<&str>) -> bool {
        let ns = ns.unwrap_or(XHTML);
        el.namespace_uri().as_deref() == Some(ns) && if ns == XHTML {
            el.local_name().eq_ignore_ascii_case(expected)
        } else {
            el.tag_name() == expected
        }
    }

    fn ssr_id(&self, el: &web_sys::Element) -> Option<NodeId> {
        parse_ssr_id(el)
    }

    fn ui_children(&self, el: &web_sys::Element) -> Option<Vec<web_sys::Element>> {
        if el.has_attribute(crate::table_system::INNER_HTML_HASH_ATTR) {
            return None;
        }
        let mut out = Vec::new();
        let mut cur = el.first_element_child();
        while let Some(child) = cur {
            if !is_ignored_dom_element(&child) {
                out.push(child.clone());
            }
            cur = child.next_element_sibling();
        }
        Some(out)
    }

    fn control_state(&self, el: &web_sys::Element, tag: &str) -> HydratedControlState {
        let base = match tag {
            "textarea" => el.text_content().unwrap_or_default(),
            "select" => listbox_markup_value(el),
            _ => el.get_attribute("value").unwrap_or_default(),
        };
        let local = crate::read_dom_control_value(el).unwrap_or_else(|| base.clone());
        HydratedControlState { base, local }
    }
}

impl WebBackend {
    /// Zero-flicker browser DOM hydration: seeds `StyleSheetCache` from every `data-nv-ssr` and
    /// `data-nv-ssr-chunk` stylesheet, atomically promotes any ephemeral `[data-nv-dsd-host]`
    /// shadow root into `container`, stages the SSR root for positional pairing on the first
    /// `commit()`, attaches the root event delegator, and drains the mount's pre-hydration replay
    /// queue (`document.__nvHost.replay[container.id]`).
    pub fn hydrate_into(container: web_sys::Element) -> Self {
        let mut backend = Self::attach_into(container.clone(), false);
        let seeded = if let Some(sheet) = crate::wasm::hooks::ensure_stylesheet(
            &mut backend.stylesheet,
            backend.id_scope.as_deref(),
            backend.class_naming,
            backend.naming_explicit,
        ) {
            seed_all_ssr_styles(&container, sheet)
        } else {
            0
        };
        let _ = nv_promote_dsd_stream_host(&container, crate::web_caps().has(crate::WebCap::MoveBefore));
        let root = find_hydrate_root(&container);
        let root_hash = root.as_ref().and_then(|r| r.get_attribute("data-nv-ssr-hash"));
        backend.hydration_report = HydrationReport::begin(seeded, root_hash.as_deref());
        backend.hydrate_root = root;
        backend
            .pre_hydration_events
            .extend(crate::event_replay::drain_browser_pre_hydration_events(&container));
        backend
    }

    /// Pairs the staged SSR root against `store` (first hydrated commit only): adopts matching
    /// elements under client `NodeId`s, discards stale SSR elements, and defers adopted control
    /// `.value` writes until 3-way reconciliation.
    pub(crate) fn pair_pending_hydration(&mut self, store: &NodeStore) -> Option<HydrationPass> {
        let root = self.hydrate_root.take()?;
        let pairing = pair_ssr_dom(
            &LiveDom,
            root,
            store,
            self.renderer.registry(),
            self.id_scope.as_deref(),
            &mut self.hydration_report,
        );
        for el in pairing.stale {
            if self.mount_root.as_ref() == Some(&el) {
                demote_mount_root(&el);
            } else {
                el.remove();
            }
        }
        for el in pairing.released {
            el.set_inner_html("");
            let _ = el.remove_attribute(crate::table_system::INNER_HTML_HASH_ATTR);
        }
        for (node, el) in pairing.adopted {
            if parse_ssr_id(&el) != Some(node) {
                let _ = el.set_attribute("data-nv-id", &node.raw().to_string());
            }
            // Adoption reads the SSR element once; the live sync never reads it back.
            let ssr_inner = el
                .get_attribute(crate::table_system::INNER_HTML_HASH_ATTR)
                .map(|hex| crate::table_system::parse_ssr_inner_hash(&hex));
            let ns = el.namespace_uri().filter(|ns| ns != XHTML);
            let tag = el.tag_name();
            let key = self.renderer.dom_shadow.tag_key(ns.as_deref(), &tag);
            self.renderer.dom_shadow.adopted_seeded(node, key, ssr_inner);
            let custom_class_seeded = tag.contains('-')
                && if let Some((mut classes, owned)) = take_server_classes(&el) {
                    classes.truncate(owned);
                    self.renderer.dom_shadow.class(node, &classes);
                    self.renderer.dom_shadow.set_class_text(node, classes);
                    true
                } else {
                    false
                };
            let dom_attrs = el.attributes();
            for i in 0..dom_attrs.length() {
                if let Some(attr) = dom_attrs.item(i) {
                    self.renderer.dom_shadow.seed_adopted_attr(
                        node,
                        &attr.name(),
                        &attr.value(),
                        custom_class_seeded,
                    );
                }
            }
            strip_shape_chrome(&el);
            self.sync_fading_edge_node(store, node, &el);
            self.live_elements.insert(node, el);
            if nativeview_tables::usage::maintain_scroll_used()
                && store
                    .try_row::<nativeview_tables::tables::Scroll>(node)
                    .is_some_and(|s| s.maintain_visible_content_position())
                && let Some(hook) =
                    crate::wasm::hooks::ensure_maintain_scroll(&mut self.maintain_scroll)
            {
                hook.track_node(node);
            }
        }
        self.renderer
            .deferred_controls
            .extend(pairing.pass.controls.iter().map(|(n, _)| *n));
        Some(pairing.pass)
    }

    pub(crate) fn write_hydrated_control(&mut self, node: NodeId, value: &str) {
        self.renderer.deferred_controls.remove(&node);
        if let Some(el) = self.live_elements.get(&node) {
            crate::write_dom_control_value(el, value);
        }
    }
}
