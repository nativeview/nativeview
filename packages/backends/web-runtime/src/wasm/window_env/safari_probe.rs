//! Thin `wasm32` browser viewport probes (`100dvh`/`100svh`/`100lvh` + `safe-area-inset-*`) and
//! cached [`BrowserAlignmentProbe`] for [`infer_browser_viewport_alignment`].

use nativeview_abi::{infer_browser_viewport_alignment, BrowserViewportAlignment, SafariViewportInput, ScreenOrientationKind};
use wasm_bindgen::{JsCast, JsValue};
use super::parse_css_px;

const PROBE_STYLE: &str = "position:fixed;top:0;left:0;width:0;height:100dvh;visibility:hidden;pointer-events:none;padding-top:env(safe-area-inset-top,0px);padding-right:env(safe-area-inset-right,0px);padding-bottom:env(safe-area-inset-bottom,0px);padding-left:env(safe-area-inset-left,0px);";
pub(super) struct ViewportProbes { pub(super) safe_area: web_sys::Element, pub(super) svh: Option<web_sys::Element>, pub(super) lvh: Option<web_sys::Element> }

pub(super) fn install_probes(window: &web_sys::Window, with_svh_lvh: bool) -> Option<ViewportProbes> {
    let doc = window.document()?;
    let mk = |marker: &str, style: &str| -> Option<web_sys::Element> {
        let el = doc.create_element("div").ok()?;
        let _ = (el.set_attribute("aria-hidden", "true"), el.set_attribute(marker, "1"), el.set_attribute("style", style));
        Some(el)
    };
    let safe_area = mk("data-nv-safe-area-probe", PROBE_STYLE)?;
    let (svh, lvh) = if with_svh_lvh {
        let (s, l) = (
            mk("data-nv-svh-probe", "position:fixed;top:0;left:0;width:0;height:100svh;visibility:hidden;pointer-events:none;")?,
            mk("data-nv-lvh-probe", "position:fixed;top:0;left:0;width:0;height:100lvh;visibility:hidden;pointer-events:none;")?,
        );
        safe_area.append_child(&s).ok()?; safe_area.append_child(&l).ok()?; (Some(s), Some(l))
    } else { (None, None) };
    let host: web_sys::Node = doc.body().map(JsCast::unchecked_into).or_else(|| doc.document_element().map(JsCast::unchecked_into))?;
    host.append_child(&safe_area).ok()?;
    Some(ViewportProbes { safe_area, svh, lvh })
}

pub(super) fn computed_height(w: &web_sys::Window, el: &web_sys::Element) -> f32 { w.get_computed_style(el).ok().flatten().and_then(|s| s.get_property_value("height").ok()).map_or(0.0, |h| parse_css_px(&h)) }
pub(super) fn screen_orientation(w: &web_sys::Window) -> Option<web_sys::ScreenOrientation> { let s = w.screen().ok()?; js_sys::Reflect::get(s.as_ref(), &JsValue::from_str("orientation")).ok()?.dyn_into().ok() }

/// Cached UA and `MediaQueryList` probe (`[portrait, standalone, fullscreen, browser_mode]`)
/// eliminating per-frame reflows and allocations on desktop and non-Safari browsers.
pub(super) struct BrowserAlignmentProbe {
    user_agent: String, max_touch_points: u32, is_potential_iphone_safari: bool, navigator_standalone: bool,
    mq: [Option<web_sys::MediaQueryList>; 4], cached_non_safari: BrowserViewportAlignment,
}

impl BrowserAlignmentProbe {
    pub(super) fn new(window: &web_sys::Window) -> Self {
        let nav = window.navigator();
        let (user_agent, max_touch_points) = (nav.user_agent().unwrap_or_default(), nav.max_touch_points().max(0) as u32);
        let is_potential_iphone_safari = SafariViewportInput::is_potential_iphone_safari_ua(&user_agent, max_touch_points);
        let navigator_standalone = js_sys::Reflect::get(nav.as_ref(), &JsValue::from_str("standalone")).ok().and_then(|v| v.as_bool()).unwrap_or(false);
        let q = |s: &str| window.match_media(s).ok().flatten();
        let mq = [
            is_potential_iphone_safari.then(|| q("(orientation: portrait)")).flatten(),
            q("(display-mode: standalone)"), q("(display-mode: fullscreen)"),
            is_potential_iphone_safari.then(|| q("(display-mode: browser)")).flatten(),
        ];
        let standalone = navigator_standalone || mq[1].as_ref().is_some_and(web_sys::MediaQueryList::matches);
        let cached_non_safari = if is_potential_iphone_safari { BrowserViewportAlignment::NONE } else {
            infer_browser_viewport_alignment(SafariViewportInput { user_agent: &user_agent, max_touch_points, standalone, ..Default::default() })
        };
        Self { user_agent, max_touch_points, is_potential_iphone_safari, navigator_standalone, mq, cached_non_safari }
    }

    #[inline] pub(super) fn is_potential_iphone_safari(&self) -> bool { self.is_potential_iphone_safari }
    #[inline] pub(super) fn is_standalone(&self) -> bool { self.navigator_standalone || self.mq[1].as_ref().is_some_and(web_sys::MediaQueryList::matches) }
    #[inline] pub(super) fn is_standalone_fullscreen(&self) -> bool { self.is_standalone() || self.mq[2].as_ref().is_some_and(web_sys::MediaQueryList::matches) }

    pub(super) fn sample(
        &self, w: &web_sys::Window, probes: Option<&ViewportProbes>, vv: Option<&web_sys::VisualViewport>,
        viewport_width: f32, viewport_height: f32, safe_area_top: f32,
    ) -> (BrowserViewportAlignment, f32, f32, f32) {
        if !self.is_potential_iphone_safari { return (self.cached_non_safari, 0.0, 0.0, 1.0); }
        let (screen_width, screen_height) = w.screen().ok().map_or((0.0, 0.0), |s| (s.width().unwrap_or(0) as f32, s.height().unwrap_or(0) as f32));
        let dpr = w.device_pixel_ratio() as f32;
        let ori = screen_orientation(w).and_then(|o| js_sys::Reflect::get(o.as_ref(), &JsValue::from_str("type")).ok()).and_then(|v| v.as_string());
        let (svh, lvh) = probes.map_or((0.0, 0.0), |p| (p.svh.as_ref().map_or(0.0, |e| computed_height(w, e)), p.lvh.as_ref().map_or(0.0, |e| computed_height(w, e))));
        let (visual_scale, visual_viewport_height, visual_viewport_offset_top) = vv.map_or((1.0, viewport_height, 0.0), |v| (v.scale() as f32, v.height() as f32, v.offset_top() as f32));
        let al = infer_browser_viewport_alignment(SafariViewportInput {
            user_agent: &self.user_agent, screen_width, screen_height, dpr, max_touch_points: self.max_touch_points,
            portrait: self.mq[0].as_ref().map_or(screen_width < screen_height, web_sys::MediaQueryList::matches),
            orientation: ScreenOrientationKind::from_web_type(ori.as_deref()),
            small_viewport_height: svh, large_viewport_height: lvh, viewport_width, viewport_height,
            visual_scale, visual_viewport_height, visual_viewport_offset_top,
            standalone: self.is_standalone(), browser_mode: self.mq[3].as_ref().map(web_sys::MediaQueryList::matches), safe_area_top,
        });
        (al, screen_width, screen_height, dpr)
    }
}
