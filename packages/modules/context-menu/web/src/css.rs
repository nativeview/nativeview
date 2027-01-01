//! Stylesheet of the Web context menu, with every color and metric taken from
//! `CONTEXT_MENU_POLICY`.

use nativeview_context_menu::policy::{
    CONTEXT_MENU_CORNER_RADIUS_PX, CONTEXT_MENU_ITEM_HEIGHT_PX, CONTEXT_MENU_MAX_WIDTH_PX,
    CONTEXT_MENU_MIN_WIDTH_PX, CONTEXT_MENU_PADDING_X_PX, CONTEXT_MENU_PADDING_Y_PX,
    CONTEXT_MENU_TOUCH_ITEM_HEIGHT_PX, CONTEXT_MENU_VIEWPORT_MARGIN_PX, menu_backdrop_color, menu_bg_color,
    menu_border_color, menu_destructive_color, menu_disabled_alpha, menu_hover_bg_color,
    menu_item_radius, menu_separator_color, menu_subtitle_color, menu_text_color,
};
use nativeview_store::Rgba;

use crate::icons::unpack_rgba_css;

/// Rules that do not depend on policy values: `var(--nv-cm-*)` carries those.
const RULES: &str = "\
[data-nv-cm-stack]{position:fixed;inset:0;width:0;height:0;margin:0;padding:0;border:0;\
background:transparent;overflow:visible;pointer-events:none;z-index:2147483647;\
--nv-cm-font:13px;--nv-cm-small:12px;--nv-cm-glyph:16px;--nv-cm-gap:8px;\
--nv-cm-shadow:0 1px 2px light-dark(rgb(0 0 0/.06),rgb(0 0 0/.3)),0 12px 32px -6px light-dark(rgb(0 0 0/.18),rgb(0 0 0/.6));\
font:400 var(--nv-cm-font)/1.35 Inter,system-ui,-apple-system,sans-serif;\
-webkit-user-select:none;user-select:none;-webkit-touch-callout:none;-webkit-tap-highlight-color:transparent;}\
[data-nv-cm-stack][data-input='touch']{--nv-cm-row:var(--nv-cm-touch-row);--nv-cm-font:16px;\
--nv-cm-small:13px;--nv-cm-glyph:20px;--nv-cm-gap:12px;}\
.nv-cm-backdrop{position:fixed;inset:0;background:var(--nv-cm-backdrop);\
-webkit-backdrop-filter:blur(16px);backdrop-filter:blur(16px);pointer-events:auto;\
animation:nv-cm-fade 200ms ease-out both;}\
[data-nv-cm-popover][role='menu']{position:fixed;inset:auto;margin:0;padding:var(--nv-cm-pad);\
box-sizing:border-box;width:max-content;min-width:var(--nv-cm-min);max-width:min(var(--nv-cm-max),100vw - 2*var(--nv-cm-margin));\
max-height:calc(100dvh - 2*var(--nv-cm-margin));overflow:hidden auto;overscroll-behavior:contain;\
border:1px solid var(--nv-cm-border);border-radius:var(--nv-cm-radius);background:var(--nv-cm-bg);\
background-clip:padding-box;color:var(--nv-cm-text);box-shadow:var(--nv-cm-shadow);font:inherit;outline:none;pointer-events:auto;}\
[data-input='touch']>[role='menu']{transform-origin:top;animation:nv-cm-grow 260ms cubic-bezier(.16,1,.3,1) both;}\
.nv-cm-preview-slot{position:fixed;inset:auto;width:max-content;max-width:calc(100vw - 2*var(--nv-cm-margin));display:flex;flex-direction:column;overflow:hidden;\
pointer-events:auto;box-shadow:var(--nv-cm-shadow);animation:nv-cm-lift 260ms cubic-bezier(.16,1,.3,1) both;}\
.nv-cm-preview-slot[data-lift='trigger']{overflow:visible;box-shadow:none;}\
.nv-cm-preview-slot>*{position:relative !important;inset:auto !important;margin:0 !important;flex:1 1 auto !important;\
box-sizing:border-box !important;opacity:1 !important;visibility:visible !important;}\
.nv-cm-preview-slot[data-sized]>*{width:100% !important;max-width:none !important;}\
.nv-cm-preview-slot:not([data-lift])>*{border-radius:inherit !important;}\
.nv-cm-accessory-slot{position:fixed;inset:auto;z-index:1;}\
.nv-cm-accessory-slot>*{position:relative !important;inset:auto !important;opacity:1 !important;visibility:visible !important;}\
.nv-cm-accessory-slot[data-interactive='true'],.nv-cm-accessory-slot[data-interactive='true']>*{pointer-events:auto !important;}\
.nv-cm-accessory-slot[data-interactive='false'],.nv-cm-accessory-slot[data-interactive='false'] *{pointer-events:none !important;}\
.nv-cm-accessory-slot[data-stretched='horizontal']>*{width:100% !important;box-sizing:border-box !important;}\
.nv-cm-accessory-slot[data-stretched='vertical']>*{height:100% !important;box-sizing:border-box !important;}\
.nv-cm-title,.nv-cm-sec{padding:6px var(--nv-cm-inset) 4px;font-size:var(--nv-cm-small);font-weight:500;color:var(--nv-cm-sub);}\
.nv-cm-sep{height:1px;margin:4px var(--nv-cm-inset);background:var(--nv-cm-sep);}\
.nv-cm-item,.nv-cm-back{display:flex;align-items:center;gap:var(--nv-cm-gap);width:100%;min-height:var(--nv-cm-row);\
margin:0;padding:4px var(--nv-cm-inset);box-sizing:border-box;border:0;border-radius:var(--nv-cm-item-radius);\
background:transparent;color:inherit;font:inherit;text-align:start;cursor:default;outline:none;}\
.nv-cm-back{font-weight:500;}\
.nv-cm-body{display:flex;flex-direction:column;flex:1;min-width:0;}\
.nv-cm-label{overflow:hidden;text-overflow:ellipsis;white-space:nowrap;}\
.nv-cm-sub{overflow:hidden;text-overflow:ellipsis;font-size:var(--nv-cm-small);color:var(--nv-cm-sub);}\
.nv-cm-check,.nv-cm-icon,.nv-cm-chev{display:flex;flex:none;width:var(--nv-cm-glyph);height:var(--nv-cm-glyph);}\
.nv-cm-icon,.nv-cm-chev{color:var(--nv-cm-sub);}\
.nv-cm-chev{margin-inline-start:var(--nv-cm-gap);margin-inline-end:-4px;}\
.nv-cm-chev:dir(rtl){transform:scaleX(-1);}\
.nv-cm-check svg,.nv-cm-icon svg,.nv-cm-chev svg{width:100%;height:100%;display:block;}\
.nv-cm-grid{display:grid;gap:4px;}\
.nv-cm-grid-small{grid-auto-flow:column;grid-auto-columns:minmax(0,1fr);}\
.nv-cm-grid-medium{grid-template-columns:repeat(2,minmax(0,1fr));}\
.nv-cm-item-compact{flex-direction:column;justify-content:center;gap:4px;padding:4px;text-align:center;}\
.nv-cm-item-compact .nv-cm-label{max-width:100%;}\
.nv-cm-item-compact .nv-cm-icon{color:inherit;}\
.nv-cm-grid-medium .nv-cm-item-compact{padding-block:8px;}\
.nv-cm-item-compact[aria-checked='true'],.nv-cm-item[aria-expanded='true'],\
[role='menu']:not([data-keys]) :is(.nv-cm-item,.nv-cm-back):hover,\
[role='menu'] :is(.nv-cm-item,.nv-cm-back):focus{background:var(--nv-cm-hover);}\
.nv-cm-item[data-destructive='true'],.nv-cm-item[data-destructive='true'] .nv-cm-icon{color:var(--nv-cm-danger);}\
.nv-cm-item[aria-disabled='true']{opacity:var(--nv-cm-disabled);background:transparent !important;}\
.nv-cm-spinner{width:var(--nv-cm-glyph);height:var(--nv-cm-glyph);margin:auto;box-sizing:border-box;border-radius:50%;\
border:2px solid var(--nv-cm-sep);border-top-color:var(--nv-cm-sub);animation:nv-cm-spin 800ms linear infinite;}\
@keyframes nv-cm-spin{to{transform:rotate(1turn);}}\
@keyframes nv-cm-fade{from{opacity:0;}}\
@keyframes nv-cm-grow{from{opacity:0;transform:scale(.92);}}\
@keyframes nv-cm-lift{from{transform:scale(.96);}}\
@keyframes nv-cm-slide-top{from{opacity:0;transform:translateY(8px);}}\
@keyframes nv-cm-slide-bottom{from{opacity:0;transform:translateY(-8px);}}\
@keyframes nv-cm-slide-left{from{opacity:0;transform:translateX(8px);}}\
@keyframes nv-cm-slide-right{from{opacity:0;transform:translateX(-8px);}}\
@media(prefers-reduced-motion:reduce){[data-nv-cm-stack]>*{animation-name:nv-cm-fade !important;animation-duration:120ms !important;}\
.nv-cm-spinner{animation:none;}}\
@media(forced-colors:active){[role='menu']{border-color:CanvasText;}\
[role='menu']:not([data-keys]) :is(.nv-cm-item,.nv-cm-back):hover,[role='menu'] :is(.nv-cm-item,.nv-cm-back):focus\
{outline:2px solid Highlight;outline-offset:-2px;}}";

/// Builds the menu stylesheet: `--nv-cm-*` custom properties from the policy, then the rules.
#[must_use]
pub fn build_popover_css() -> String {
    let mut css = String::with_capacity(RULES.len() + 1024);
    css.push_str("[data-nv-cm-stack]{");
    let mut set = |name: &str, value: String| {
        css.push_str("--nv-cm-");
        css.push_str(name);
        css.push(':');
        css.push_str(&value);
        css.push(';');
    };
    type ColorIn = fn(dark: bool) -> Rgba;
    let colors: [(&str, ColorIn); 8] = [
        ("bg", menu_bg_color),
        ("backdrop", menu_backdrop_color),
        ("border", menu_border_color),
        ("text", menu_text_color),
        ("sub", menu_subtitle_color),
        ("hover", menu_hover_bg_color),
        ("danger", menu_destructive_color),
        ("sep", menu_separator_color),
    ];
    for (name, color) in colors {
        let scheme = |dark| unpack_rgba_css(color(dark).to_word());
        set(name, format!("light-dark({},{})", scheme(false), scheme(true)));
    }
    for (name, px) in [
        ("min", CONTEXT_MENU_MIN_WIDTH_PX),
        ("max", CONTEXT_MENU_MAX_WIDTH_PX),
        ("margin", CONTEXT_MENU_VIEWPORT_MARGIN_PX),
        ("radius", CONTEXT_MENU_CORNER_RADIUS_PX),
        ("pad", CONTEXT_MENU_PADDING_Y_PX),
        ("inset", CONTEXT_MENU_PADDING_X_PX - CONTEXT_MENU_PADDING_Y_PX),
        ("row", CONTEXT_MENU_ITEM_HEIGHT_PX),
        ("touch-row", CONTEXT_MENU_TOUCH_ITEM_HEIGHT_PX),
    ] {
        set(name, format!("{px}px"));
    }
    set("item-radius", format!("{}px", menu_item_radius()));
    set("disabled", menu_disabled_alpha().to_string());
    css.push('}');
    css.push_str(RULES);
    css
}

#[cfg(test)]
mod tests {
    use nativeview_context_menu::{AccessoryEdge, AccessoryTransition};

    use super::*;
    use crate::accessory_transition_css;

    #[test]
    fn stylesheet_defines_every_keyframe_and_custom_property_it_uses() {
        let css = build_popover_css();
        assert!(!css.contains("scrub"), "scrub highlights come from `:active` rules and row focus");
        let names = |marker: &str| -> Vec<String> {
            css.match_indices(marker)
                .map(|(at, _)| {
                    css[at + marker.len()..]
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
                        .collect()
                })
                .collect()
        };
        for name in names("var(--") {
            assert!(css.contains(&format!("--{name}:")), "undefined custom property --{name}");
        }
        for name in names("animation:nv-cm-").into_iter().chain(names("animation-name:nv-cm-")) {
            assert!(css.contains(&format!("@keyframes nv-cm-{name}{{")), "undefined keyframes nv-cm-{name}");
        }
        for edge in [AccessoryEdge::Top, AccessoryEdge::Bottom, AccessoryEdge::Leading, AccessoryEdge::Trailing] {
            let rule = accessory_transition_css(AccessoryTransition::Slide, edge, 0, false).expect("slide");
            let name = rule.split(' ').next().expect("animation name");
            assert!(css.contains(&format!("@keyframes {name}{{")), "undefined keyframes {name}");
        }
        assert_eq!(css.matches('{').count(), css.matches('}').count(), "unbalanced braces");
    }

    /// Relative luminance contrast of `fg` composited on `bg` (WCAG 2).
    fn contrast(fg: Rgba, bg: Rgba) -> f32 {
        let lin = |c: u8| {
            let v = f32::from(c) / 255.0;
            if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        let lum = |c: Rgba| 0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b());
        let (a, b) = (lum(fg), lum(bg));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn menu_text_meets_wcag_aa_in_both_schemes() {
        for dark in [false, true] {
            for fg in [menu_text_color(dark), menu_subtitle_color(dark), menu_destructive_color(dark)] {
                let ratio = contrast(fg, menu_bg_color(dark));
                assert!(ratio >= 4.5, "contrast {ratio:.2} of {fg:?} (dark: {dark})");
            }
        }
    }
}
