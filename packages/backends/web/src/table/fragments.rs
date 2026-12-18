//! One cache per live DOM shadow. A detached template owns the prototype children, so
//! plugin mutations, custom-element upgrades and form state never leak between mounts.

use std::cell::RefCell;

use nativeview_abi::{MemoryPressureLevel, xxh64};
use nativeview_store::lru::{FastBuildHasher, SlabLru};
use wasm_bindgen::prelude::*;
use web_sys::{DocumentFragment, Element};

use super::shadow::TagKey;

// Charge source bytes, the portable measure of fragment size. The browser owns DOM storage.
const MAX_ENTRIES: usize = 256;
const MAX_BYTES: usize = 256 * 1024;

struct Fragment {
    source: Box<str>,
    prototype: DocumentFragment,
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
        self.0.borrow_mut().trim_to_bytes(level.trim_target_bytes(MAX_BYTES));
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
        if let Some(prototype) = hit {
            nv_clone_fragment(el, &prototype);
        } else if let Some(prototype) = nv_parse_fragment(el, html) {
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
// attribute, a template's separate content tree, or a Trusted Types conversion policy.
#[wasm_bindgen(inline_js = r#"
export function nv_parse_fragment(el, html) {
  if (el.localName === "annotation-xml" || el.localName === "template" ||
      el.localName === "noscript" || el.localName === "form" ||
      /<(?:form|noscript|script)\b/i.test(html) || globalThis.trustedTypes?.defaultPolicy) {
    el.innerHTML = html;
    return;
  }
  const fragment = el.ownerDocument.createElement("template").content;
  const context = fragment.ownerDocument.importNode(el, false);
  context.innerHTML = html;
  while (context.firstChild) fragment.appendChild(context.firstChild);
  nv_clone_fragment(el, fragment);
  return fragment;
}
export function nv_clone_fragment(el, fragment) {
  el.replaceChildren(el.ownerDocument.importNode(fragment, true));
}
"#)]
extern "C" {
    fn nv_parse_fragment(el: &Element, html: &str) -> Option<DocumentFragment>;
    fn nv_clone_fragment(el: &Element, fragment: &DocumentFragment);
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
            (None, "select", "<option>one</option><option selected>two</option>"),
            (None, "div", "a<!--comment--><i>👋</i>b"),
        ] {
            let tag = Some(shadow.tag_key(ns, name));
            let expected = element(ns, name);
            expected.set_inner_html(html);
            let first = element(ns, name);
            shadow.fragments.write(tag, &first, html);
            assert!(expected.is_equal_node(Some(&first)), "{name}: {}", first.outer_html());
            first.set_text_content(Some("edited"));
            let second = element(ns, name);
            shadow.fragments.write(tag, &second, html);
            assert!(expected.is_equal_node(Some(&second)), "{name}: {}", second.outer_html());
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
        assert_eq!(shadow.fragments.0.borrow().len(), 8);
    }

    #[wasm_bindgen_test]
    fn sensitive_contexts_keep_the_native_setter() {
        let shadow = DomShadow::new(3);
        for (ns, name, html) in [
            (None, "template", "<b>inert</b>"),
            (None, "div", "<script>throw 'must stay inert'</script>"),
            (None, "div", "<noscript><b>fallback</b></noscript>"),
            (None, "div", "<form><input></form>"),
            (Some(MATH), "annotation-xml", "<span>note</span>"),
        ] {
            let el = element(ns, name);
            let expected = element(ns, name);
            expected.set_inner_html(html);
            shadow.fragments.write(Some(shadow.tag_key(ns, name)), &el, html);
            assert_eq!(el.inner_html(), expected.inner_html());
        }
        assert!(shadow.fragments.0.borrow().is_empty());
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
