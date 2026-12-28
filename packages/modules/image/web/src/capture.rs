//! Cross-target Web DOM viewport & subtree capture ([`WebCaptureBackend`], exclusion-mask
//! RAII guard, XSS-sanitized SVG `<foreignObject>` document builder, origin-clean SVG data-URL
//! encoding, zero-leak async browser DOM capture, and quality + downscale size-bound enforcement).

use nativeview_image::raster::MIN_BOUNDED_DOWNSCALE_DIM;
use nativeview_image::{
    decode_base64, encode_captured_rgba, CaptureBackend, CaptureError, CaptureOptions,
    CaptureResult, CaptureTarget, ImageEncodeFormat, ImageRasterError, MAX_DECODED_IMAGE_BYTES,
};

pub use crate::capture_css::{
    assemble_cascade_css, assemble_cascade_sheets, build_capture_root_css,
    build_foreign_object_svg, freeze_css_media, freeze_sheet_for_viewport,
    is_inactive_screen_media, strip_capture_excluded_tags, DATA_CAPTURE_EXCLUDE_ATTR,
    DATA_CAPTURE_ROOT_ATTR,
};

const MAX_WEB_CAPTURE_DIM_PX: u32 = 8_192;

/// Raw rasterized frame supplied by a Web DOM / OffscreenCanvas capture hook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebCaptureFrame {
    /// Physical pixel width.
    pub width: u32,
    /// Physical pixel height.
    pub height: u32,
    /// Straight-alpha RGBA8888 pixels (`width * height * 4` bytes).
    pub rgba: Vec<u8>,
}

/// Resolved target bounds and sanitized `<foreignObject>` SVG payload ready for browser
/// `<canvas>` rasterization via an origin-clean `data:image/svg+xml;base64,...` URL.
#[derive(Debug, Clone, PartialEq)]
pub struct PreparedWebCapture {
    /// Logical width in CSS pixels (including `padding_px * 2`).
    pub logical_width: f32,
    /// Logical height in CSS pixels (including `padding_px * 2`).
    pub logical_height: f32,
    /// Physical pixel width (clamped to [`MAX_WEB_CAPTURE_DIM_PX`] and 64 MiB budget).
    pub physical_width: u32,
    /// Physical pixel height (clamped to [`MAX_WEB_CAPTURE_DIM_PX`] and 64 MiB budget).
    pub physical_height: u32,
    /// Effective DPR applied to the raster canvas.
    pub scale: f32,
    /// Sanitized self-contained SVG `<foreignObject>` document.
    pub foreign_object_svg: String,
}

/// Computes proportional Web capture pixel dimensions staying strictly within
/// [`MAX_WEB_CAPTURE_DIM_PX`] and [`MAX_DECODED_IMAGE_BYTES`].
pub fn fit_web_capture_pixels(
    logical_w: f32,
    logical_h: f32,
    requested_scale: f32,
) -> Result<(u32, u32, f32), CaptureError> {
    if !logical_w.is_finite() || !logical_h.is_finite() || logical_w <= 0.0 || logical_h <= 0.0 {
        return Err(CaptureError::EmptyBounds);
    }
    let mut scale = if requested_scale.is_finite() && requested_scale > 0.0 {
        requested_scale.clamp(0.25, 4.0)
    } else { 1.0 };
    let max_dim = MAX_WEB_CAPTURE_DIM_PX as f32;
    scale = scale.min(max_dim / logical_w).min(max_dim / logical_h);
    let max_pixels = (MAX_DECODED_IMAGE_BYTES / 4) as f64;
    let est = (f64::from(logical_w) * f64::from(scale)) * (f64::from(logical_h) * f64::from(scale));
    if est > max_pixels && est > 0.0 {
        scale *= (max_pixels / est).sqrt() as f32;
    }
    let mut pw = ((logical_w * scale).floor().max(1.0) as u32).min(MAX_WEB_CAPTURE_DIM_PX);
    let mut ph = ((logical_h * scale).floor().max(1.0) as u32).min(MAX_WEB_CAPTURE_DIM_PX);
    while (pw as u64) * (ph as u64) * 4 > (MAX_DECODED_IMAGE_BYTES as u64) {
        if pw >= ph && pw > 1 { pw -= 1; }
        else if ph > 1 { ph -= 1; }
        else { break; }
    }
    Ok((pw, ph, (pw as f32 / logical_w).min(ph as f32 / logical_h)))
}

/// Appends standard RFC 4648 base64 for `data` directly into `out` (zero intermediate String).
pub(crate) fn encode_base64_into(data: &[u8], out: &mut String) {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    out.reserve(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0];
        let b1 = chunk.get(1).copied().unwrap_or(0);
        let b2 = chunk.get(2).copied().unwrap_or(0);
        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 3) << 4) | (b1 >> 4)) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[(((b1 & 0xF) << 2) | (b2 >> 6)) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(b2 & 0x3F) as usize] as char } else { '=' });
    }
}

/// Encodes `data` into standard RFC 4648 base64 (used to produce origin-clean
/// `data:image/svg+xml;base64,...` URLs that do not taint Chromium canvases).
#[must_use]
pub fn encode_base64(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    encode_base64_into(data, &mut out);
    out
}

/// Builds an origin-clean `data:image/svg+xml;base64,...` URL from an SVG document so Chromium
/// grants the `<foreignObject>` canvas origin-clean exemption for `toDataURL()` readback.
#[must_use]
pub fn svg_to_origin_clean_data_url(svg: &str) -> String {
    format!("data:image/svg+xml;base64,{}", encode_base64(svg.as_bytes()))
}

/// Web [`CaptureBackend`] wiring a rasterizer closure into the shared size-bounded PNG / JPEG /
/// WebP encoding pipeline with exclusion metadata.
pub struct WebCaptureBackend<F>
where
    F: Fn(CaptureTarget, &CaptureOptions) -> Result<WebCaptureFrame, CaptureError>,
{
    rasterize: F,
}

impl<F> WebCaptureBackend<F>
where
    F: Fn(CaptureTarget, &CaptureOptions) -> Result<WebCaptureFrame, CaptureError>,
{
    /// Creates a [`WebCaptureBackend`] backed by `rasterize`.
    #[must_use]
    pub fn new(rasterize: F) -> Self { Self { rasterize } }
}

impl<F> CaptureBackend for WebCaptureBackend<F>
where
    F: Fn(CaptureTarget, &CaptureOptions) -> Result<WebCaptureFrame, CaptureError>,
{
    fn capture(
        &self,
        target: CaptureTarget,
        options: &CaptureOptions,
    ) -> Result<CaptureResult, CaptureError> {
        let frame = (self.rasterize)(target, options)?;
        if frame.width == 0 || frame.height == 0 {
            return Err(CaptureError::EmptyBounds);
        }
        encode_captured_rgba(frame.width, frame.height, frame.rgba, options)
    }
}

/// Decodes a browser `data:image/<fmt>;base64,<payload>` URL into `(ImageEncodeFormat, bytes)`.
pub fn decode_web_capture_data_url(
    data_url: &str,
) -> Result<(ImageEncodeFormat, Vec<u8>), CaptureError> {
    let rest = data_url
        .strip_prefix("data:")
        .ok_or_else(|| CaptureError::Unsupported("missing data: prefix".to_owned()))?;
    let (meta, payload) = rest
        .split_once(',')
        .ok_or_else(|| CaptureError::Unsupported("missing data URL separator".to_owned()))?;
    let format = if meta.starts_with("image/png") { ImageEncodeFormat::Png }
        else if meta.starts_with("image/jpeg") { ImageEncodeFormat::Jpeg }
        else if meta.starts_with("image/webp") { ImageEncodeFormat::Webp }
        else { return Err(CaptureError::Unsupported(format!("unsupported data URL MIME: {meta}"))); };
    if !meta.ends_with(";base64") {
        return Err(CaptureError::Unsupported("expected base64-encoded image data URL".to_owned()));
    }
    let bytes = decode_base64(payload).map_err(|e| CaptureError::Raster(ImageRasterError::Decode(e)))?;
    Ok((format, bytes))
}

/// Enforces `options.max_bytes` over a Web `data_url` generator callback by quality binary search.
pub fn encode_web_capture_bounded(
    width: u32,
    height: u32,
    options: &CaptureOptions,
    mut encode_at_quality: impl FnMut(ImageEncodeFormat, u8) -> Result<String, CaptureError>,
) -> Result<CaptureResult, CaptureError> {
    encode_web_capture_bounded_with_downscale(
        width, height, options,
        move |_w, _h, fmt, q| encode_at_quality(fmt, q),
        false,
    )
}

/// Enforces `options.max_bytes` over a Web `(width, height, format, quality) -> data_url`
/// callback, performing binary quality search followed by optional progressive downscaling
/// down to [`MIN_BOUNDED_DOWNSCALE_DIM`].
pub fn encode_web_capture_bounded_with_downscale(
    width: u32,
    height: u32,
    options: &CaptureOptions,
    mut encode_at: impl FnMut(u32, u32, ImageEncodeFormat, u8) -> Result<String, CaptureError>,
    can_downscale: bool,
) -> Result<CaptureResult, CaptureError> {
    if width == 0 || height == 0 { return Err(CaptureError::EmptyBounds); }
    let init_q = options.quality.clamp(1, 100);
    let min_q = options.min_quality.clamp(1, init_q);
    let (fmt, first_bytes) = decode_web_capture_data_url(&encode_at(width, height, options.format, init_q)?)?;
    let mk = |w, h, f: ImageEncodeFormat, q, downscaled, bytes| CaptureResult {
        width: w, height: h, format: f, mime_type: f.mime_type(), quality: q, downscaled,
        excluded_count: options.exclude_nodes.len(), bytes,
    };
    let Some(limit) = options.max_bytes else {
        return Ok(mk(width, height, fmt, init_q, false, first_bytes));
    };
    if first_bytes.len() <= limit {
        return Ok(mk(width, height, fmt, init_q, false, first_bytes));
    }
    let mut smallest_len = first_bytes.len();
    drop(first_bytes);

    if fmt.is_lossy() && min_q < init_q {
        let (mut lo, mut hi) = (min_q, init_q.saturating_sub(1));
        let mut best: Option<(u8, ImageEncodeFormat, Vec<u8>)> = None;
        while lo <= hi {
            let mid = lo + (hi - lo) / 2;
            let (cf, cb) = decode_web_capture_data_url(&encode_at(width, height, options.format, mid)?)?;
            smallest_len = smallest_len.min(cb.len());
            if cb.len() <= limit {
                best = Some((mid, cf, cb));
                if mid == hi { break; }
                lo = mid + 1;
            } else {
                if mid == 0 || mid == lo { break; }
                hi = mid - 1;
            }
        }
        if let Some((q, f, bytes)) = best {
            return Ok(mk(width, height, f, q, false, bytes));
        }
    }

    if can_downscale && options.allow_downscale {
        let (mut cw, mut ch) = (width, height);
        let floor_w = width.clamp(1, MIN_BOUNDED_DOWNSCALE_DIM);
        let floor_h = height.clamp(1, MIN_BOUNDED_DOWNSCALE_DIM);
        let target_q = if fmt.is_lossy() { min_q } else { init_q };
        while cw > floor_w || ch > floor_h {
            let nw = ((cw as f32) * 0.75).floor().max(floor_w as f32) as u32;
            let nh = ((ch as f32) * 0.75).floor().max(floor_h as f32) as u32;
            let nw = if nw == cw && cw > floor_w { cw - 1 } else { nw };
            let nh = if nh == ch && ch > floor_h { ch - 1 } else { nh };
            if nw == cw && nh == ch { break; }
            cw = nw;
            ch = nh;
            let (cf, cb) = decode_web_capture_data_url(&encode_at(cw, ch, options.format, target_q)?)?;
            smallest_len = smallest_len.min(cb.len());
            if cb.len() <= limit {
                return Ok(mk(cw, ch, cf, target_q, true, cb));
            }
        }
    }
    Err(CaptureError::Raster(ImageRasterError::SizeBoundExceeded { actual: smallest_len, limit }))
}

/// RAII guard applying `data-nv-capture-exclude="1"` to deduplicated DOM elements and restoring
/// their prior attributes in reverse order on drop.
#[cfg(target_arch = "wasm32")]
pub struct ExclusionRestoreGuard<'a> {
    saved: Vec<(&'a web_sys::Element, Option<String>)>,
}

#[cfg(target_arch = "wasm32")]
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

#[cfg(target_arch = "wasm32")]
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
#[cfg(target_arch = "wasm32")]
pub fn with_excluded_elements<R>(
    elements: &[web_sys::Element],
    f: impl FnOnce() -> R,
) -> Result<R, CaptureError> {
    let _guard = ExclusionRestoreGuard::enter(elements)?;
    Ok(f())
}

#[cfg(target_arch = "wasm32")]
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

#[cfg(target_arch = "wasm32")]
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

#[cfg(target_arch = "wasm32")]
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
#[cfg(target_arch = "wasm32")]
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

#[cfg(target_arch = "wasm32")]
fn collect_inherited_root_css(window: &web_sys::Window, target_el: &web_sys::Element) -> String {
    const PROPS: [&str; 7] = ["color", "font-family", "font-size", "font-weight", "line-height", "direction", "letter-spacing"];
    let mut out = String::new();
    if let Ok(Some(cs)) = window.get_computed_style(target_el) {
        for prop in PROPS {
            if let Ok(val) = cs.get_property_value(prop) && !val.is_empty() {
                out.push_str(prop); out.push(':'); out.push_str(&val); out.push(';');
            }
        }
    }
    out
}

/// Resolves live DOM target bounds (visible viewport `innerWidth/innerHeight` + `scrollX/scrollY`
/// for `Viewport`, `getBoundingClientRect` for `Subtree`), DPR, padding, inherited root styles,
/// media-filtered document + adopted CSSOM rules, and a detached XHTML clone stripped of
/// redundant `<style>` / `<link rel="stylesheet">` nodes under exclusion masks.
#[cfg(target_arch = "wasm32")]
pub fn prepare_dom_capture(
    document: &web_sys::Document, target: CaptureTarget, options: &CaptureOptions,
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
            (doc_el, vw, vh, window.scroll_x().unwrap_or(0.0) as f32, window.scroll_y().unwrap_or(0.0) as f32)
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
            let _ = el.set_attribute("style", &style);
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
    Ok(PreparedWebCapture { logical_width, logical_height, physical_width, physical_height, scale, foreign_object_svg })
}

#[cfg(target_arch = "wasm32")]
struct DomCaptureHooks {
    _onload: wasm_bindgen::closure::Closure<dyn FnMut()>,
    _onerror: wasm_bindgen::closure::Closure<dyn FnMut()>,
    on_complete: Option<Box<dyn FnOnce(Result<CaptureResult, CaptureError>)>>,
}

/// Executes an end-to-end async browser DOM capture using an origin-clean
/// `data:image/svg+xml;base64,...` URL (avoiding Chromium's `blob:` `<foreignObject>` canvas
/// taint) and a shared completion cell that detaches and drops both callbacks on settle.
#[cfg(target_arch = "wasm32")]
pub fn capture_dom_async(
    document: &web_sys::Document, target: CaptureTarget, options: CaptureOptions,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_capture_data_url_decoding_downscale_and_backend_contract() {
        let (fmt, bytes) = decode_web_capture_data_url("data:image/webp;base64,AQIDBA==").expect("decode");
        assert_eq!((fmt, bytes), (ImageEncodeFormat::Webp, vec![1, 2, 3, 4]));

        let (pw, ph, sc) = fit_web_capture_pixels(4000.0, 2000.0, 4.0).expect("web budget");
        assert!((pw as usize) * (ph as usize) * 4 <= MAX_DECODED_IMAGE_BYTES && sc > 0.0 && sc < 4.0);

        let opts = CaptureOptions { format: ImageEncodeFormat::Jpeg, quality: 90, max_bytes: Some(12), min_quality: 20, ..CaptureOptions::default() };
        let res = encode_web_capture_bounded(100, 100, &opts, |_fmt, q| {
            Ok(format!("data:image/jpeg;base64,{}", encode_base64(&vec![0xAAu8; usize::from(q) / 4])))
        }).expect("bounded search");
        assert!(res.bytes.len() <= 12 && res.quality < 90 && !res.downscaled);

        let png_opts = CaptureOptions { format: ImageEncodeFormat::Png, max_bytes: Some(24), allow_downscale: true, ..CaptureOptions::default() };
        let down = encode_web_capture_bounded_with_downscale(120, 80, &png_opts, |w, h, _, _| {
            Ok(format!("data:image/png;base64,{}", encode_base64(&vec![0x55u8; ((w * h) / 200).max(4) as usize])))
        }, true).expect("downscaled png");
        assert!(down.downscaled && down.bytes.len() <= 24 && down.width < 120);

        let backend = WebCaptureBackend::new(|_, _| Ok(WebCaptureFrame { width: 8, height: 8, rgba: vec![200u8; 8 * 8 * 4] }));
        let cap = backend.capture(CaptureTarget::Viewport, &CaptureOptions::default()).expect("web backend capture");
        assert_eq!((cap.width, cap.height, cap.mime_type), (8, 8, "image/png"));
    }
}
