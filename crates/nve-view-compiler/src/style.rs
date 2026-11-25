//! Compile-time styles. Static declarations go through `nve_components::apply_typed_attr_with_raw`
//! (the runtime parser of the Dioxus path, so both paths agree byte for byte) into typed
//! `LayoutProps`/`StyleProps`. Interpolated declarations become typed field writes at fixed
//! payload offsets; the offsets are pinned against `nve_abi`'s encoder by the tests below.

use nve_abi::{CommandBufferBuilder, LayoutProps, StyleProps};
use nve_components::{apply_typed_attr_with_raw, canonical_raw_style_key};
use proc_macro2::TokenStream;
use quote::quote;
use syn::{Expr, LitStr};

use crate::parse::{interpolate, Seg};

/// How a dynamic declaration writes into the payloads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    /// `Dimension` in the layout payload (unit from the literal suffix).
    Dim(usize),
    LayoutF32(usize),
    Color(usize),
    StyleF32(usize),
}

impl Field {
    pub fn is_layout(self) -> bool {
        matches!(self, Field::Dim(_) | Field::LayoutF32(_))
    }
}

/// Payload byte offsets (after opcode + node id) of every dynamically settable property.
pub fn dynamic_fields(key: &str) -> Option<&'static [Field]> {
    use Field::*;
    Some(match key {
        "width" => &[Dim(0)],
        "height" => &[Dim(5)],
        "min-width" | "minWidth" => &[Dim(10)],
        "min-height" | "minHeight" => &[Dim(15)],
        "max-width" | "maxWidth" => &[Dim(20)],
        "max-height" | "maxHeight" => &[Dim(25)],
        "flex" | "flex-grow" | "flexGrow" => &[LayoutF32(33)],
        "flex-shrink" | "flexShrink" => &[LayoutF32(37)],
        "gap" => &[LayoutF32(41)],
        "padding" => &[LayoutF32(45), LayoutF32(49), LayoutF32(53), LayoutF32(57)],
        "padding-horizontal" | "paddingHorizontal" => &[LayoutF32(49), LayoutF32(57)],
        "padding-vertical" | "paddingVertical" => &[LayoutF32(45), LayoutF32(53)],
        "margin" => &[LayoutF32(61), LayoutF32(65), LayoutF32(69), LayoutF32(73)],
        "background" | "background-color" | "backgroundColor" => &[Color(0)],
        "color" => &[Color(4)],
        "border-color" | "borderColor" => &[Color(8)],
        "border-width" | "borderWidth" => &[StyleF32(12)],
        "border-radius" | "borderRadius" => &[StyleF32(16)],
        "opacity" => &[StyleF32(20)],
        "font-size" | "fontSize" => &[StyleF32(24)],
        _ => return None,
    })
}

/// Result of compiling one `style:` literal.
#[derive(Default)]
pub struct CompiledStyle {
    pub layout: LayoutProps,
    pub style: StyleProps,
    /// Static non-ABI declarations forwarded as raw props (`font-weight`, `text-align`, …).
    pub raw: Vec<(&'static str, String)>,
    /// Interpolated raw declarations: `(canonical key, segments)`.
    pub raw_dyn: Vec<(&'static str, Vec<Seg>)>,
    /// Field writes of interpolated declarations (`__s` is the `StylePatch`).
    pub writes: Vec<TokenStream>,
    pub dyn_layout: bool,
    pub dyn_style: bool,
}

pub fn compile_style(lit: &LitStr, out: &mut CompiledStyle) -> syn::Result<()> {
    let value = lit.value();
    for decl in value.split(';') {
        let Some((k, v)) = decl.split_once(':') else { continue };
        let (k, v) = (k.trim(), v.trim());
        if k.is_empty() || v.is_empty() {
            continue;
        }
        if !v.contains('{') {
            // The whole-`style` entry point of the runtime parser, one declaration at a time.
            apply_typed_attr_with_raw(&mut out.layout, &mut out.style, "style", &format!("{k}: {v}"), |rk, rv| {
                out.raw.push((canonical_raw_style_key(rk).unwrap_or("style"), rv.to_owned()));
            });
            continue;
        }
        let segs = interpolate(&LitStr::new(v, lit.span()))?;
        if let Some(c) = canonical_raw_style_key(k) {
            out.raw_dyn.push((c, segs));
            continue;
        }
        let fields = dynamic_fields(k)
            .ok_or_else(|| syn::Error::new(lit.span(), format!("`{k}` cannot be interpolated (static values only)")))?;
        let (expr, unit) = match segs.as_slice() {
            [Seg::Expr(e)] => (e.clone(), ""),
            [Seg::Expr(e), Seg::Lit(u)] if u == "px" || u == "%" => (e.clone(), u.as_str()),
            _ => {
                return Err(syn::Error::new(lit.span(), format!("`{k}: {v}`: use `{{value}}`, `{{value}}px` or `{{value}}%`")));
            }
        };
        out.writes.push(field_writes(fields, &expr, unit));
        for f in fields {
            if f.is_layout() {
                out.dyn_layout = true;
            } else {
                out.dyn_style = true;
            }
        }
    }
    Ok(())
}

fn field_writes(fields: &[Field], e: &Expr, unit: &str) -> TokenStream {
    // Evaluate once, then write every field the shorthand covers.
    let writes = fields.iter().map(|f| match *f {
        Field::Dim(o) => {
            let tag: u8 = if unit == "%" { 2 } else { 1 };
            quote!(__s.dim(#o, #tag, __v);)
        }
        Field::LayoutF32(o) => quote!(__s.layout_f32(#o, __v);),
        Field::StyleF32(o) => quote!(__s.style_f32(#o, __v);),
        Field::Color(o) => quote!(__s.color(#o, __v);),
    });
    quote!({ let __v = #e; #(#writes)* })
}

/// Encoded `SetLayout` payload (77 bytes).
pub fn layout_payload(l: &LayoutProps) -> Vec<u8> {
    let mut b = CommandBufferBuilder::with_capacity(0, 0, 128);
    b.set_layout(0, l);
    b.into_bytes()[nve_abi::codec::HEADER_SIZE + 5..].to_vec()
}

/// Encoded `SetStyle` payload (32 bytes).
pub fn style_payload(s: &StyleProps) -> Vec<u8> {
    let mut b = CommandBufferBuilder::with_capacity(0, 0, 64);
    b.set_style(0, s);
    b.into_bytes()[nve_abi::codec::HEADER_SIZE + 5..].to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;
    use nve_components::apply_typed_attr;

    /// Every dynamic field offset must be exactly the bytes the runtime parser + encoder change.
    #[test]
    fn dynamic_field_offsets_match_the_abi_encoder() {
        let keys = [
            "width", "height", "min-width", "min-height", "max-width", "max-height", "flex", "flex-shrink", "gap", "padding",
            "padding-horizontal", "padding-vertical", "margin", "background-color", "color", "border-color", "border-width",
            "border-radius", "opacity", "font-size",
        ];
        for key in keys {
            let fields = dynamic_fields(key).unwrap();
            let (base_l, base_s) = (layout_payload(&LayoutProps::default()), style_payload(&StyleProps::default()));
            let mut l = LayoutProps::default();
            let mut s = StyleProps::default();
            let value = if fields.iter().any(|f| matches!(f, Field::Color(_))) { "#123456" } else { "0.5" };
            assert!(apply_typed_attr(&mut l, &mut s, key, value), "{key}");
            let (pl, ps) = (layout_payload(&l), style_payload(&s));
            let changed = |a: &[u8], b: &[u8]| (0..a.len()).filter(|&i| a[i] != b[i]).collect::<Vec<_>>();
            let mut want_l = Vec::new();
            let mut want_s = Vec::new();
            for f in fields {
                match *f {
                    // Dimension: tag byte + f32; Points(0.5) changes tag and value bytes.
                    Field::Dim(o) => want_l.extend(o..o + 5),
                    Field::LayoutF32(o) => want_l.extend(o..o + 4),
                    Field::StyleF32(o) | Field::Color(o) => want_s.extend(o..o + 4),
                }
            }
            let got_l = changed(&base_l, &pl);
            let got_s = changed(&base_s, &ps);
            assert!(got_l.iter().all(|i| want_l.contains(i)) && !want_l.is_empty() == !got_l.is_empty(), "{key} layout {got_l:?} vs {want_l:?}");
            assert!(got_s.iter().all(|i| want_s.contains(i)) && !want_s.is_empty() == !got_s.is_empty(), "{key} style {got_s:?} vs {want_s:?}");
        }
    }

    #[test]
    fn static_styles_parse_at_compile_time_and_forward_raw_keys() {
        let lit = LitStr::new("width: 100%; padding: 24px; background-color: #0f172a; font-weight: 700;", proc_macro2::Span::call_site());
        let mut c = CompiledStyle::default();
        compile_style(&lit, &mut c).unwrap();
        assert_eq!(c.layout.width, nve_abi::Dimension::Percent(100.0));
        assert_eq!(c.layout.padding, nve_abi::EdgeInsets::all(24.0));
        assert_eq!(c.style.background, nve_abi::ColorRgba::rgb(15, 23, 42));
        assert_eq!(c.raw, vec![("font-weight", "700".to_owned())]);
        assert!(c.writes.is_empty());
    }

    #[test]
    fn rejects_unsupported_dynamic_declarations() {
        for bad in ["flex-direction: {d};", "width: {a}{b};", "z-index: {z};", "width: {w}em;"] {
            let mut c = CompiledStyle::default();
            assert!(compile_style(&LitStr::new(bad, proc_macro2::Span::call_site()), &mut c).is_err(), "{bad}");
        }
    }
}
