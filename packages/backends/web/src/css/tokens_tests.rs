//! Palette rule lifecycle of [`StyleSheetCache::sync_token_palettes`]: one rule per live palette
//! across any number of theme toggles, removed palettes pruned, island surfaces scoped to their
//! mount root, and watermarked SSR deltas re-emitting only the changed suffix.

use nativeview_abi::ColorRgba;
use nativeview_store::{ChangeSet, NodeStore, TokenPaletteId, SEMANTIC_COLOR_COUNT};

use crate::stylesheet::StyleSheetCache;

fn palette(r: u8) -> [ColorRgba; SEMANTIC_COLOR_COUNT] {
    [ColorRgba { r, g: 0, b: 0, a: 255 }; SEMANTIC_COLOR_COUNT]
}

fn edit<R>(store: &mut NodeStore, f: impl FnOnce(&mut nativeview_store::Transaction<'_>) -> R) -> R {
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let out = f(&mut tx);
    tx.commit_into(&mut changes);
    out
}

/// A root palette plus one scoped `card` palette whose primary differs from it.
fn themed_store() -> (NodeStore, TokenPaletteId, TokenPaletteId) {
    let mut store = NodeStore::new();
    let (root, card) = edit(&mut store, |tx| {
        let root = tx.set_root_token_palette(palette(10));
        let card = tx.alloc_scoped_token_palette(Some(root), Some("card"), palette(50));
        (root, card)
    });
    (store, root, card)
}

fn selectors(sheet: &StyleSheetCache) -> Vec<&str> {
    sheet.token_rules.iter().map(|r| r.selector.as_str()).collect()
}

#[test]
fn repeated_theme_toggles_keep_one_rule_per_palette() {
    let (mut store, root, card) = themed_store();
    let mut sheet = StyleSheetCache::new();
    sheet.sync_token_palettes(&store);
    assert_eq!(sheet.token_rules.len(), 2);
    for i in 0..200u8 {
        let r = if i % 2 == 0 { 200 } else { 10 };
        edit(&mut store, |tx| {
            tx.update_token_palette(root, palette(r));
            tx.update_token_palette(card, palette(r.wrapping_add(40)));
        });
        sheet.sync_token_palettes(&store);
        assert_eq!(sheet.token_rules.len(), 2, "toggle {i} grew the palette rules");
    }
    let (css, hashes) = sheet.serialize_css();
    assert_eq!(css.matches(":root{").count(), 1, "{css}");
    assert_eq!(css.matches("[data-nv-theme=").count(), 1, "{css}");
    assert_eq!(hashes.iter().filter(|h| h.starts_with("nv-tok-")).count(), 2);
}

#[test]
fn removed_palettes_are_pruned_and_no_palette_empties_the_set() {
    let (mut store, _, card) = themed_store();
    let mut sheet = StyleSheetCache::new();
    sheet.sync_token_palettes(&store);
    edit(&mut store, |tx| tx.remove_token_palette(card));
    sheet.sync_token_palettes(&store);
    assert_eq!(selectors(&sheet), [":root"]);
    assert!(!sheet.serialize_css().0.contains("data-nv-theme"));

    let mut store = NodeStore::new();
    let only = edit(&mut store, |tx| tx.alloc_scoped_token_palette(None, Some("x"), palette(9)));
    sheet.clear();
    sheet.sync_token_palettes(&store);
    assert_eq!(sheet.token_rules.len(), 1);
    edit(&mut store, |tx| tx.remove_token_palette(only));
    assert!(!store.tokens().has_any_palette());
    sheet.sync_token_palettes(&store);
    assert!(sheet.token_rules.is_empty(), "stale palette kept: {:?}", selectors(&sheet));
    assert_eq!(sheet.serialize_css().0, "");
}

#[test]
fn island_surface_scopes_its_palettes_to_its_mount_root() {
    let (store, _, _) = themed_store();
    let mut sheet = StyleSheetCache::new();
    sheet.set_id_scope(Some("isl\"and</style>".into()));
    sheet.sync_token_palettes(&store);
    let scope = r#"[data-nv-scope="isl\22 and\3c /style>"]"#;
    let got = selectors(&sheet);
    assert_eq!(got[0], scope);
    assert!(got[1].starts_with(&format!("{scope} [data-nv-theme=")), "{}", got[1]);
    let css = sheet.serialize_css().0;
    assert!(!css.contains(":root"), "an island must never write :root: {css}");
    assert!(!css.contains("</style"), "{css}");
}

#[test]
fn watermarked_delta_reemits_only_the_changed_suffix() {
    let (mut store, root, card) = themed_store();
    let mut sheet = StyleSheetCache::new();
    sheet.sync_token_palettes(&store);

    let mark = sheet.watermark();
    edit(&mut store, |tx| tx.update_token_palette(card, palette(77)));
    sheet.sync_token_palettes(&store);
    let delta = sheet.serialize_css_since(mark).0;
    assert!(delta.contains("[data-nv-theme=") && !delta.contains(":root"), "{delta}");

    let mark = sheet.watermark();
    edit(&mut store, |tx| tx.update_token_palette(root, palette(11)));
    sheet.sync_token_palettes(&store);
    let delta = sheet.serialize_css_since(mark).0;
    let (r, t) = (delta.find(":root{").expect(":root"), delta.find("[data-nv-theme=").expect("theme"));
    assert!(r < t, "the suffix keeps cascade order: {delta}");

    let mark = sheet.watermark();
    edit(&mut store, |tx| tx.update_token_palette(root, palette(11)));
    sheet.sync_token_palettes(&store);
    assert_eq!(sheet.serialize_css_since(mark).0, "");
}

/// Browsers pad a text field by 1 or 2 px. A style without padding means none, as on native hosts: `AutoResizeTextarea`
/// measures a copy of its text without any and scrolled by the difference.
#[test]
fn text_fields_have_only_the_room_their_style_gives_them() {
    let rule = crate::css::NV_BASE_RESET_CSS
        .split('}')
        .find(|rule| rule.contains(",textarea.nv){") && rule.contains("border-style:none"))
        .expect("the reset of text fields");
    assert!(rule.contains("margin:0;padding:0;"), "{rule}");
}

#[test]
fn base_reset_suppresses_transitions_and_sheet_emits_at_property_rules() {
    use nativeview_store::CssPropertySyntax;

    assert!(
        crate::css::NV_BASE_RESET_CSS.contains(
            ".nv-no-transition,.nv-no-transition *,.nv-no-transition *::before,.nv-no-transition *::after{transition:none!important}"
        ),
        "NV_BASE_RESET_CSS must define switch-frame .nv-no-transition rule covering pseudo-elements without killing animations"
    );
    assert!(
        !crate::css::NV_BASE_RESET_CSS.contains("animation-duration:0s!important"),
        ".nv-no-transition must not kill ongoing keyframe or scroll-driven animations"
    );

    let (mut store, _, _) = themed_store();
    edit(&mut store, |tx| {
        assert!(tx.register_css_property("--accent", CssPropertySyntax::Color, true, Some("#2563eb")));
        assert!(tx.register_css_property("--gap-unit", CssPropertySyntax::Length, false, Some("4px")));
    });

    let mut sheet = StyleSheetCache::new();
    sheet.sync_token_palettes(&store);
    let (css, hashes) = sheet.serialize_css();
    let prop_a = "@property --accent{syntax:\"<color>\";inherits:true;initial-value:#2563eb}";
    let prop_g = "@property --gap-unit{syntax:\"<length>\";inherits:false;initial-value:4px}";
    assert!(css.contains(prop_a), "missing @property --accent: {css}");
    assert!(css.contains(prop_g), "missing @property --gap-unit: {css}");
    assert!(
        css.find(prop_a).unwrap() < css.find("@layer nv-base{").unwrap(),
        "@property must precede @layer nv-base: {css}"
    );
    assert_eq!(hashes.iter().filter(|h| h.starts_with("nv-prop-")).count(), 2);

    // Watermarked delta emits only newly registered @property rules.
    let mark = sheet.watermark();
    edit(&mut store, |tx| {
        assert!(tx.register_css_property("--spin", CssPropertySyntax::Angle, false, Some("0deg")));
    });
    sheet.sync_token_palettes(&store);
    let delta = sheet.serialize_css_since(mark).0;
    assert!(delta.contains("@property --spin{syntax:\"<angle>\";inherits:false;initial-value:0deg}"), "{delta}");
    assert!(!delta.contains("@property --accent"), "unchanged @property must not re-emit: {delta}");

    // Non-universal syntax without initial-value must be skipped (never emit illegal `initial-value:initial`).
    let invalid = nativeview_store::CssPropertyRecord {
        name: "--bad-color".into(),
        syntax: CssPropertySyntax::Color,
        inherits: true,
        initial_raw: None,
    };
    let valid_univ = nativeview_store::CssPropertyRecord {
        name: "--any".into(),
        syntax: CssPropertySyntax::Universal,
        inherits: false,
        initial_raw: None,
    };
    let formatted = crate::css::tokens::format_css_property_rules(&[invalid, valid_univ]);
    assert_eq!(formatted.len(), 1);
    assert_eq!(formatted[0].0, "--any");
    assert!(!formatted[0].1.contains("initial-value:initial"));
}

#[test]
fn svg_leaves_default_to_local_css_pivots_without_rebasing_authored_transforms() {
    let css = crate::css::NV_BASE_RESET_CSS;
    assert!(css.contains(":where(:is(.nv svg,svg.nv) :is(path,rect,circle,ellipse"));
    assert!(css.contains(":not([transform],[transform-origin])){transform-box:fill-box;transform-origin:center}"));
}
