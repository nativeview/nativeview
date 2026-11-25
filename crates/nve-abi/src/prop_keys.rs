//! Canonical raw-prop keys: the ONE spelling every `SetRawProp` key and native-view kind name has
//! on the wire. [`crate::CommandBufferBuilder`] canonicalizes at encode time, so decoders and hosts
//! match exactly one spelling (no camelCase / snake_case / kebab-case alias tables downstream).
//! CSS slot keys use the CSS property name; everything else uses the React Native prop name.

pub const FONT_WEIGHT: &str = "font-weight";
pub const TEXT_ALIGN: &str = "text-align";
pub const BOX_SHADOW: &str = "box-shadow";
pub const OVERFLOW: &str = "overflow";
pub const FLEX_WRAP: &str = "flex-wrap";
/// Image fit (`cover`/`contain`/`stretch`/`center`/`repeat`, plus CSS `fill`/`none`/`scale-down`).
pub const RESIZE_MODE: &str = "resizeMode";
/// Base64 `NVE_DRAW1` canvas draw list.
pub const DRAW_LIST: &str = "drawList";
pub const SRC: &str = "src";
pub const TEST_ID: &str = "testID";
pub const ACCESSIBILITY_LABEL: &str = "accessibilityLabel";
pub const ACCESSIBILITY_ROLE: &str = "accessibilityRole";
pub const ACCESSIBILITY_HINT: &str = "accessibilityHint";
pub const ARIA_LEVEL: &str = "ariaLevel";
pub const SECURE_TEXT_ENTRY: &str = "secureTextEntry";
pub const READ_ONLY: &str = "readOnly";
pub const TAB_INDEX: &str = "tabIndex";
pub const ARIA_CHECKED: &str = "ariaChecked";
pub const ARIA_SELECTED: &str = "ariaSelected";
pub const ARIA_EXPANDED: &str = "ariaExpanded";
pub const ARIA_MODAL: &str = "ariaModal";
pub const ARIA_LIVE: &str = "ariaLive";
pub const ARIA_CONTROLS: &str = "ariaControls";
pub const ARIA_LABELLED_BY: &str = "ariaLabelledBy";
pub const ARIA_DESCRIBED_BY: &str = "ariaDescribedBy";
pub const ARIA_VALUE_NOW: &str = "ariaValueNow";
pub const ARIA_VALUE_MIN: &str = "ariaValueMin";
pub const ARIA_VALUE_MAX: &str = "ariaValueMax";
/// Native view kind string of a `ComponentKind::Custom` node.
pub const NATIVE_KIND: &str = "nve.native_kind";
/// Binary `NVNP` props of a native view.
pub const NATIVE_PROPS: &str = "nve.native_props";

/// Canonical native view kind names (`CreateNode` custom name and the [`NATIVE_KIND`] value).
pub const KIND_BLUR_SURFACE: &str = "nve.blur_surface";
pub const KIND_WEB_VIEW: &str = "nve.web_view";
pub const KIND_VIDEO_PLAYER: &str = "nve.video_player";

/// `true` for canonical keys the web/headless/skia consumers treat as CSS style slots (typography,
/// shadow, overflow, wrap, image fit) instead of generic HTML attributes.
pub fn is_raw_style_key(key: &str) -> bool {
    matches!(key, FONT_WEIGHT | TEXT_ALIGN | BOX_SHADOW | OVERFLOW | FLEX_WRAP | RESIZE_MODE)
}

/// Maps every accepted spelling of a known raw-prop key to its canonical spelling; unknown keys
/// (generic HTML attributes, app-defined props) pass through unchanged.
pub fn canonical_prop_key(key: &str) -> &str {
    match key {
        "fontWeight" | "font_weight" => FONT_WEIGHT,
        "textAlign" | "text_align" => TEXT_ALIGN,
        "boxShadow" | "box_shadow" => BOX_SHADOW,
        "flexWrap" | "flex_wrap" => FLEX_WRAP,
        "resize_mode" | "objectFit" | "object-fit" | "object_fit" => RESIZE_MODE,
        "draw_list" => DRAW_LIST,
        "uri" => SRC,
        "test_id" => TEST_ID,
        "accessibility_label" => ACCESSIBILITY_LABEL,
        "accessibility_role" => ACCESSIBILITY_ROLE,
        "accessibility_hint" => ACCESSIBILITY_HINT,
        "aria-level" | "aria_level" => ARIA_LEVEL,
        "secure_text_entry" => SECURE_TEXT_ENTRY,
        "read_only" | "readonly" => READ_ONLY,
        "tab-index" | "tab_index" => TAB_INDEX,
        "aria-checked" | "aria_checked" => ARIA_CHECKED,
        "aria-selected" | "aria_selected" => ARIA_SELECTED,
        "aria-expanded" | "aria_expanded" => ARIA_EXPANDED,
        "aria-modal" | "aria_modal" => ARIA_MODAL,
        "aria-live" | "aria_live" => ARIA_LIVE,
        "aria-controls" | "aria_controls" => ARIA_CONTROLS,
        "aria-labelledby" | "aria_labelledby" => ARIA_LABELLED_BY,
        "aria-describedby" | "aria_describedby" => ARIA_DESCRIBED_BY,
        "aria-valuenow" | "aria_valuenow" => ARIA_VALUE_NOW,
        "aria-valuemin" | "aria_valuemin" => ARIA_VALUE_MIN,
        "aria-valuemax" | "aria_valuemax" => ARIA_VALUE_MAX,
        "nve.native.kind" => NATIVE_KIND,
        "nve.native.props" => NATIVE_PROPS,
        other => other,
    }
}

/// Maps the short native view kind aliases to their canonical names; other names pass through.
pub fn canonical_native_kind(kind: &str) -> &str {
    match kind {
        "nve.blur" => KIND_BLUR_SURFACE,
        "nve.webview" => KIND_WEB_VIEW,
        "nve.video" => KIND_VIDEO_PLAYER,
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_alias_maps_to_a_canonical_key_that_is_a_fixed_point() {
        let aliases = [
            ("fontWeight", FONT_WEIGHT), ("font_weight", FONT_WEIGHT), ("textAlign", TEXT_ALIGN),
            ("text_align", TEXT_ALIGN), ("boxShadow", BOX_SHADOW), ("box_shadow", BOX_SHADOW),
            ("flexWrap", FLEX_WRAP), ("flex_wrap", FLEX_WRAP), ("resize_mode", RESIZE_MODE),
            ("objectFit", RESIZE_MODE), ("object-fit", RESIZE_MODE), ("object_fit", RESIZE_MODE),
            ("draw_list", DRAW_LIST), ("uri", SRC), ("test_id", TEST_ID),
            ("accessibility_label", ACCESSIBILITY_LABEL), ("accessibility_role", ACCESSIBILITY_ROLE),
            ("accessibility_hint", ACCESSIBILITY_HINT), ("aria-level", ARIA_LEVEL),
            ("aria_level", ARIA_LEVEL), ("secure_text_entry", SECURE_TEXT_ENTRY),
            ("read_only", READ_ONLY), ("readonly", READ_ONLY), ("tab-index", TAB_INDEX),
            ("aria-labelledby", ARIA_LABELLED_BY), ("aria_valuemax", ARIA_VALUE_MAX),
            ("nve.native.kind", NATIVE_KIND), ("nve.native.props", NATIVE_PROPS),
        ];
        for (alias, canonical) in aliases {
            assert_eq!(canonical_prop_key(alias), canonical, "{alias}");
            assert_eq!(canonical_prop_key(canonical), canonical, "{canonical} is not a fixed point");
        }
        for slot in [FONT_WEIGHT, TEXT_ALIGN, BOX_SHADOW, OVERFLOW, FLEX_WRAP, RESIZE_MODE] {
            assert!(is_raw_style_key(slot));
        }
        for non_slot in ["fontWeight", "testID", "src", "data-testid"] {
            assert!(!is_raw_style_key(non_slot));
        }
        for passthrough in ["", "href", "data-testid", "placeholder", "FontWeight", "font-weight "] {
            assert_eq!(canonical_prop_key(passthrough), passthrough);
        }
        for (alias, canonical) in [
            ("nve.blur", KIND_BLUR_SURFACE),
            ("nve.webview", KIND_WEB_VIEW),
            ("nve.video", KIND_VIDEO_PLAYER),
        ] {
            assert_eq!(canonical_native_kind(alias), canonical);
            assert_eq!(canonical_native_kind(canonical), canonical);
        }
        assert_eq!(canonical_native_kind("web.section"), "web.section");
    }
}
