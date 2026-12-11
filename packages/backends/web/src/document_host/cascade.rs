//! The document's single NV cascade on `document.__nvHost` ([`super`]): constructable
//! `adoptedStyleSheets` (one per tier), else `<style data-nv-tier>` elements. Every rule text is
//! inserted at most once per document, keyed by its 16-hex `xxh64` (never the rule text itself),
//! whichever surface or module compiled it.

use js_sys::Array;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use super::wasm::{document_host, DocumentHost};
use crate::css::NV_BASE_RESET_CSS;
use crate::stylesheet::STATE_TIER_COUNT;

/// Base + structural + media + state tiers, in cascade order.
const SHEET_COUNT: usize = 3 + STATE_TIER_COUNT;
const FALLBACK_TIERS: [&str; SHEET_COUNT] = [
    "base", "structural", "media", "state-0", "state-1", "state-2", "state-3", "state-4",
    "state-5", "state-6", "state-7", "state-8",
];

#[wasm_bindgen(inline_js = "
export function nv_adopt_sheets(doc, sheets) {
  try {
    if (!('adoptedStyleSheets' in doc)) return false;
    doc.adoptedStyleSheets = [...Array.from(doc.adoptedStyleSheets), ...sheets];
    return true;
  } catch (_) {
    return false;
  }
}
export function nv_unadopt_sheet(doc, sheet) {
  try {
    const list = Array.from(doc.adoptedStyleSheets);
    if (list.includes(sheet)) doc.adoptedStyleSheets = list.filter((s) => s !== sheet);
  } catch (_) {}
}
export function nv_insert_rule(sheet, cssText) {
  try { sheet.insertRule(cssText, sheet.cssRules.length); } catch (_) {}
}
export function nv_insert_block(sheet, cssText) {
  let rules;
  try {
    const scratch = new CSSStyleSheet();
    scratch.replaceSync(cssText);
    rules = scratch.cssRules;
  } catch (_) {
    return;
  }
  for (const rule of rules) {
    try { sheet.insertRule(rule.cssText, sheet.cssRules.length); } catch (_) {}
  }
}
")]
extern "C" {
    pub(super) fn nv_adopt_sheets(doc: &web_sys::Document, sheets: &Array) -> bool;
    /// Removes `sheet` from `doc.adoptedStyleSheets` by reassignment (works whether the list is
    /// an `ObservableArray` or a frozen array); a no-op when absent or the document rejects it.
    pub(super) fn nv_unadopt_sheet(doc: &web_sys::Document, sheet: &web_sys::CssStyleSheet);
    /// Appends the single compiled rule `css_text` to `sheet` (dropped when the browser rejects
    /// it).
    fn nv_insert_rule(sheet: &web_sys::CssStyleSheet, css_text: &str);
    /// Appends every rule of the top-level block `css_text` (one or more rules, e.g. a module's
    /// `push_at_rule` stylesheet) to `sheet`, split by the browser's own parser through a scratch
    /// sheet. Each rule is inserted on its own, so one the browser rejects (unknown syntax, or an
    /// ordering-restricted rule such as `@import`) drops only itself, as in a `<style>`.
    fn nv_insert_block(sheet: &web_sys::CssStyleSheet, css_text: &str);
}

/// 16 lowercase hex digits of `rule`'s `xxh64`: the cascade's dedup key.
fn rule_key(rule: &str) -> JsValue {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let hash = nativeview_abi::xxh64(rule.as_bytes(), 0);
    let mut buf = [0u8; 16];
    for (i, b) in buf.iter_mut().enumerate() {
        *b = HEX[((hash >> (60 - 4 * i)) & 0xf) as usize];
    }
    JsValue::from_str(std::str::from_utf8(&buf).unwrap_or_default())
}

/// `rules` whose `xxh64` key is not yet in the document's cascade, recording each key.
fn fresh<'a>(seen: &'a js_sys::Set, rules: &'a [String]) -> impl Iterator<Item = &'a String> {
    rules.iter().filter(move |rule| {
        let key = rule_key(rule);
        !seen.has(&key) && {
            seen.add(&key);
            true
        }
    })
}

/// Inserts compiled rules into the document's single NV cascade, mounting it on first use.
/// `blocks` (top-level multi-rule CSS) go into the structural tier ahead of its single compiled
/// rules; every compiled `tiers` entry must be exactly one rule.
pub(crate) fn flush_document_styles(
    doc: &web_sys::Document,
    blocks: &[String],
    tiers: [&[String]; SHEET_COUNT - 1],
) {
    let host = document_host(doc);
    let mut sheets = host.sheets();
    if sheets.is_null() || sheets.is_undefined() {
        sheets = mount_cascade(doc, &host);
        host.set_sheets(&sheets);
    }
    let seen = host.rules();
    let adopted = sheets.dyn_ref::<Array>();
    for (i, rules) in tiers.iter().enumerate() {
        let tier = i + 1;
        let blocks: &[String] = if tier == 1 { blocks } else { &[] };
        match adopted {
            Some(list) => {
                let sheet: web_sys::CssStyleSheet = list.get(tier as u32).unchecked_into();
                for block in fresh(&seen, blocks) {
                    nv_insert_block(&sheet, block);
                }
                for rule in fresh(&seen, rules) {
                    nv_insert_rule(&sheet, rule);
                }
            }
            None => append_fallback_rules(
                doc,
                &host,
                FALLBACK_TIERS[tier],
                fresh(&seen, blocks).chain(fresh(&seen, rules)),
            ),
        }
    }
}

/// Mounts the cascade: an `Array` of [`SHEET_COUNT`] adopted sheets, or `false` for the
/// `<style>` fallback. An SSR/snapshot page already ships `<style data-nv-base>` before
/// `<style data-nv-ssr>`; the adopted base stays empty then, because adopted sheets cascade after
/// every `<style>` and would override equal-specificity SSR structural rules.
fn mount_cascade(doc: &web_sys::Document, host: &DocumentHost) -> JsValue {
    let has = |sel: &str| doc.query_selector(sel).ok().flatten();
    let dom_ssr = has("style[data-nv-ssr]");
    if has("style[data-nv-base]").is_none()
        && let Some(ssr) = dom_ssr.as_ref()
        && let (Some(base), Some(parent)) = (create_style_el(doc, host), ssr.parent_node())
    {
        let _ = base.set_attribute("data-nv-base", "");
        base.set_text_content(Some(NV_BASE_RESET_CSS));
        let _ = parent.insert_before(&base, Some(ssr));
    }
    let fresh_page = has("style[data-nv-base]").is_none() && dom_ssr.is_none();
    let list = Array::new();
    for i in 0..SHEET_COUNT {
        let Ok(sheet) = web_sys::CssStyleSheet::new() else {
            return mount_fallback_base(doc, host);
        };
        if i == 0 && fresh_page {
            let _ = sheet.replace_sync(NV_BASE_RESET_CSS);
        }
        list.push(&sheet);
    }
    if nv_adopt_sheets(doc, &list) {
        list.into()
    } else {
        mount_fallback_base(doc, host)
    }
}

pub(super) fn style_parent(doc: &web_sys::Document) -> Option<web_sys::Element> {
    doc.query_selector("head")
        .ok()
        .flatten()
        .or_else(|| doc.document_element())
}

fn mount_fallback_base(doc: &web_sys::Document, host: &DocumentHost) -> JsValue {
    if doc.query_selector("style[data-nv-base]").ok().flatten().is_none()
        && let Some(head) = style_parent(doc)
        && let Some(el) = create_style_el(doc, host)
    {
        let _ = el.set_attribute("data-nv-base", "");
        let _ = el.set_attribute("data-nv-tier", "base");
        el.set_text_content(Some(NV_BASE_RESET_CSS));
        match doc.query_selector("style[data-nv-ssr]").ok().flatten() {
            Some(ssr) => {
                if let Some(parent) = ssr.parent_node() {
                    let _ = parent.insert_before(&el, Some(&ssr));
                }
            }
            None => {
                let _ = head.append_child(&el);
            }
        }
    }
    JsValue::FALSE
}

/// Creates a runtime `<style>` carrying the SSR page's CSP nonce, read once per document from the
/// server-emitted `<style data-nv-base nonce>` through the `nonce` IDL property (browsers hide
/// the attribute) and cached on the document host.
pub(super) fn create_style_el(doc: &web_sys::Document, host: &DocumentHost) -> Option<web_sys::Element> {
    let el = doc.create_element("style").ok()?;
    let nonce = host.style_nonce().unwrap_or_else(|| {
        let found = doc
            .query_selector("style[data-nv-base][nonce]")
            .ok()
            .flatten()
            // A `style` match is an `HTMLElement`; `dyn_into` would test it against this
            // realm's constructor and miss the documents of other frames.
            .map(|s| s.unchecked_into::<web_sys::HtmlElement>().nonce())
            .unwrap_or_default();
        host.set_style_nonce(&found);
        found
    });
    if !nonce.is_empty() {
        let _ = el.set_attribute("nonce", &nonce);
    }
    Some(el)
}

/// A new `<style>` element carrying the page's CSP `nonce` (from the server-emitted
/// `<style data-nv-base nonce>`, cached per document), for module stylesheets.
pub fn create_style_element(doc: &web_sys::Document) -> Option<web_sys::Element> {
    create_style_el(doc, &document_host(doc))
}

/// Appends `rules` to the tier's `<style>` as one new `Text` node: O(batch), never a rewrite of the
/// element's whole `textContent`. Caches the tier's `<style>` element on `DocumentHost` so later
/// flushes skip `querySelector` and `doc.head` lookups.
fn append_fallback_rules<'a>(
    doc: &web_sys::Document,
    host: &DocumentHost,
    tier: &str,
    rules: impl Iterator<Item = &'a String>,
) {
    let mut batch = String::new();
    for rule in rules {
        batch.push_str(rule);
    }
    if batch.is_empty() {
        return;
    }
    let cache = host.fallback_styles();
    let tier_key = JsValue::from_str(tier);
    let cached = js_sys::Reflect::get(&cache, &tier_key)
        .ok()
        .and_then(|v| v.dyn_into::<web_sys::Element>().ok())
        .filter(|el| el.is_connected());
    let el = match cached {
        Some(existing) => existing,
        None => {
            let selector = format!("style[data-nv-tier=\"{tier}\"]");
            let resolved = match doc.query_selector(&selector).ok().flatten() {
                Some(existing) => existing,
                None => {
                    let (Some(head), Some(created)) =
                        (style_parent(doc), create_style_el(doc, host))
                    else {
                        return;
                    };
                    let _ = created.set_attribute("data-nv-tier", tier);
                    let _ = head.append_child(&created);
                    created
                }
            };
            let _ = js_sys::Reflect::set(&cache, &tier_key, &resolved);
            resolved
        }
    };
    let _ = el.append_child(&doc.create_text_node(&batch));
}

#[cfg(all(test, target_arch = "wasm32"))]
mod tests {
    use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

    use super::*;

    wasm_bindgen_test_configure!(run_in_browser);

    fn structural_rules(doc: &web_sys::Document) -> Vec<String> {
        let sheets: Array = document_host(doc).sheets().unchecked_into();
        let sheet: web_sys::CssStyleSheet = sheets.get(1).unchecked_into();
        let rules = js_sys::Reflect::get(&sheet, &"cssRules".into()).expect("cssRules");
        Array::from(&rules)
            .iter()
            .filter_map(|r| js_sys::Reflect::get(&r, &"cssText".into()).ok()?.as_string())
            .collect()
    }

    #[wasm_bindgen_test]
    fn blocks_insert_rule_by_rule_and_compiled_rules_stay_single() {
        let doc = web_sys::window().unwrap().document().unwrap();
        let none: &[String] = &[];
        let tiers = |structural| {
            [structural, none, none, none, none, none, none, none, none, none, none]
        };
        let first = [".nv-t-first { color: red; }".to_owned()];
        flush_document_styles(&doc, &[], tiers(&first));
        // `@namespace` parses at the top of the scratch sheet but `insertRule` rejects it after
        // style rules; the rules behind it in the block still land.
        let blocks = [
            "@namespace svg url(http://www.w3.org/2000/svg); .nv-t-a { color: red; } \
             @keyframes nv-t-k { to { opacity: 0; } } .nv-t-b { color: blue; }"
                .to_owned(),
        ];
        // A compiled tier entry is exactly one rule: a multi-rule text is rejected whole.
        let compiled = [
            "@layer nv-s { .nv-t-c { color: green; } }".to_owned(),
            ".nv-t-d { color: red; } .nv-t-e { color: blue; }".to_owned(),
        ];
        flush_document_styles(&doc, &blocks, tiers(&compiled));
        // Dedup: the same block flushed again inserts nothing.
        flush_document_styles(&doc, &blocks, tiers(none));
        let rules = structural_rules(&doc);
        let has = |needle: &str| rules.iter().filter(|r| r.contains(needle)).count();
        assert_eq!(has("@namespace"), 0, "{rules:?}");
        for sel in [".nv-t-first", ".nv-t-a", "@keyframes nv-t-k", ".nv-t-b", ".nv-t-c"] {
            assert_eq!(has(sel), 1, "{sel} in {rules:?}");
        }
        assert_eq!(has(".nv-t-d") + has(".nv-t-e"), 0, "{rules:?}");
        assert_eq!(rules.len(), 5, "{rules:?}");
    }
}
