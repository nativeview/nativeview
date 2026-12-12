//! Live headless-Chrome browser tests verifying real `<nv-status-card>` Custom Element upgrade,
//! Shadow DOM attribute reflection, unsafe attribute stripping, live attribute removal and core
//! handoff, and ADR-019 custom-element `classList` token preservation across core style updates.

#![cfg(all(target_arch = "wasm32", feature = "web"))]

use nativeview_web_element_showcase::web::start_web_element_showcase;
use nativeview_web_element_showcase::{
    CORE_FALLBACK_ARIA_LABEL, ELEMENT_OWNED_ARIA_LABEL, STATUS_CARD_TEST_ID,
};
use wasm_bindgen::JsCast;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

fn register_nv_status_card_element() {
    let define_script = r#"
        if (!customElements.get("nv-status-card")) {
            class NvStatusCard extends HTMLElement {
                static get observedAttributes() {
                    return ["tone", "label", "count", "data-state"];
                }
                constructor() {
                    super();
                    this.attachShadow({ mode: "open" });
                }
                connectedCallback() {
                    this.classList.add("hydrated");
                    this._render();
                }
                attributeChangedCallback(name, previous, next) {
                    if (previous === next) this.setAttribute("data-replayed", name);
                    this._render();
                }
                _render() {
                    const tone = this.getAttribute("tone") || "";
                    const label = this.getAttribute("label") || "";
                    const count = this.getAttribute("count") || "";
                    const state = this.getAttribute("data-state") || "none";
                    this.shadowRoot.textContent =
                        `tone=${tone}|label=${label}|count=${count}|state=${state}`;
                }
            }
            customElements.define("nv-status-card", NvStatusCard);
        }
    "#;
    let func = js_sys::Function::new_no_args(define_script);
    func.call0(&wasm_bindgen::JsValue::NULL)
        .expect("register nv-status-card custom element");
}

fn click_by_testid(doc: &web_sys::Document, test_id: &str) {
    let btn = doc
        .query_selector(&format!("[data-testid='{test_id}']"))
        .expect("query selector")
        .expect("button element present")
        .dyn_into::<web_sys::HtmlElement>()
        .expect("button is HtmlElement");
    btn.click();
}

#[wasm_bindgen_test]
fn web_element_custom_tag_sanitization_handoff_and_hydrated_class_preservation() {
    register_nv_status_card_element();

    let window = web_sys::window().expect("window");
    let doc = window.document().expect("document");
    let body = doc.body().expect("body");
    let sheet = doc.create_element("style").expect("style");
    sheet.set_text_content(Some(include_str!("../web/status-card.css")));
    body.append_child(&sheet)
        .expect("install the showcase stylesheet");
    let mount = doc.create_element("div").expect("create mount div");
    mount.set_id("web-element-browser-test");
    body.append_child(&mount).expect("append mount div");

    let handle =
        start_web_element_showcase("web-element-browser-test").expect("mount showcase surface");
    handle.flush();

    let card = doc
        .query_selector(&format!(
            "nv-status-card[data-testid='{STATUS_CARD_TEST_ID}']"
        ))
        .expect("query custom element")
        .expect("nv-status-card element mounted");

    let computed = |property| {
        window
            .get_computed_style(&card)
            .expect("computed style")
            .expect("mounted card")
            .get_property_value(property)
            .expect("CSS property")
    };
    assert_eq!(computed("--accent").trim(), "#38bdf8");
    assert_eq!(computed("padding-top"), "12px");

    // 1. Custom element upgraded with Shadow DOM and component-added `hydrated` class token.
    assert!(
        card.tag_name().eq_ignore_ascii_case("nv-status-card"),
        "expected nv-status-card tag, got {}",
        card.tag_name()
    );
    let shadow = card
        .shadow_root()
        .expect("nv-status-card must have an open ShadowRoot");
    assert!(
        card.class_list().contains("hydrated"),
        "connectedCallback must add 'hydrated' to classList; class={:?}",
        card.get_attribute("class")
    );
    assert_eq!(card.get_attribute("tone").as_deref(), Some("info"));
    let classes = card.class_list();
    assert!(
        classes.contains("nv") && classes.contains("status-card") && classes.contains("is-idle")
    );
    assert_eq!(
        card.get_attribute("label").as_deref(),
        Some("Build queue idle")
    );
    assert_eq!(card.get_attribute("count").as_deref(), Some("0"));
    assert_eq!(card.get_attribute("data-state").as_deref(), Some("active"));
    assert_eq!(
        card.get_attribute("aria-label").as_deref(),
        Some(ELEMENT_OWNED_ARIA_LABEL)
    );
    assert_eq!(
        shadow.text_content().as_deref(),
        Some("tone=info|label=Build queue idle|count=0|state=active")
    );

    // 2. Unsafe `onclick` attribute supplied in WebElementAttrs is stripped by WebElementWebSystem.
    assert!(
        !card.has_attribute("onclick") && card.get_attribute("onclick").is_none(),
        "unsafe onclick attribute must never reach the DOM"
    );

    // 3. Clicking controls updates tone/count in real time and reflects into Shadow DOM.
    click_by_testid(&doc, "btn-cycle-tone");
    handle.flush();
    assert_eq!(card.get_attribute("tone").as_deref(), Some("success"));
    assert_eq!(computed("--accent").trim(), "#22c55e");
    assert!(!classes.contains("is-idle") && classes.contains("is-ready"));
    assert!(classes.contains("status-card") && classes.contains("hydrated"));
    assert_eq!(
        card.get_attribute("label").as_deref(),
        Some("All checks passed")
    );

    click_by_testid(&doc, "btn-increment-count");
    handle.flush();
    click_by_testid(&doc, "btn-increment-count");
    handle.flush();
    assert_eq!(card.get_attribute("count").as_deref(), Some("2"));
    assert_eq!(
        card.get_attribute("data-replayed"),
        None,
        "unchanged attributes must not fire callbacks"
    );
    assert_eq!(
        shadow.text_content().as_deref(),
        Some("tone=success|label=All checks passed|count=2|state=active")
    );

    // 4. Toggling core style changes the core class tokens while preserving `hydrated` (ADR-019).
    let class_before = card.get_attribute("class").unwrap_or_default();
    click_by_testid(&doc, "btn-toggle-style");
    handle.flush();
    let class_after = card.get_attribute("class").unwrap_or_default();
    assert!(classes.contains("status-card") && classes.contains("is-ready"));
    assert_ne!(
        class_before, class_after,
        "core style toggle must update core class tokens on <nv-status-card>"
    );
    assert!(
        card.class_list().contains("hydrated"),
        "ADR-019: component-added 'hydrated' token must survive core class update: {class_before:?} -> {class_after:?}"
    );

    // Unlayered normal CSS overrides a layered TypedStyle declaration, even
    // with zero selector specificity. Removing it restores the shared style.
    assert_eq!(computed("padding-top"), "18px");
    let override_sheet = doc.create_element("style").expect("override style");
    override_sheet.set_text_content(Some(":where(.status-card){padding-top:7px}"));
    body.append_child(&override_sheet)
        .expect("install override");
    assert_eq!(computed("padding-top"), "7px");
    override_sheet.remove();
    assert_eq!(computed("padding-top"), "18px");
    assert_eq!(computed("--accent").trim(), "#22c55e");

    // Toggle style back and verify `hydrated` still survives.
    click_by_testid(&doc, "btn-toggle-style");
    handle.flush();
    assert!(
        card.class_list().contains("hydrated"),
        "ADR-019: 'hydrated' token must survive toggling core style back"
    );

    // 5. Toggling optional attribute off removes `data-state` via `retain_slot_attrs` and hands
    //    `aria-label` back to core's `Accessibility::label` in the same commit.
    click_by_testid(&doc, "btn-toggle-attr");
    handle.flush();
    assert!(
        !card.has_attribute("data-state"),
        "removing optional custom attribute must delete data-state from the DOM"
    );
    assert_eq!(
        card.get_attribute("aria-label").as_deref(),
        Some(CORE_FALLBACK_ARIA_LABEL),
        "releasing aria-label from WebElementAttrs must hand it back to core in the same commit"
    );
    assert_eq!(
        shadow.text_content().as_deref(),
        Some("tone=success|label=All checks passed|count=2|state=none")
    );
    assert!(
        !card.has_attribute("onclick"),
        "unsafe onclick must remain stripped after live updates"
    );

    // Re-enabling restores both `data-state` and the element-owned `aria-label`.
    click_by_testid(&doc, "btn-toggle-attr");
    handle.flush();
    assert_eq!(card.get_attribute("data-state").as_deref(), Some("active"));
    assert_eq!(
        card.get_attribute("aria-label").as_deref(),
        Some(ELEMENT_OWNED_ARIA_LABEL)
    );

    assert_eq!(card.get_attribute("data-replayed"), None);
    sheet.remove();
    drop(handle);
    let _ = body.remove_child(&mount);
}
