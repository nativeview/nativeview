//! Browser DOM capture implementation (WASM-only): exclusion masks, CSSOM rule freezing,
//! `<foreignObject>` preparation, and async `<canvas>` readback.

use nativeview_backend_web::set_style_text;
use nativeview_image::{CaptureError, CaptureOptions, CaptureResult, CaptureTarget};

use super::{
    assemble_cascade_css, build_capture_root_css, build_foreign_object_svg,
    encode_web_capture_bounded_with_downscale, fit_web_capture_pixels, freeze_css_media,
    freeze_sheet_for_viewport, is_inactive_screen_media, svg_to_origin_clean_data_url,
    PreparedWebCapture, DATA_CAPTURE_EXCLUDE_ATTR, MAX_WEB_CAPTURE_DIM_PX,
};

/// RAII guard applying `data-nv-capture-exclude="1"` to deduplicated DOM elements and restoring
/// their prior attributes in reverse order on drop.
pub struct ExclusionRestoreGuard<'a> {
    saved: Vec<(&'a web_sys::Element, Option<String>)>,
}

impl<'a> ExclusionRestoreGuard<'a> {
    /// Marks every unique element in `elements` with [`DATA_CAPTURE_EXCLUDE_ATTR`].
    pub fn enter(elements: &'a [web_sys::Element]) -> Result<Self, CaptureError> {
        let mut guard = Self { saved: Vec::with_capacity(elements.len()) };
        for el in elements {
            if guard.saved.iter().any(|(seen, _)| js_sys::Object::is(seen.as_ref(), el.as_ref())) {
                continue;
            }
            let old = el.get_attribute(DATA_CAPTURE_EXCLUDE_ATTR);
            el.set_attribute(DATA_CAPTURE_EXCLUDE_ATTR, "1")
                .map_err(|_| CaptureError::Unsupported("failed to set capture exclusion attribute".to_owned()))?;
            guard.saved.push((el, old));
        }
        Ok(guard)
    }
}

impl Drop for ExclusionRestoreGuard<'_> {
    fn drop(&mut self) {
        for (el, old) in self.saved.drain(..).rev() {
            let _ = match old {
                Some(v) => el.set_attribute(DATA_CAPTURE_EXCLUDE_ATTR, &v),
                None => el.remove_attribute(DATA_CAPTURE_EXCLUDE_ATTR),
            };
        }
    }
}

/// Applies transient exclusion attributes while running `f`, guaranteeing reverse-order cleanup.
pub fn with_excluded_elements<R>(
    elements: &[web_sys::Element],
    f: impl FnOnce() -> R,
) -> Result<R, CaptureError> {
    let _guard = ExclusionRestoreGuard::enter(elements)?;
    Ok(f())
}

fn sheet_media_matches(window: &web_sys::Window, media_text: &str) -> bool {
    let trimmed = media_text.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("all") {
        return true;
    }
    if is_inactive_screen_media(trimmed) {
        return false;
    }
    match window.match_media(trimmed) {
        Ok(Some(mql)) => mql.matches(),
        _ => true,
    }
}

fn append_css_rule_list(
    window: &web_sys::Window,
    rules: &web_sys::CssRuleList,
    out: &mut String,
) {
    use wasm_bindgen::JsCast;
    for j in 0..rules.length() {
        let Some(rule) = rules.item(j) else { continue; };
        if let Some(media_rule) = rule.dyn_ref::<web_sys::CssMediaRule>() {
            // Freeze CSSOM `CSSMediaRule` against the source viewport and emit matching inner
            // rules unconditionally so narrower SVG capture viewports never drop them.
            let query = media_rule.media().media_text();
            if sheet_media_matches(window, &query) {
                append_css_rule_list(window, &media_rule.css_rules(), out);
            }
        } else {
            let frozen = freeze_css_media(&rule.css_text(), |q| sheet_media_matches(window, q));
            if !frozen.trim().is_empty() {
                out.push_str(&frozen);
                if !frozen.ends_with('\n') {
                    out.push('\n');
                }
            }
        }
    }
}

fn append_css_sheet_rules(
    window: &web_sys::Window,
    sheet: &web_sys::CssStyleSheet,
    out: &mut String,
) {
    if sheet.disabled() {
        return;
    }
    let media_text = sheet.media().media_text();
    if !sheet_media_matches(window, &media_text) {
        return;
    }
    match sheet.css_rules() {
        Ok(rules) if rules.length() > 0 => append_css_rule_list(window, &rules, out),
        Ok(_) => {
            if let Some(owner) = sheet.owner_node()
                && owner.node_name().eq_ignore_ascii_case("style")
                && let Some(text) = owner.text_content()
                && !text.is_empty()
            {
                let frozen = freeze_css_media(&text, |q| sheet_media_matches(window, q));
                if !frozen.trim().is_empty() {
                    out.push_str(&frozen);
                    if !frozen.ends_with('\n') {
                        out.push('\n');
                    }
                }
            }
        }
        Err(_) => {} // Cross-origin SecurityError: skip safely without aborting capture.
    }
}

/// Collects active CSSOM rules from `document.styleSheets` (evaluating sheet-level `media` and
/// nested `CSSMediaRule` conditions against the source viewport and unwrapping matches, safely
/// ignoring cross-origin `SecurityError`, with `<style>` fallback) followed by constructable
/// `document.adoptedStyleSheets` in cascade order.
fn collect_document_style_rules(window: &web_sys::Window, document: &web_sys::Document) -> String {
    use wasm_bindgen::{JsCast, JsValue};
    let mut doc_css = String::new();
    let sheets = document.style_sheets();
    if sheets.length() > 0 {
        for i in 0..sheets.length() {
            if let Some(s) = sheets.item(i) && let Ok(cs) = s.dyn_into::<web_sys::CssStyleSheet>() {
                append_css_sheet_rules(window, &cs, &mut doc_css);
            }
        }
    } else if let Ok(list) = document.query_selector_all("style") {
        for i in 0..list.length() {
            if let Some(node) = list.item(i) && let Some(text) = node.text_content() {
                let media = node
                    .dyn_ref::<web_sys::Element>()
                    .and_then(|el| el.get_attribute("media"))
                    .unwrap_or_default();
                if let Some(frozen) =
                    freeze_sheet_for_viewport(&media, &text, |q| sheet_media_matches(window, q))
                {
                    doc_css.push_str(&frozen);
                    if !frozen.ends_with('\n') {
                        doc_css.push('\n');
                    }
                }
            }
        }
    }
    let mut adopted_css = String::new();
    if let Ok(val) = js_sys::Reflect::get(document.as_ref(), &JsValue::from_str("adoptedStyleSheets"))
        && !val.is_null() && !val.is_undefined()
    {
        for item in js_sys::Array::from(&val).iter() {
            if let Ok(cs) = item.dyn_into::<web_sys::CssStyleSheet>() {
                append_css_sheet_rules(window, &cs, &mut adopted_css);
            }
        }
    }
    assemble_cascade_css([doc_css.as_str()], [adopted_css.as_str()])
}

fn collect_inherited_root_css(window: &web_sys::Window, target_el: &web_sys::Element) -> String {
    const PROPS: [&str; 7] = [
        "color", "font-family", "font-size", "font-weight", "line-height", "direction",
        "letter-spacing",
    ];
    let mut out = String::new();
    if let Ok(Some(cs)) = window.get_computed_style(target_el) {
        for prop in PROPS {
            if let Ok(val) = cs.get_property_value(prop) && !val.is_empty() {
                out.push_str(prop);
                out.push(':');
                out.push_str(&val);
                out.push(';');
            }
        }
    }
    out
}

/// Resolves live DOM target bounds (visible viewport `innerWidth/innerHeight` + `scrollX/scrollY`
/// for `Viewport`, `getBoundingClientRect` for `Subtree`), DPR, padding, inherited root styles,
/// media-filtered document + adopted CSSOM rules, and a detached XHTML clone stripped of
/// redundant `<style>` / `<link rel="stylesheet">` nodes under exclusion masks.
pub fn prepare_dom_capture(
    document: &web_sys::Document,
    target: CaptureTarget,
    options: &CaptureOptions,
) -> Result<PreparedWebCapture, CaptureError> {
    use wasm_bindgen::JsCast;
    let window = web_sys::window()
        .ok_or_else(|| CaptureError::Unsupported("no browser window available".to_owned()))?;
    let (target_el, base_w, base_h, scroll_x, scroll_y) = match target {
        CaptureTarget::Viewport => {
            let doc_el = document.document_element()
                .ok_or_else(|| CaptureError::Unsupported("missing documentElement".to_owned()))?;
            let vw = window.inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let vh = window.inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            (
                doc_el,
                vw,
                vh,
                window.scroll_x().unwrap_or(0.0) as f32,
                window.scroll_y().unwrap_or(0.0) as f32,
            )
        }
        CaptureTarget::Subtree(node_id) => {
            let el = document.query_selector(&format!("[data-nv-id=\"{}\"]", node_id.raw()))
                .map_err(|_| CaptureError::NodeNotFound(node_id))?
                .ok_or(CaptureError::NodeNotFound(node_id))?;
            let r = el.get_bounding_client_rect();
            (el, r.width() as f32, r.height() as f32, 0.0, 0.0)
        }
    };
    if !base_w.is_finite() || !base_h.is_finite() || base_w <= 0.0 || base_h <= 0.0 {
        return Err(CaptureError::EmptyBounds);
    }
    let max_dim = MAX_WEB_CAPTURE_DIM_PX as f32;
    let pad = if options.padding_px.is_finite() { options.padding_px.clamp(0.0, max_dim) } else { 0.0 };
    let (logical_width, logical_height) = (base_w + pad * 2.0, base_h + pad * 2.0);
    let dpr = options.scale_factor.unwrap_or_else(|| window.device_pixel_ratio() as f32);
    let (physical_width, physical_height, scale) = fit_web_capture_pixels(logical_width, logical_height, dpr)?;

    let mut excluded_els = Vec::with_capacity(options.exclude_nodes.len());
    for &nid in &options.exclude_nodes {
        if let Ok(Some(el)) = document.query_selector(&format!("[data-nv-id=\"{}\"]", nid.raw())) {
            excluded_els.push(el);
        }
    }
    // Clone under RAII exclusion attributes, then strip `<script>` plus redundant `<style>` /
    // `<link rel=stylesheet>` from the detached clone so ordinary `<style>` nodes never re-apply
    // after `adoptedStyleSheets`.
    let cloned_node = with_excluded_elements(&excluded_els, || {
        target_el
            .clone_node_with_deep(true)
            .map_err(|_| CaptureError::Unsupported("DOM clone failed".to_owned()))
    })??;
    if let Some(cloned_el) = cloned_node.dyn_ref::<web_sys::Element>() {
        if let Ok(redundant) = cloned_el.query_selector_all("script, style, link[rel~=\"stylesheet\"]") {
            for i in 0..redundant.length() {
                if let Some(n) = redundant.item(i) && let Some(el) = n.dyn_ref::<web_sys::Element>() {
                    el.remove();
                }
            }
        }
        // Stamp inline `opacity:0 !important; visibility:hidden !important;` on every excluded
        // element (HTML, SVG, or MathML: the `style` attribute is namespace-neutral) in the
        // detached clone so even inline `visibility:visible !important` descendants cannot paint
        // through the opacity-0 excluded group while layout footprint stays intact.
        let stamp_hidden = |el: &web_sys::Element| {
            let mut style = el.get_attribute("style").unwrap_or_default();
            style.push_str(";visibility:hidden !important;opacity:0 !important;");
            set_style_text(el, &style);
        };
        if cloned_el.get_attribute(DATA_CAPTURE_EXCLUDE_ATTR).as_deref() == Some("1") {
            stamp_hidden(cloned_el);
        }
        let ex_sel = format!("[{DATA_CAPTURE_EXCLUDE_ATTR}=\"1\"]");
        if let Ok(excluded_clones) = cloned_el.query_selector_all(&ex_sel) {
            for i in 0..excluded_clones.length() {
                if let Some(n) = excluded_clones.item(i)
                    && let Some(el) = n.dyn_ref::<web_sys::Element>()
                {
                    stamp_hidden(el);
                }
            }
        }
    }
    let xhtml = web_sys::XmlSerializer::new()
        .map_err(|_| CaptureError::Unsupported("XmlSerializer unavailable".to_owned()))?
        .serialize_to_string(&cloned_node)
        .map_err(|_| CaptureError::Unsupported("DOM serialization failed".to_owned()))?;
    let inherited = collect_inherited_root_css(&window, &target_el);
    let doc_styles = collect_document_style_rules(&window, document);
    let css = build_capture_root_css(pad, &inherited, scroll_x, scroll_y, &doc_styles);
    // `2^24` is the largest exactly representable f32 integer range; never rely on `as` saturation.
    let svg_dim = |v: f32| v.ceil().clamp(1.0, 16_777_216.0) as u32;
    let foreign_object_svg = build_foreign_object_svg(svg_dim(logical_width), svg_dim(logical_height), &xhtml, &css);
    Ok(PreparedWebCapture {
        logical_width,
        logical_height,
        physical_width,
        physical_height,
        scale,
        foreign_object_svg,
    })
}

type OnCaptured = Box<dyn FnOnce(Result<CaptureResult, CaptureError>)>;

struct DomCaptureHooks {
    _onload: wasm_bindgen::closure::Closure<dyn FnMut()>,
    _onerror: wasm_bindgen::closure::Closure<dyn FnMut()>,
    on_complete: Option<OnCaptured>,
}

/// Executes an end-to-end async browser DOM capture using an origin-clean
/// `data:image/svg+xml;base64,...` URL (avoiding Chromium's `blob:` `<foreignObject>` canvas
/// taint) and a shared completion cell that detaches and drops both callbacks on settle.
pub fn capture_dom_async(
    document: &web_sys::Document,
    target: CaptureTarget,
    options: CaptureOptions,
    on_complete: impl FnOnce(Result<CaptureResult, CaptureError>) + 'static,
) {
    use std::{cell::RefCell, rc::Rc};
    use wasm_bindgen::{closure::Closure, JsCast, JsValue};

    let prepared = match prepare_dom_capture(document, target, &options) {
        Ok(p) => p,
        Err(e) => { on_complete(Err(e)); return; }
    };
    let data_url = svg_to_origin_clean_data_url(&prepared.foreign_object_svg);
    let Ok(img) = web_sys::HtmlImageElement::new() else {
        on_complete(Err(CaptureError::Unsupported("HtmlImageElement unavailable".to_owned())));
        return;
    };

    let hooks: Rc<RefCell<Option<DomCaptureHooks>>> = Rc::new(RefCell::new(None));
    let (doc_load, img_load, hooks_load) = (document.clone(), img.clone(), Rc::clone(&hooks));
    // JPEG flattens translucent backgrounds onto white; `toDataURL` would otherwise use black.
    let bg = options.effective_background();
    let onload = Closure::once(move || {
        img_load.set_onload(None);
        img_load.set_onerror(None);
        let res = encode_web_capture_bounded_with_downscale(
            prepared.physical_width, prepared.physical_height, &options,
            |cw, ch, fmt, q| {
                let canvas: web_sys::HtmlCanvasElement = doc_load.create_element("canvas")
                    .map_err(|_| CaptureError::Unsupported("canvas creation failed".to_owned()))?
                    .dyn_into().map_err(|_| CaptureError::Unsupported("invalid canvas element".to_owned()))?;
                canvas.set_width(cw);
                canvas.set_height(ch);
                let ctx: web_sys::CanvasRenderingContext2d = canvas.get_context("2d")
                    .map_err(|_| CaptureError::Unsupported("2d context failed".to_owned()))?
                    .ok_or_else(|| CaptureError::Unsupported("2d context unavailable".to_owned()))?
                    .dyn_into().map_err(|_| CaptureError::Unsupported("invalid 2d context".to_owned()))?;
                if bg.a > 0 {
                    ctx.set_fill_style_str(&format!("rgba({},{},{},{:.4})", bg.r, bg.g, bg.b, f32::from(bg.a) / 255.0));
                    ctx.fill_rect(0.0, 0.0, f64::from(cw), f64::from(ch));
                }
                ctx.draw_image_with_html_image_element_and_dw_and_dh(&img_load, 0.0, 0.0, f64::from(cw), f64::from(ch))
                    .map_err(|_| CaptureError::Unsupported("canvas drawImage failed".to_owned()))?;
                canvas.to_data_url_with_type_and_encoder_options(fmt.mime_type(), &JsValue::from_f64(f64::from(q.clamp(1, 100)) / 100.0))
                    .map_err(|_| CaptureError::Unsupported("canvas toDataURL failed".to_owned()))
            },
            true,
        );
        if let Some(mut h) = hooks_load.borrow_mut().take() && let Some(cb) = h.on_complete.take() { cb(res); }
    });

    let (img_err, hooks_err) = (img.clone(), Rc::clone(&hooks));
    let onerror = Closure::once(move || {
        img_err.set_onload(None);
        img_err.set_onerror(None);
        if let Some(mut h) = hooks_err.borrow_mut().take() && let Some(cb) = h.on_complete.take() {
            cb(Err(CaptureError::Unsupported("SVG foreignObject image decode failed".to_owned())));
        }
    });

    img.set_onload(Some(onload.as_ref().unchecked_ref()));
    img.set_onerror(Some(onerror.as_ref().unchecked_ref()));
    *hooks.borrow_mut() = Some(DomCaptureHooks { _onload: onload, _onerror: onerror, on_complete: Some(Box::new(on_complete)) });
    img.set_src(&data_url);
}
