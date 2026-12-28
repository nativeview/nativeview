//! Web DOM `<canvas>` bitmap readback (`to_blob` / `toDataURL`), [`CanvasReadbackBackend`]
//! implementation, and pure-Rust data-URL base64 decoder shared by native tests and `wasm32`.

use nativeview_abi::NodeId;
use nativeview_canvas::readback::encode_bounded_canvas_blob;
use nativeview_canvas::{
    resolve_readback_size, CanvasReadbackBackend, CanvasReadbackError, CanvasReadbackFormat,
    CanvasReadbackOptions, CanvasReadbackResult,
};

/// Decodes a browser `data:image/<fmt>;base64,<payload>` URL returned by
/// `HTMLCanvasElement.toDataURL(...)` into `(CanvasReadbackFormat, bytes)` with zero extra deps.
pub fn parse_canvas_data_url(
    data_url: &str,
) -> Result<(CanvasReadbackFormat, Vec<u8>), CanvasReadbackError> {
    let rest = data_url
        .strip_prefix("data:")
        .ok_or_else(|| CanvasReadbackError::EncodeFailed("missing data: prefix".to_owned()))?;
    let (meta, b64) = rest
        .split_once(',')
        .ok_or_else(|| CanvasReadbackError::EncodeFailed("missing data URL comma".to_owned()))?;
    let format = if meta.starts_with("image/png") {
        CanvasReadbackFormat::Png
    } else if meta.starts_with("image/jpeg") {
        CanvasReadbackFormat::Jpeg
    } else if meta.starts_with("image/webp") {
        CanvasReadbackFormat::Webp
    } else {
        return Err(CanvasReadbackError::EncodeFailed(format!(
            "unsupported canvas data URL MIME: {meta}"
        )));
    };
    if !meta.ends_with(";base64") {
        return Err(CanvasReadbackError::EncodeFailed(
            "canvas data URL is not base64-encoded".to_owned(),
        ));
    }
    let bytes = decode_base64_ascii(b64)?;
    Ok((format, bytes))
}

/// Strict RFC 4648 decoder: `=` may only fill the last one or two slots of the final quartet.
fn decode_base64_ascii(input: &str) -> Result<Vec<u8>, CanvasReadbackError> {
    let invalid = |msg: &str| CanvasReadbackError::EncodeFailed(msg.to_owned());
    let mut out = Vec::with_capacity((input.len() / 4) * 3);
    let mut buf = [0u8; 4];
    let mut count = 0usize;
    let mut pad = 0usize;
    let mut finished = false;
    for b in input.bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        if finished {
            return Err(invalid("base64 data after final padded quartet"));
        }
        if b == b'=' {
            if count < 2 {
                return Err(invalid("misplaced base64 padding"));
            }
            pad += 1;
            buf[count] = 0;
            count += 1;
        } else {
            if pad > 0 {
                return Err(invalid("base64 data after padding"));
            }
            let val = match b {
                b'A'..=b'Z' => b - b'A',
                b'a'..=b'z' => b - b'a' + 26,
                b'0'..=b'9' => b - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => {
                    return Err(CanvasReadbackError::EncodeFailed(
                        "invalid base64 character".to_owned(),
                    ))
                }
            };
            buf[count] = val;
            count += 1;
        }
        if count == 4 {
            out.push((buf[0] << 2) | (buf[1] >> 4));
            if pad < 2 {
                out.push((buf[1] << 4) | (buf[2] >> 2));
            }
            if pad == 0 {
                out.push((buf[2] << 6) | buf[3]);
            }
            finished = pad > 0;
            count = 0;
            pad = 0;
        }
    }
    if count != 0 {
        return Err(CanvasReadbackError::EncodeFailed(
            "truncated base64 payload".to_owned(),
        ));
    }
    Ok(out)
}

/// Cross-target [`CanvasReadbackBackend`] adapter over a Web data-URL encoder callback
/// `(node, phys_w, phys_h, options, quality) -> Result<String, CanvasReadbackError>`. The
/// callback receives `options.background` already resolved through
/// [`CanvasReadbackOptions::effective_background`] (opaque for JPEG).
pub struct WebCanvasReadback<F>
where
    F: Fn(NodeId, u32, u32, CanvasReadbackOptions, u8) -> Result<String, CanvasReadbackError>,
{
    to_data_url: F,
}

impl<F> WebCanvasReadback<F>
where
    F: Fn(NodeId, u32, u32, CanvasReadbackOptions, u8) -> Result<String, CanvasReadbackError>,
{
    /// Creates a [`WebCanvasReadback`] backend wrapping `to_data_url`.
    #[inline]
    #[must_use]
    pub const fn new(to_data_url: F) -> Self {
        Self { to_data_url }
    }
}

impl<F> CanvasReadbackBackend for WebCanvasReadback<F>
where
    F: Fn(NodeId, u32, u32, CanvasReadbackOptions, u8) -> Result<String, CanvasReadbackError>,
{
    fn to_blob(
        &self,
        node: NodeId,
        width: u32,
        height: u32,
        options: CanvasReadbackOptions,
    ) -> Result<CanvasReadbackResult, CanvasReadbackError> {
        let (pw, ph, _) = resolve_readback_size(width, height, options.scale)?;
        let resolved = CanvasReadbackOptions { background: options.effective_background(), ..options };
        encode_bounded_canvas_blob(pw, ph, resolved, |q| {
            let url = (self.to_data_url)(node, pw, ph, resolved, q)?;
            parse_canvas_data_url(&url)
        })
    }
}

/// Live browser [`CanvasReadbackBackend`] resolving `[data-nv-id="<raw>"]` `<canvas>` elements
/// from a `web_sys::Document`.
#[cfg(target_arch = "wasm32")]
pub struct WebDomCanvasReadback<'a> {
    document: &'a web_sys::Document,
}

#[cfg(target_arch = "wasm32")]
impl<'a> WebDomCanvasReadback<'a> {
    /// Creates a live DOM [`CanvasReadbackBackend`] backed by `document`.
    #[inline]
    #[must_use]
    pub const fn new(document: &'a web_sys::Document) -> Self {
        Self { document }
    }
}

#[cfg(target_arch = "wasm32")]
impl CanvasReadbackBackend for WebDomCanvasReadback<'_> {
    fn to_blob(
        &self,
        node: NodeId,
        width: u32,
        height: u32,
        options: CanvasReadbackOptions,
    ) -> Result<CanvasReadbackResult, CanvasReadbackError> {
        use wasm_bindgen::JsCast;
        let selector = format!("[data-nv-id=\"{}\"]", node.raw());
        let el = self
            .document
            .query_selector(&selector)
            .map_err(|_| CanvasReadbackError::NodeNotFound(node))?
            .ok_or(CanvasReadbackError::NodeNotFound(node))?;
        let canvas = el
            .dyn_into::<web_sys::HtmlCanvasElement>()
            .map_err(|_| CanvasReadbackError::NodeNotFound(node))?;
        canvas_element_to_blob_sized(&canvas, width, height, options)
    }
}

/// Encodes a live browser `HTMLCanvasElement` into [`CanvasReadbackResult`] honoring
/// `options.scale`, `options.background`, `options.max_bytes`, and reporting the browser's
/// actual returned MIME/format on fallback (e.g. WebP -> PNG).
#[cfg(target_arch = "wasm32")]
pub fn canvas_element_to_blob(
    canvas: &web_sys::HtmlCanvasElement,
    options: CanvasReadbackOptions,
) -> Result<CanvasReadbackResult, CanvasReadbackError> {
    canvas_element_to_blob_sized(canvas, canvas.width(), canvas.height(), options)
}

#[cfg(target_arch = "wasm32")]
fn canvas_element_to_blob_sized(
    canvas: &web_sys::HtmlCanvasElement,
    width: u32,
    height: u32,
    options: CanvasReadbackOptions,
) -> Result<CanvasReadbackResult, CanvasReadbackError> {
    use wasm_bindgen::{JsCast, JsValue};

    if canvas.width() == 0 || canvas.height() == 0 {
        return Err(CanvasReadbackError::InvalidDimensions { width: canvas.width(), height: canvas.height() });
    }
    let (pw, ph, _) = resolve_readback_size(width, height, options.scale)?;
    // JPEG flattens translucent backgrounds onto white; browsers would otherwise flatten onto black.
    let bg = options.effective_background();
    let needs_composite = pw != canvas.width() || ph != canvas.height() || bg.a > 0;
    let scratch_canvas;
    let target_canvas: &web_sys::HtmlCanvasElement = if needs_composite {
        let doc = web_sys::window()
            .and_then(|w| w.document())
            .ok_or_else(|| CanvasReadbackError::EncodeFailed("no browser document".to_owned()))?;
        let el = doc
            .create_element("canvas")
            .map_err(|e| CanvasReadbackError::EncodeFailed(format!("{e:?}")))?;
        let off: web_sys::HtmlCanvasElement = el
            .dyn_into()
            .map_err(|_| CanvasReadbackError::EncodeFailed("failed to create canvas".to_owned()))?;
        off.set_width(pw);
        off.set_height(ph);
        let ctx: web_sys::CanvasRenderingContext2d = off
            .get_context("2d")
            .map_err(|e| CanvasReadbackError::EncodeFailed(format!("{e:?}")))?
            .ok_or_else(|| CanvasReadbackError::EncodeFailed("2d context unavailable".to_owned()))?
            .dyn_into()
            .map_err(|_| CanvasReadbackError::EncodeFailed("invalid 2d context".to_owned()))?;
        if bg.a > 0 {
            let css = format!(
                "rgba({},{},{},{:.4})",
                bg.r,
                bg.g,
                bg.b,
                f32::from(bg.a) / 255.0
            );
            ctx.set_fill_style_str(&css);
            ctx.fill_rect(0.0, 0.0, f64::from(pw), f64::from(ph));
        }
        ctx.draw_image_with_html_canvas_element_and_dw_and_dh(
            canvas,
            0.0,
            0.0,
            f64::from(pw),
            f64::from(ph),
        )
        .map_err(|e| CanvasReadbackError::EncodeFailed(format!("{e:?}")))?;
        scratch_canvas = off;
        &scratch_canvas
    } else {
        canvas
    };

    let mime = options.format.mime_type();
    encode_bounded_canvas_blob(pw, ph, options, |q| {
        let q_f64 = f64::from(q.clamp(1, 100)) / 100.0;
        let url = target_canvas
            .to_data_url_with_type_and_encoder_options(mime, &JsValue::from_f64(q_f64))
            .map_err(|e| CanvasReadbackError::EncodeFailed(format!("{e:?}")))?;
        parse_canvas_data_url(&url)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_canvas_data_urls_and_reports_actual_fallback_format() {
        let (fmt, bytes) = parse_canvas_data_url("data:image/png;base64,iVBORw0K").expect("png");
        assert_eq!(fmt, CanvasReadbackFormat::Png);
        assert_eq!(&bytes[..4], b"\x89PNG");

        let (fmt2, bytes2) = parse_canvas_data_url("data:image/webp;base64,UklGRg==").expect("webp");
        assert_eq!(fmt2, CanvasReadbackFormat::Webp);
        assert_eq!(&bytes2[..4], b"RIFF");

        // When browser falls back from requested WebP to PNG, WebCanvasReadback reports PNG!
        let backend = WebCanvasReadback::new(|_node, _w, _h, _opts, _q| {
            Ok("data:image/png;base64,iVBORw0K".to_owned())
        });
        let res = backend
            .to_blob(
                NodeId::ROOT,
                16,
                16,
                CanvasReadbackOptions {
                    format: CanvasReadbackFormat::Webp,
                    scale: 2.0,
                    ..CanvasReadbackOptions::default()
                },
            )
            .expect("fallback png");
        assert_eq!((res.width, res.height), (32, 32));
        assert_eq!(res.format, CanvasReadbackFormat::Png);
        assert_eq!(res.mime_type, "image/png");

        assert!(parse_canvas_data_url("https://example.com").is_err());
        assert!(parse_canvas_data_url("data:text/plain;base64,AAAA").is_err());
    }

    #[test]
    fn base64_rejects_malformed_padding_and_accepts_canonical_forms() {
        for ok in ["", "AA==", "AAA=", "AAAA", "AAAAAA==", " AA\nAA ", "AA= ="] {
            assert!(decode_base64_ascii(ok).is_ok(), "{ok:?} must decode");
        }
        assert_eq!(decode_base64_ascii("TWE=").expect("Ma"), b"Ma");
        assert_eq!(decode_base64_ascii("TQ==").expect("M"), b"M");
        for bad in ["=AAA", "A===", "====", "AA=A", "AA==AAAA", "AAA=AAAA", "AAAA=", "AAAA==", "AAA", "A", "AA=", "AA==="] {
            assert!(decode_base64_ascii(bad).is_err(), "{bad:?} must be rejected");
        }
    }

    #[test]
    fn jpeg_callback_receives_background_flattened_onto_white() {
        use core::cell::Cell;
        use nativeview_abi::ColorRgba;

        let seen = Cell::new(None);
        let backend = WebCanvasReadback::new(|_node, _w, _h, opts: CanvasReadbackOptions, _q| {
            seen.set(Some(opts.background));
            Ok(format!("data:{};base64,AAAA", opts.format.mime_type()))
        });
        let read = |format, background| {
            backend
                .to_blob(NodeId::ROOT, 8, 8, CanvasReadbackOptions { format, background, ..CanvasReadbackOptions::default() })
                .expect("readback");
            seen.take()
        };
        assert_eq!(read(CanvasReadbackFormat::Jpeg, ColorRgba::TRANSPARENT), Some(ColorRgba::WHITE));
        assert_eq!(read(CanvasReadbackFormat::Jpeg, ColorRgba::rgba(0, 0, 0, 128)), Some(ColorRgba::rgb(127, 127, 127)));
        assert_eq!(read(CanvasReadbackFormat::Png, ColorRgba::TRANSPARENT), Some(ColorRgba::TRANSPARENT));
    }
}
