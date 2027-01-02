//! Lower the ordered writes of one slot once, preserving the storage tier and cache key
//! of every selection. A selection is one bit, so a slot can have any number of writes.

mod builder;

use nativeview_style_syntax::{ParsedClass, hash_style_key, iter_whitespace_tokens, parse_classes};
use proc_macro2::{Span, TokenStream};
use quote::{quote, quote_spanned};

use super::static_check::{is_pure_semantic_classes, is_static_classes};
use super::{ClassifiedVariants, classify_all, const_pack, emit_class_statements};

/// One class literal, parsed.
pub(super) struct Layer {
    mask: u64,
    pub(super) classes: Vec<ParsedClass>,
    pub(super) classified: Vec<ClassifiedVariants>,
    normalized: String,
    pub(super) span: Span,
}

/// Compile a slot into local builder definitions and one spec expression per combination.
/// Bit `i` of a literal's mask selects it for expression `i`. The masks must use at most
/// 64 combinations. Literal order is the write order, including for recorded origins.
pub fn compile_tw_variants(
    literals: &[(&syn::LitStr, u64)],
    count: usize,
    records: bool,
) -> syn::Result<(TokenStream, Vec<TokenStream>)> {
    if !(1..=u64::BITS as usize).contains(&count) {
        return Err(syn::Error::new(
            Span::call_site(),
            "expected between 1 and 64 slot combinations",
        ));
    }
    let mut layers = Vec::new();
    for &(lit, mask) in literals {
        let (raw, span) = (lit.value(), lit.span());
        let classes = parse_classes(&raw)
            .map_err(|err| syn::Error::new(span, err.to_string()))?
            .classes;
        if !classes.is_empty() {
            let classified = classify_all(&classes, span)?;
            layers.push(Layer {
                mask,
                classes,
                classified,
                normalized: normalize_class_string(&raw),
                span,
            });
        }
    }

    let mut specs = vec![TokenStream::new(); count];
    let mut packed = 0;
    let mut themed = 0;
    for (i, spec) in specs.iter_mut().enumerate() {
        let bit = 1u64 << i;
        let active: Vec<_> = layers.iter().filter(|l| l.mask & bit != 0).collect();
        let all = |check: fn(&[ParsedClass], &[ClassifiedVariants]) -> bool| {
            active.iter().all(|l| check(&l.classes, &l.classified))
        };
        if active.is_empty() {
            *spec = quote! { ::nativeview_style::StyleSpec::Empty };
        } else if all(const_pack::can_const_pack_classes) {
            *spec = const_pack::emit_const_packed_spec(&active, records)?;
        } else if all(is_static_classes) {
            packed |= bit;
        } else {
            themed |= bit;
        }
    }
    let mut builders = TokenStream::new();
    for (is_static, group) in [(true, packed), (false, themed)] {
        if group == 0 {
            continue;
        }
        let build = builder::emit(&layers, is_static, records, group, &mut builders)?;
        for (i, spec) in specs.iter_mut().enumerate() {
            let bit = 1u64 << i;
            if group & bit == 0 {
                continue;
            }
            let value = build(bit);
            if is_static {
                *spec = quote! {{
                    static __NV_STATIC_STYLE: ::std::sync::OnceLock<
                        ::std::sync::Arc<::nativeview_style::PackedStyle>,
                    > = ::std::sync::OnceLock::new();
                    ::nativeview_style::StyleSpec::Packed(::core::clone::Clone::clone(
                        __NV_STATIC_STYLE.get_or_init(|| ::nativeview_style::PackedStyle::new_arc(#value)),
                    ))
                }};
            } else {
                let active: Vec<_> = layers.iter().filter(|l| l.mask & bit != 0).collect();
                let ctor = if active.iter().all(|l| {
                    is_static_classes(&l.classes, &l.classified)
                        || is_pure_semantic_classes(&l.classes, &l.classified)
                }) {
                    quote! { ::nativeview_style::StyleSpec::semantic }
                } else {
                    quote! { ::nativeview_style::StyleSpec::themed }
                };
                let id = style_key(&active, records);
                *spec = quote! { #ctor(#id, |__nv_theme, __nv_env| #value) };
            }
        }
    }
    Ok((builders, specs))
}

impl Layer {
    fn statements(&self, is_static: bool, records: bool) -> syn::Result<TokenStream> {
        let body = emit_class_statements(&self.classes, &self.classified, !is_static, self.span)?;
        Ok(if records {
            let place = quote_spanned! { self.span => ::core::panic::Location::caller() };
            if is_static {
                quote! {
                    __nv_style = __nv_style.record_at(#place, |mut __nv_style| { #body __nv_style });
                }
            } else {
                quote! {
                    __nv_style = __nv_style.write_at(
                        #place,
                        __nv_theme,
                        __nv_env,
                        |mut __nv_style, __nv_theme, __nv_env| { #body __nv_style },
                    );
                }
            }
        } else {
            body
        })
    }
}

/// Cache key of a resolver. Equal class text shares one cache entry, except where every literal
/// keeps its own place.
fn style_key(layers: &[&Layer], records: bool) -> u64 {
    let mut key = String::new();
    for (i, layer) in layers.iter().enumerate() {
        if i > 0 {
            key.push('\x1f');
        }
        key.push_str(&layer.normalized);
        if records {
            key.push_str(&format!("\x1e{:?}", layer.span));
        }
    }
    if records {
        key.push_str(&format!(
            "\x1e{}",
            std::env::var("CARGO_CRATE_NAME").unwrap_or_default()
        ));
    }
    hash_style_key(&key)
}

/// Normalizes whitespace runs so equivalent class strings hash to the same `xxh64` cache key.
fn normalize_class_string(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for (idx, (tok, _)) in iter_whitespace_tokens(raw).enumerate() {
        if idx > 0 {
            out.push(' ');
        }
        out.push_str(tok);
    }
    out
}
