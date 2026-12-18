//! One cache per live DOM shadow. A detached template owns the prototype children, so
//! plugin mutations, custom-element upgrades and form state never leak between mounts.

use std::cell::RefCell;

use nativeview_abi::{MemoryPressureLevel, xxh64};
use nativeview_store::lru::{FastBuildHasher, SlabLru};
use wasm_bindgen::prelude::*;
use web_sys::Element;

use super::shadow::TagKey;

// Charge source bytes, the portable measure of fragment size. The browser owns DOM storage.
const MAX_ENTRIES: usize = 256;
const MAX_BYTES: usize = 256 * 1024;

struct Fragment {
    source: Box<str>,
    prototype: Prototype,
}

type Cache = SlabLru<(TagKey, u64), Fragment, FastBuildHasher>;

pub(super) struct Fragments(RefCell<Cache>);

impl Default for Fragments {
    fn default() -> Self {
        Self(RefCell::new(Cache::with_initial_capacity_and_hasher(
            MAX_ENTRIES,
            MAX_BYTES,
            0,
            FastBuildHasher,
        )))
    }
}

impl Fragments {
    pub(super) fn trim(&self, level: MemoryPressureLevel) {
        self.0
            .borrow_mut()
            .trim_to_bytes(level.trim_target_bytes(MAX_BYTES));
    }

    pub(super) fn write(&self, tag: Option<TagKey>, el: &Element, html: &str) {
        let Some(tag) = tag.filter(|_| !html.is_empty() && html.len() <= MAX_BYTES) else {
            el.set_inner_html(html);
            return;
        };
        let key = (tag, xxh64(html.as_bytes(), 0));
        // Release the borrow before the DOM call, which may run custom-element callbacks.
        let hit = self
            .0
            .borrow_mut()
            .get_mut(&key)
            .filter(|entry| &*entry.source == html)
            .map(|entry| entry.prototype.clone());
        if let Some(prototype) = hit
            && nv_clone_fragment(el, &prototype)
        {
            return;
        }
        if let Some(prototype) = nv_parse_fragment(el, html) {
            self.0.borrow_mut().insert(
                key,
                Fragment {
                    source: html.into(),
                    prototype,
                },
                html.len(),
            );
        }
    }
}

// Parse on an inert shallow copy of the exact element, so the browser supplies the right
// insertion mode and namespace without wrapping or concatenating trusted markup. Use the
// native setter for contexts that depend on ancestors, scripting, a changing encoding
// attribute, a template's separate content tree, custom-element reactions, or a Trusted
// Types conversion policy.
#[wasm_bindgen(inline_js = r#"
function canReuse(el) {
  const doc = el.ownerDocument;
  return doc.contentType === "text/html" && doc.defaultView &&
         !doc.defaultView.trustedTypes?.defaultPolicy;
}
function mount(el, fragment) {
  el.replaceChildren(el.ownerDocument.importNode(fragment, true));
}
export function nv_parse_fragment(el, html) {
  const doc = el.ownerDocument;
  if (!canReuse(el) || el.localName === "annotation-xml" || el.localName === "template" ||
      el.localName === "noscript" || el.localName === "form" ||
      el.localName === "script" || el.localName === "style" ||
      /<(?:form|noscript|script)\b/i.test(html) ||
      // importNode upgrades custom elements before insertion. Keep native
      // reaction timing for autonomous elements and customized built-ins.
      /<[a-z][^\t\n\f\r />]*-|\bis\s*=/i.test(html) ||
      (doc.compatMode === "BackCompat" && /<table\b/i.test(html))) {
    el.innerHTML = html;
    return;
  }
  const fragment = doc.createElement("template").content;
  const context = fragment.ownerDocument.importNode(el, false);
  context.innerHTML = html;
  while (context.firstChild) fragment.appendChild(context.firstChild);
  mount(el, fragment);
  return { fragment, name: context.localName, ns: context.namespaceURI, doc };
}
const policyProbes = new WeakMap();
export function nv_clone_fragment(el, prototype) {
  // A tag hash is a lookup hint. Verify the actual parser context, including
  // fallback elements and documents adopted into another realm.
  const doc = el.ownerDocument;
  if (prototype.doc !== doc || prototype.name !== el.localName ||
      prototype.ns !== el.namespaceURI || !canReuse(el)) return false;
  // A meta CSP can enable Trusted Types even after parsing. There is no
  // isEnforced API. A detached iframe checks the same TrustedHTML sink group
  // without parsing a document. A default policy always sees the real setter.
  if (doc.defaultView.trustedTypes) {
    let policyProbe = policyProbes.get(doc);
    if (!policyProbe) policyProbes.set(doc, policyProbe = doc.createElement("iframe"));
    policyProbe.srcdoc = "";
  }
  mount(el, prototype.fragment);
  return true;
}
"#)]
extern "C" {
    #[derive(Clone)]
    type Prototype;
    fn nv_parse_fragment(el: &Element, html: &str) -> Option<Prototype>;
    fn nv_clone_fragment(el: &Element, prototype: &Prototype) -> bool;
    #[cfg(test)]
    #[wasm_bindgen(catch, js_name = nv_parse_fragment)]
    fn try_parse(el: &Element, html: &str) -> Result<Option<Prototype>, JsValue>;
    #[cfg(test)]
    #[wasm_bindgen(catch, js_name = nv_clone_fragment)]
    fn try_clone(el: &Element, prototype: &Prototype) -> Result<bool, JsValue>;
}

#[cfg(test)]
mod tests {
    use nativeview_store::{NodeId, TableSlot};
    use nativeview_test_support::count_allocs;
    use wasm_bindgen_test::wasm_bindgen_test;

    use super::*;
    use crate::WebStoreRenderer;
    use crate::table_system::shadow::DomShadow;

    nativeview_test_support::install_counting_allocator!();

    const SVG: &str = "http://www.w3.org/2000/svg";
    const MATH: &str = "http://www.w3.org/1998/Math/MathML";
    const ICON: &str = r#"<path fill="currentColor" data-note="a &amp; b" d="M1 1L4 4"></path>"#;

    fn element(ns: Option<&str>, tag: &str) -> Element {
        let doc = web_sys::window().unwrap().document().unwrap();
        match ns {
            Some(_) => doc.create_element_ns(ns, tag),
            None => doc.create_element(tag),
        }
        .unwrap()
    }

    #[wasm_bindgen_test]
    fn clones_match_native_parser_in_each_context() {
        let shadow = DomShadow::new(1);
        for (ns, name, html) in [
            (None, "div", ICON),
            (Some(SVG), "svg", ICON),
            (Some(MATH), "math", ICON),
            (Some(SVG), "foreignObject", ICON),
            (None, "table", "<tr><td>A &amp; B</td></tr>"),
            (None, "div", "<tr><td>A &amp; B</td></tr>"),
            (
                None,
                "select",
                "<option>one</option><option selected>two</option>",
            ),
            (None, "textarea", "&amp; <strong>text</strong>"),
            (None, "div", "a<!--comment--><i>👋</i>b"),
        ] {
            let tag = Some(shadow.tag_key(ns, name));
            let expected = element(ns, name);
            expected.set_inner_html(html);
            let first = element(ns, name);
            shadow.fragments.write(tag, &first, html);
            assert!(
                expected.is_equal_node(Some(&first)),
                "{name}: {}",
                first.outer_html()
            );
            first.set_text_content(Some("edited"));
            let second = element(ns, name);
            shadow.fragments.write(tag, &second, html);
            assert!(
                expected.is_equal_node(Some(&second)),
                "{name}: {}",
                second.outer_html()
            );
            if html == ICON {
                let path = second.first_element_child().unwrap();
                assert_eq!(
                    path.namespace_uri(),
                    expected.first_element_child().unwrap().namespace_uri()
                );
                assert_eq!(path.get_attribute("fill").as_deref(), Some("currentColor"));
                assert_eq!(path.get_attribute("data-note").as_deref(), Some("a & b"));
            }
        }
        assert_eq!(shadow.fragments.0.borrow().len(), 9);
    }

    #[wasm_bindgen_test]
    fn sensitive_contexts_keep_the_native_setter() {
        let shadow = DomShadow::new(3);
        for (ns, name, html) in [
            (None, "template", "<b>inert</b>"),
            (None, "script", "let value = '<b>';"),
            (None, "style", "b::before { content: '<i>' }"),
            (None, "div", "<script>throw 'must stay inert'</script>"),
            (None, "div", "<noscript><b>fallback</b></noscript>"),
            (None, "div", "<form><input></form>"),
            (None, "div", "<x-widget>hello</x-widget>"),
            (None, "div", "<button IS = 'x-submit'>submit</button>"),
            (Some(MATH), "annotation-xml", "<span>note</span>"),
        ] {
            let el = element(ns, name);
            let expected = element(ns, name);
            expected.set_inner_html(html);
            shadow
                .fragments
                .write(Some(shadow.tag_key(ns, name)), &el, html);
            assert_eq!(el.inner_html(), expected.inner_html());
        }
        assert!(shadow.fragments.0.borrow().is_empty());
    }

    #[wasm_bindgen(inline_js = r#"
export function nv_test_frame(quirks) {
  const frame = document.createElement("iframe");
  document.body.append(frame);
  const doc = frame.contentDocument;
  if (quirks) {
    doc.open();
    doc.write("<html><head></head><body></body></html>");
    doc.close();
    if (doc.compatMode !== "BackCompat") throw new Error("expected quirks mode");
  }
  return doc.createElement("div");
}
export function nv_test_custom_parent(el) {
  const view = el.ownerDocument.defaultView;
  view.customElements.define("x-child", class extends view.HTMLElement {
    constructor() {
      super();
      this.events = [["ctor", this.parentNode, this.isConnected]];
    }
    connectedCallback() {
      this.events.push(["connect", this.parentNode, this.isConnected]);
    }
  });
  view.customElements.define("x-btn", class extends view.HTMLButtonElement {
    constructor() {
      super();
      this.events = [["ctor", this.parentNode, this.isConnected]];
    }
    connectedCallback() {
      this.events.push(["connect", this.parentNode, this.isConnected]);
    }
  }, { extends: "button" });
  el.ownerDocument.body.append(el);
}
export function nv_test_upgraded_in_place(el) {
  const child = el.firstElementChild;
  if (!child || !Array.isArray(child.events) || child.events.length !== 2) return false;
  const [[k0, p0, c0], [k1, p1, c1]] = child.events;
  return k0 === "ctor" && p0 === el && c0 === true &&
         k1 === "connect" && p1 === el && c1 === true;
}
export function nv_test_require_trusted_html(el) {
  const doc = el.ownerDocument;
  const meta = doc.createElement("meta");
  meta.httpEquiv = "Content-Security-Policy";
  meta.content = "require-trusted-types-for 'script'";
  doc.head.append(meta);
}
export function nv_test_install_policy(el) {
  const doc = el.ownerDocument;
  doc.defaultView.trustedTypes.createPolicy("default", {createHTML: () => "<i>filtered</i>"});
}
export function nv_test_remove_frame(el) {
  el.ownerDocument.defaultView.frameElement.remove();
}
"#)]
    extern "C" {
        fn nv_test_frame(quirks: bool) -> Element;
        fn nv_test_custom_parent(el: &Element);
        fn nv_test_upgraded_in_place(el: &Element) -> bool;
        fn nv_test_require_trusted_html(el: &Element);
        fn nv_test_install_policy(el: &Element);
        fn nv_test_remove_frame(el: &Element);
    }

    #[wasm_bindgen_test]
    fn custom_elements_upgrade_in_the_target_tree() {
        let shadow = DomShadow::new(1);
        let el = nv_test_frame(false);
        nv_test_custom_parent(&el);
        let tag = Some(shadow.tag_key(None, "div"));
        for html in [
            "<X-Child>text</X-Child>",
            "<button IS = 'x-btn'>submit</button>",
        ] {
            el.set_inner_html(html);
            assert!(nv_test_upgraded_in_place(&el), "native baseline: {html}");
            for _ in 0..2 {
                shadow.fragments.write(tag, &el, html);
                assert!(nv_test_upgraded_in_place(&el), "fragment write: {html}");
            }
        }
        nv_test_remove_frame(&el);
        assert!(shadow.fragments.0.borrow().is_empty());
    }

    #[wasm_bindgen_test]
    fn tables_in_paragraphs_follow_document_quirks_mode() {
        let shadow = DomShadow::new(1);
        let el = nv_test_frame(true);
        let html = "<p>A<table>B<tr><td>D</td></tr></table>";
        el.set_inner_html(html);
        let expected = el.inner_html();
        shadow
            .fragments
            .write(Some(shadow.tag_key(None, "div")), &el, html);
        let result = el.inner_html();
        nv_test_remove_frame(&el);
        assert_eq!(result, expected);
    }

    #[wasm_bindgen_test]
    fn warm_entry_respects_a_new_policy_in_the_target_realm() {
        let shadow = DomShadow::new(1);
        let tag = Some(shadow.tag_key(None, "div"));
        let el = nv_test_frame(false);
        let html = "<b>source</b>";
        shadow.fragments.write(tag, &el, html);
        assert_eq!(el.inner_html(), html);
        assert_eq!(shadow.fragments.0.borrow().len(), 1);
        let key = (tag.unwrap(), xxh64(html.as_bytes(), 0));
        let prototype = shadow
            .fragments
            .0
            .borrow()
            .peek(&key)
            .unwrap()
            .prototype
            .clone();
        nv_test_require_trusted_html(&el);
        assert!(try_clone(&el, &prototype).is_err());
        assert!(try_parse(&el, "<i>cold</i>").is_err());
        nv_test_install_policy(&el);
        shadow.fragments.write(tag, &el, html);
        let result = el.inner_html();
        nv_test_remove_frame(&el);
        assert_eq!(result, "<i>filtered</i>");
    }

    #[wasm_bindgen_test]
    fn collisions_require_both_equal_source_and_exact_context() {
        let shadow = DomShadow::new(1);
        let tag = shadow.tag_key(None, "div");
        let el = element(None, "div");
        shadow.fragments.write(Some(tag), &el, ICON);
        // Force a source collision with another entry under the same key.
        let key = (tag, xxh64(ICON.as_bytes(), 0));
        let other = "<b>other</b>";
        let prototype = nv_parse_fragment(&el, other).unwrap();
        shadow.fragments.0.borrow_mut().insert(
            key,
            Fragment {
                source: other.into(),
                prototype,
            },
            other.len(),
        );
        shadow.fragments.write(Some(tag), &el, ICON);
        assert_eq!(el.first_element_child().unwrap().local_name(), "path");

        // Force an identical tag key for a different namespace, then a different tag.
        let svg = element(Some(SVG), "svg");
        shadow.fragments.write(Some(tag), &svg, ICON);
        assert_eq!(
            svg.first_element_child()
                .unwrap()
                .namespace_uri()
                .as_deref(),
            Some(SVG)
        );
        let textarea = element(None, "textarea");
        shadow.fragments.write(Some(tag), &textarea, ICON);
        assert!(textarea.first_element_child().is_none());
    }

    #[wasm_bindgen_test]
    fn surface_lifetimes_and_pressure_are_independent() {
        let mut a = DomShadow::new(1);
        let b = DomShadow::new(1);
        let el = element(None, "div");
        for shadow in [&a, &b] {
            let tag = Some(shadow.tag_key(None, "div"));
            for c in ["a", "b", "c", "d"] {
                shadow.fragments.write(tag, &el, &c.repeat(MAX_BYTES / 4));
            }
        }
        a.fragments.trim(MemoryPressureLevel::Moderate);
        assert_eq!(a.fragments.0.borrow().len(), 2);
        a.fragments.trim(MemoryPressureLevel::Background);
        assert_eq!(a.fragments.0.borrow().len(), 1);
        a.clear();
        assert!(a.fragments.0.borrow().is_empty());
        assert_eq!(b.fragments.0.borrow().len(), 4);
    }

    #[wasm_bindgen_test]
    fn replay_uses_the_new_namespace_and_never_copies_live_listeners() {
        use nativeview_abi::hash::HashMap;

        let mut renderer = WebStoreRenderer::new();
        let node = NodeId::new(2, 0);
        let tag = renderer.dom_shadow.tag_key(None, "div");
        let el = element(None, "div");
        renderer.dom_shadow.created(node, tag);
        renderer
            .commit_ctx(TableSlot(1), None, false, false, Some(&el))
            .set_inner_html(node, ICON.into());

        let first = el.first_element_child().unwrap();
        let listener = Closure::<dyn FnMut(web_sys::Event)>::new(|event: web_sys::Event| {
            event.prevent_default();
        });
        first
            .add_event_listener_with_callback("click", listener.as_ref().unchecked_ref())
            .unwrap();
        let click = || {
            let event = web_sys::Event::new("click").unwrap();
            event.init_event_with_bubbles_and_cancelable("click", false, true);
            event
        };
        assert!(!first.dispatch_event(&click()).unwrap());
        first.set_attribute("data-edited", "yes").unwrap();
        let mut live = HashMap::default();
        for (ns, name) in [(Some(SVG), "svg"), (None, "div")] {
            let fresh = element(ns, name);
            let key = renderer.dom_shadow.tag_key(ns, name);
            renderer.dom_shadow.retagged(node, key);
            live.insert(node, fresh.clone());
            renderer.replay_retagged_mirrors(&[node], &live, u64::MAX);
            let child = fresh.first_element_child().unwrap();
            assert_eq!(child.namespace_uri(), fresh.namespace_uri());
            assert!(!child.has_attribute("data-edited"));
            assert!(child.dispatch_event(&click()).unwrap());
        }
        first
            .remove_event_listener_with_callback("click", listener.as_ref().unchecked_ref())
            .unwrap();
    }

    #[wasm_bindgen_test]
    fn hit_has_no_rust_allocations_and_same_node_keeps_its_child() {
        let mut renderer = WebStoreRenderer::new();
        let node = NodeId::new(2, 0);
        let svg = element(Some(SVG), "svg");
        renderer
            .dom_shadow
            .created(node, renderer.dom_shadow.tag_key(Some(SVG), "svg"));
        let mut ctx = renderer.commit_ctx(TableSlot(1), None, false, false, Some(&svg));
        ctx.set_inner_html(node, ICON.into());
        let path = svg.first_child().unwrap();
        ctx.set_inner_html(node, ICON.into());
        assert_eq!(svg.first_child().as_ref(), Some(&path));
        ctx.clear_inner_html(node);
        assert!(svg.first_child().is_none());
        assert_eq!(ctx.current_inner_html(node), None);

        // Only measure the setter with its owned input and mirror slot ready.
        let (source, control) = count_allocs(|| ICON.to_owned());
        assert!(control > 0);
        let (_, allocs) = count_allocs(|| ctx.set_inner_html(node, source));
        assert_eq!(allocs, 0);
        assert_ne!(svg.first_child().as_ref(), Some(&path));
        assert_eq!(renderer.plugin_inner_html(node), Some(ICON));
    }

    #[wasm_bindgen_test]
    fn evicts_by_recency_and_bytes_and_skips_oversize() {
        let shadow = DomShadow::new(2);
        let tag = shadow.tag_key(None, "div");
        let el = element(None, "div");
        let write = |s: &str| shadow.fragments.write(Some(tag), &el, s);
        let has = |s: &str| {
            shadow
                .fragments
                .0
                .borrow()
                .peek(&(tag, xxh64(s.as_bytes(), 0)))
                .is_some()
        };
        for i in 0..MAX_ENTRIES {
            write(&i.to_string());
        }
        write("0");
        write("extra");
        assert!(has("0") && !has("1"));
        write(&"x".repeat(MAX_BYTES));
        assert_eq!(shadow.fragments.0.borrow().len(), 1);
        assert!(!has("0"));
        write(&"y".repeat(MAX_BYTES + 1));
        assert_eq!(el.text_content().unwrap().len(), MAX_BYTES + 1);
        assert_eq!(shadow.fragments.0.borrow().live_bytes(), MAX_BYTES);
        shadow.fragments.trim(MemoryPressureLevel::Critical);
        assert!(shadow.fragments.0.borrow().is_empty());
    }
}
