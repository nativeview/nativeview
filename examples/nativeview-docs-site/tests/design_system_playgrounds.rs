//! Interactive integration tests for the design-system playgrounds:
//! - `theme-studio` on `/docs/guides/styling`
//! - `module-context-menu` on `/docs/modules/context-menu`
//! - `headless-forms` on `/docs/guides/primitives`

mod support;

use support::InteractiveHarness;

#[test]
fn playgrounds_theme_studio_context_menu_and_headless_forms_are_interactive() {
    // 1. ThemeStudio playground on /docs/guides/styling
    let mut ts = InteractiveHarness::mount("/docs/guides/styling");
    assert!(ts.maybe_find("pg-theme-studio-root").is_some());
    assert!(ts.text_of("pg-theme-studio-code").starts_with("nv1:"));
    ts.press("theme-studio-accent-rose");
    assert!(ts.text_of("pg-theme-studio-code").contains(":a"));
    ts.press("theme-studio-export-copy");
    assert!(ts.text_of("pg-theme-studio-copied").contains("Copied ("));

    // 2. ContextMenu playground on /docs/modules/context-menu
    let mut cm = InteractiveHarness::mount("/docs/modules/context-menu");
    assert!(cm.maybe_find("pg-cm-root").is_some());
    assert!(cm.text_of("pg-cm-pin-badge").contains("Pinned: On"));
    cm.press("pg-cm-open-btn");
    assert!(cm.maybe_find("pg-cm-content").is_some());
    cm.press("pg-cm-item-pin");
    assert!(cm.text_of("pg-cm-pin-badge").contains("Pinned: Off"));
    assert!(
        cm.maybe_find("pg-cm-content").is_some(),
        "KEEPS_MENU_PRESENTED keeps menu open"
    );
    cm.press("pg-cm-item-delete");
    assert!(cm.text_of("pg-cm-action-badge").contains("Delete"));
    assert!(cm.maybe_find("pg-cm-content").is_none());
    cm.press("pg-cm-policy-native");
    assert!(cm.text_of("pg-cm-policy-badge").contains("Native"));
    assert!(cm.text_of("pg-cm-mode-badge").contains("Native (nv.context_menu)"));

    // 3. Headless Forms playground on /docs/guides/primitives
    let mut hf = InteractiveHarness::mount("/docs/guides/primitives");
    assert!(hf.maybe_find("pg-hf-root").is_some());
    assert!(hf.maybe_find("pg-hf-field-error").is_none());
    hf.press("pg-hf-field-toggle-invalid");
    assert!(hf.maybe_find("pg-hf-field-error").is_some());

    assert!(hf.text_of("pg-hf-num-readout").contains("25"));
    hf.press("pg-hf-num-inc");
    assert!(hf.text_of("pg-hf-num-readout").contains("30"));
    hf.press("pg-hf-num-dec");
    assert!(hf.text_of("pg-hf-num-readout").contains("25"));

    assert!(hf.text_of("pg-hf-tag-readout").contains("Tags (2)"));
    hf.press("pg-hf-tag-add-skia");
    assert!(hf.text_of("pg-hf-tag-readout").contains("Tags (3)"));
    hf.press("pg-hf-tag-pop");
    assert!(hf.text_of("pg-hf-tag-readout").contains("Tags (2)"));

    hf.press("pg-hf-combo-trigger");
    assert!(hf.maybe_find("pg-hf-combo-content").is_some());
    hf.press("pg-hf-combo-item-web");
    assert!(hf.text_of("pg-hf-combo-readout").contains("Host: web"));

    hf.press("pg-hf-drop-valid");
    assert!(hf.text_of("pg-hf-drop-status").contains("Accepted: spec.pdf"));
    hf.press("pg-hf-drop-invalid");
    assert!(hf.text_of("pg-hf-drop-status").contains("Rejected archive.zip"));

    hf.press("pg-hf-sel-word");
    assert!(hf.text_of("pg-hf-sel-readout").contains("primitives"));
    hf.press("pg-hf-sel-all");
    assert!(hf.text_of("pg-hf-sel-readout").contains("SelectionArea"));
}
