//! Code generation for pre-compiled shader marker structs, target constants, dependency tracking,
//! and reflection-generated typed uniform builders.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Component, Path, PathBuf};

use nativeview_shader::{ShaderLanguage, ShaderSource};
use nativeview_shader_compiler::{CompiledShader, UniformField, UniformFieldKind};
use nativeview_store::FlatResource;
use proc_macro2::{Literal, Span, TokenStream};
use quote::{format_ident, quote};
use syn::Ident;

use crate::parse::ShaderDecl;

const RESERVED_BUILDER_METHODS: &[&str] = &[
    "time_s",
    "animate",
    "clip_to_bounds",
    "paused",
    "into_view",
];

const NON_RAW_RUST_KEYWORDS: &[&str] = &["self", "Self", "super", "crate", "_"];

const RAWABLE_RUST_KEYWORDS: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "dyn", "else", "enum", "extern", "false",
    "fn", "for", "gen", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub",
    "ref", "return", "static", "struct", "trait", "true", "try", "type", "unsafe", "use", "where",
    "while", "abstract", "become", "box", "do", "final", "macro", "override", "priv", "typeof",
    "unsized", "virtual", "yield",
];

/// Emits the marker struct, pre-compiled target constants, `source()`, `view()`, typed uniform
/// builder, and `include_bytes!` dependency markers for `compiled`.
pub(crate) fn generate_shader_module(
    decl: &ShaderDecl,
    compiled: &CompiledShader,
    dependencies: &[PathBuf],
    canon_manifest: Option<&Path>,
) -> syn::Result<TokenStream> {
    let attrs = &decl.attrs;
    let vis = &decl.vis;
    let struct_ident = &decl.ident;
    let builder_ident = format_ident!("{}Builder", struct_ident);

    let mut cfg_attrs = Vec::new();
    let mut allow_attrs = Vec::new();
    let mut expect_attrs = Vec::new();
    let mut deprecated_attrs = Vec::new();
    for attr in attrs {
        if attr.path().is_ident("cfg") {
            cfg_attrs.push(attr);
        } else if attr.path().is_ident("allow") {
            allow_attrs.push(attr);
        } else if attr.path().is_ident("expect") {
            expect_attrs.push(attr);
        } else if attr.path().is_ident("deprecated") {
            deprecated_attrs.push(attr);
        }
    }
    let allow_deprecated_internal = if deprecated_attrs.is_empty() {
        quote! {}
    } else {
        quote! { #[allow(deprecated)] }
    };

    let src = &compiled.source;
    let sksl_opt = src.for_language(ShaderLanguage::Sksl);
    let glsl_opt = src.for_language(ShaderLanguage::GlslEs300);
    let wgsl_opt = src.for_language(ShaderLanguage::Wgsl);
    let msl_opt = src.for_language(ShaderLanguage::Msl);
    let hlsl_opt = src.for_language(ShaderLanguage::Hlsl);
    let spirv_opt = src.spirv_words();

    let sksl_const = opt_str_tokens(sksl_opt);
    let glsl_const = opt_str_tokens(glsl_opt);
    let wgsl_const = opt_str_tokens(wgsl_opt);
    let msl_const = opt_str_tokens(msl_opt);
    let hlsl_const = opt_str_tokens(hlsl_opt);
    let spirv_const = opt_u32_slice_tokens(spirv_opt);

    let mut source_attachments = Vec::new();
    if sksl_opt.is_some() {
        source_attachments.push(quote! {
            if let ::core::option::Option::Some(s) = Self::SKSL {
                src = src.with_sksl(s);
            }
        });
    }
    if glsl_opt.is_some() {
        source_attachments.push(quote! {
            if let ::core::option::Option::Some(s) = Self::GLSL_ES300 {
                src = src.with_glsl_es300(s);
            }
        });
    }
    if wgsl_opt.is_some() {
        source_attachments.push(quote! {
            if let ::core::option::Option::Some(s) = Self::WGSL {
                src = src.with_wgsl(s);
            }
        });
    }
    if msl_opt.is_some() {
        source_attachments.push(quote! {
            if let ::core::option::Option::Some(s) = Self::MSL {
                src = src.with_msl(s);
            }
        });
    }
    if hlsl_opt.is_some() {
        source_attachments.push(quote! {
            if let ::core::option::Option::Some(s) = Self::HLSL {
                src = src.with_hlsl(s);
            }
        });
    }
    if spirv_opt.is_some() {
        source_attachments.push(quote! {
            if let ::core::option::Option::Some(w) = Self::SPIRV {
                src = src.with_spirv(w);
            }
        });
    }

    let (packed, packed_words) = packed_source_tokens(src, struct_ident.span())?;

    let entry_point = &compiled.reflection.entry_point;
    let std140_size_bytes = compiled.reflection.std140_size_bytes;

    let uniform_setters = generate_uniform_setters(&compiled.reflection.fields, struct_ident.span())?;

    let mut dep_includes = Vec::with_capacity(dependencies.len());
    for dep in dependencies {
        let include_expr = dep_include_tokens(dep, canon_manifest, struct_ident.span())?;
        dep_includes.push(quote! {
            const _: &[u8] = #include_expr;
        });
    }
    let dep_block = if dep_includes.is_empty() {
        quote! {}
    } else {
        quote! {
            #(#cfg_attrs)*
            const _: () = {
                #(#dep_includes)*
            };
        }
    };

    let builder_doc = format!(
        "Typed uniform builder for [`{struct_ident}`], generated from shader reflection."
    );
    let view_doc = format!(
        "Creates a typed [`{builder_ident}`] wrapping a pre-compiled [`::nativeview_shader::ShaderView`]."
    );

    Ok(quote! {
        #dep_block

        #(#attrs)*
        #[derive(::core::fmt::Debug, ::core::clone::Clone, ::core::marker::Copy, ::core::default::Default)]
        #vis struct #struct_ident;

        #(#cfg_attrs)*
        #(#allow_attrs)*
        #(#expect_attrs)*
        #(#deprecated_attrs)*
        #allow_deprecated_internal
        impl #struct_ident {
            /// Pre-compiled SkSL / AGSL fragment shader source, if enabled in `targets`.
            pub const SKSL: ::core::option::Option<&'static str> = #sksl_const;
            /// Pre-compiled GLSL ES 3.00 fragment shader source, if enabled in `targets`.
            pub const GLSL_ES300: ::core::option::Option<&'static str> = #glsl_const;
            /// Pre-compiled canonical WGSL fragment shader source, if enabled in `targets`.
            pub const WGSL: ::core::option::Option<&'static str> = #wgsl_const;
            /// Pre-compiled Metal Shading Language source, if enabled in `targets`.
            pub const MSL: ::core::option::Option<&'static str> = #msl_const;
            /// Pre-compiled HLSL fragment shader source, if enabled in `targets`.
            pub const HLSL: ::core::option::Option<&'static str> = #hlsl_const;
            /// Pre-compiled aligned 32-bit SPIR-V binary words, if enabled in `targets`.
            pub const SPIRV: ::core::option::Option<&'static [u32]> = #spirv_const;
            /// Reflected fragment entry point identifier.
            pub const ENTRY_POINT: &'static str = #entry_point;
            /// Reflected std140 uniform buffer size in bytes (`0` when no uniform block is declared).
            pub const STD140_SIZE_BYTES: u32 = #std140_size_bytes;

            /// Builds a [`::nativeview_shader::ShaderSource`] directly from the pre-compiled static
            /// target slices without runtime parsing or compilation.
            #[inline]
            pub fn source() -> ::nativeview_shader::ShaderSource {
                ::nativeview_shader::__static_shader_source!(#packed, #packed_words, {
                    let mut src = ::nativeview_shader::ShaderSource::new();
                    #(#source_attachments)*
                    src
                })
            }

            #[doc = #view_doc]
            #[inline]
            pub fn view() -> #builder_ident {
                #builder_ident {
                    inner: ::nativeview_shader::ShaderView::custom(Self::source()),
                }
            }
        }

        #(#cfg_attrs)*
        #(#allow_attrs)*
        #(#expect_attrs)*
        #(#deprecated_attrs)*
        #allow_deprecated_internal
        #[doc = #builder_doc]
        #[derive(::core::fmt::Debug, ::core::clone::Clone, ::core::cmp::PartialEq)]
        #vis struct #builder_ident {
            inner: ::nativeview_shader::ShaderView,
        }

        #(#cfg_attrs)*
        #(#allow_attrs)*
        #(#expect_attrs)*
        #(#deprecated_attrs)*
        #allow_deprecated_internal
        impl #builder_ident {
            #(#uniform_setters)*

            /// Sets `iTime` in seconds (non-finite values sanitize to `0.0`).
            #[inline]
            pub fn time_s(mut self, time_s: f32) -> Self {
                self.inner = self.inner.time_s(time_s);
                self
            }

            /// Enables or disables continuous animation.
            #[inline]
            pub fn animate(mut self, enabled: bool) -> Self {
                self.inner = self.inner.animate(enabled);
                self
            }

            /// Enables or disables bounds and border-radius clipping.
            #[inline]
            pub fn clip_to_bounds(mut self, enabled: bool) -> Self {
                self.inner = self.inner.clip_to_bounds(enabled);
                self
            }

            /// Pauses or resumes animation.
            #[inline]
            pub fn paused(mut self, enabled: bool) -> Self {
                self.inner = self.inner.paused(enabled);
                self
            }

            /// Consumes this typed builder and returns the underlying [`::nativeview_shader::ShaderView`].
            #[inline]
            pub fn into_view(self) -> ::nativeview_shader::ShaderView {
                self.inner
            }
        }

        #(#cfg_attrs)*
        #(#allow_attrs)*
        #allow_deprecated_internal
        impl ::core::convert::From<#builder_ident> for ::nativeview_shader::ShaderView {
            #[inline]
            fn from(builder: #builder_ident) -> Self {
                builder.inner
            }
        }
    })
}

fn dep_include_tokens(
    dep: &Path,
    canon_manifest: Option<&Path>,
    span: Span,
) -> syn::Result<TokenStream> {
    if let Some(manifest) = canon_manifest
        && let Ok(rel) = dep.strip_prefix(manifest)
    {
        let mut parts = Vec::new();
        for comp in rel.components() {
            match comp {
                Component::Normal(os) => {
                    let Some(seg) = os.to_str() else {
                        return Err(syn::Error::new(
                            span,
                            format!("non-UTF-8 shader dependency path `{}`", dep.display()),
                        ));
                    };
                    parts.push(seg);
                }
                Component::CurDir => {}
                _ => {
                    parts.clear();
                    break;
                }
            }
        }
        if !parts.is_empty() {
            let rel_unix = parts.join("/");
            return Ok(quote! {
                ::core::include_bytes!(::core::concat!(
                    ::core::env!("CARGO_MANIFEST_DIR"),
                    "/",
                    #rel_unix
                ))
            });
        }
    }

    let Some(raw) = dep.to_str() else {
        return Err(syn::Error::new(
            span,
            format!("non-UTF-8 shader dependency path `{}`", dep.display()),
        ));
    };
    let dep_str = strip_windows_verbatim_drive(raw);
    Ok(quote! { ::core::include_bytes!(#dep_str) })
}

use nativeview_shader_compiler::strip_windows_verbatim_drive;

/// The source as the zlib stream `ShaderSource::unpack` reads, and its length in words.
fn packed_source_tokens(source: &ShaderSource, span: Span) -> syn::Result<(Literal, usize)> {
    let mut words = Vec::new();
    if !source.write_words(&mut words) {
        return Err(syn::Error::new(span, "the compiled shader source is too large"));
    }
    let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    let packed = encoder
        .write_all(&bytes)
        .and_then(|()| encoder.finish())
        .map_err(|error| syn::Error::new(span, format!("could not pack the shader: {error}")))?;
    Ok((Literal::byte_string(&packed), words.len()))
}

fn opt_str_tokens(value: Option<&str>) -> TokenStream {
    match value {
        Some(s) => quote! { ::core::option::Option::Some(#s) },
        None => quote! { ::core::option::Option::None },
    }
}

fn opt_u32_slice_tokens(value: Option<&[u32]>) -> TokenStream {
    match value {
        Some(words) => quote! { ::core::option::Option::Some(&[#(#words),*]) },
        None => quote! { ::core::option::Option::None },
    }
}

fn generate_uniform_setters(fields: &[UniformField], span: Span) -> syn::Result<Vec<TokenStream>> {
    let mut used_methods: BTreeMap<String, String> = BTreeMap::new();
    for &reserved in RESERVED_BUILDER_METHODS {
        used_methods.insert(reserved.to_owned(), format!("built-in builder method `{reserved}`"));
    }

    let mut setters = Vec::new();
    for field in fields {
        if field.is_builtin {
            continue;
        }
        let raw_name = field.name.as_str();
        let snake = camel_to_snake(raw_name);
        register_method_name(&mut used_methods, &snake, raw_name, span)?;
        let method_ident = make_method_ident(&snake, raw_name, span)?;

        match field.kind {
            UniformFieldKind::Float => {
                let doc = format!("Sets the `{raw_name}` (`f32`) uniform.");
                setters.push(quote! {
                    #[doc = #doc]
                    #[inline]
                    pub fn #method_ident(mut self, value: f32) -> Self {
                        self.inner = self.inner.uniform_float(#raw_name, value);
                        self
                    }
                });
            }
            UniformFieldKind::Vec2 => {
                let doc = format!("Sets the `{raw_name}` (`vec2<f32>`) uniform.");
                setters.push(quote! {
                    #[doc = #doc]
                    #[inline]
                    pub fn #method_ident(mut self, value: [f32; 2]) -> Self {
                        self.inner = self.inner.uniform_vec2(#raw_name, value);
                        self
                    }
                });
            }
            UniformFieldKind::Vec3 => {
                let doc = format!("Sets the `{raw_name}` (`vec3<f32>`) uniform.");
                setters.push(quote! {
                    #[doc = #doc]
                    #[inline]
                    pub fn #method_ident(mut self, value: [f32; 3]) -> Self {
                        self.inner = self.inner.uniform_vec3(#raw_name, value);
                        self
                    }
                });
            }
            UniformFieldKind::Vec4 => {
                let color_snake = format!("{snake}_color");
                register_method_name(&mut used_methods, &color_snake, raw_name, span)?;
                let color_ident = make_method_ident(&color_snake, raw_name, span)?;

                let doc_vec4 = format!("Sets the `{raw_name}` (`vec4<f32>`) uniform.");
                let doc_color = format!(
                    "Sets the `{raw_name}` (`vec4<f32>`) uniform from an 8-bit sRGB [`::nativeview_shader::ColorRgba`]."
                );
                setters.push(quote! {
                    #[doc = #doc_vec4]
                    #[inline]
                    pub fn #method_ident(mut self, value: [f32; 4]) -> Self {
                        self.inner = self.inner.uniform_vec4(#raw_name, value);
                        self
                    }

                    #[doc = #doc_color]
                    #[inline]
                    pub fn #color_ident(mut self, value: ::nativeview_shader::ColorRgba) -> Self {
                        self.inner = self.inner.uniform_color(#raw_name, value);
                        self
                    }
                });
            }
            UniformFieldKind::Int => {
                let doc = format!("Sets the `{raw_name}` (`i32`) uniform.");
                setters.push(quote! {
                    #[doc = #doc]
                    #[inline]
                    pub fn #method_ident(mut self, value: i32) -> Self {
                        self.inner = self.inner.uniform_int(#raw_name, value);
                        self
                    }
                });
            }
            UniformFieldKind::Uint => {
                let doc = format!(
                    "Sets the `{raw_name}` (`u32`) uniform.\n\n\
                     Stored as a bit-preserving two's-complement [`::nativeview_shader::ShaderUniformValue::Int`]; \
                     `u32` uniforms are not supported on SkSL ES2 targets."
                );
                setters.push(quote! {
                    #[doc = #doc]
                    #[inline]
                    pub fn #method_ident(mut self, value: u32) -> Self {
                        self.inner = self.inner.uniform_int(#raw_name, value.cast_signed());
                        self
                    }
                });
            }
        }
    }

    Ok(setters)
}

fn register_method_name(
    used: &mut BTreeMap<String, String>,
    method: &str,
    uniform_name: &str,
    span: Span,
) -> syn::Result<()> {
    if let Some(existing) = used.get(method) {
        return Err(syn::Error::new(
            span,
            format!(
                "uniform `{uniform_name}` generates setter `{method}`, which collides with {existing}"
            ),
        ));
    }
    used.insert(method.to_owned(), format!("uniform `{uniform_name}`"));
    Ok(())
}

fn make_method_ident(snake: &str, uniform_name: &str, span: Span) -> syn::Result<Ident> {
    if snake.is_empty() || NON_RAW_RUST_KEYWORDS.contains(&snake) {
        return Err(syn::Error::new(
            span,
            format!(
                "uniform `{uniform_name}` maps to invalid Rust method identifier `{snake}`"
            ),
        ));
    }
    if RAWABLE_RUST_KEYWORDS.contains(&snake) {
        return Ok(Ident::new_raw(snake, span));
    }
    syn::parse_str::<Ident>(snake).map_err(|_| {
        syn::Error::new(
            span,
            format!("uniform `{uniform_name}` maps to invalid Rust method identifier `{snake}`"),
        )
    })
}

/// Converts a camelCase or PascalCase WGSL uniform identifier to Rust `snake_case`.
pub(crate) fn camel_to_snake(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut out = String::with_capacity(name.len() + 4);
    for (idx, &ch) in chars.iter().enumerate() {
        if ch.is_ascii_uppercase() {
            let prev = idx.checked_sub(1).and_then(|i| chars.get(i).copied());
            let next = chars.get(idx + 1).copied();
            let needs_sep = !out.is_empty()
                && !out.ends_with('_')
                && prev.is_some_and(|p| {
                    p.is_ascii_lowercase()
                        || p.is_ascii_digit()
                        || (p.is_ascii_uppercase() && next.is_some_and(|n| n.is_ascii_lowercase()))
                });
            if needs_sep {
                out.push('_');
            }
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use nativeview_shader_compiler::{CompileOptions, compile_wesl_file};
    use quote::quote;

    use super::{camel_to_snake, generate_shader_module};
    use crate::parse::ShaderDecl;

    #[test]
    fn camel_to_snake_handles_standard_and_acronym_uniform_names() {
        assert_eq!(camel_to_snake("uColorA"), "u_color_a");
        assert_eq!(camel_to_snake("uSpeed"), "u_speed");
        assert_eq!(camel_to_snake("uCenter"), "u_center");
        assert_eq!(camel_to_snake("uTint"), "u_tint");
        assert_eq!(camel_to_snake("uRGBColor"), "u_rgb_color");
        assert_eq!(camel_to_snake("colorRGBA"), "color_rgba");
        assert_eq!(camel_to_snake("uVec2"), "u_vec2");
        assert_eq!(camel_to_snake("already_snake"), "already_snake");
        assert_eq!(camel_to_snake("PascalCaseName"), "pascal_case_name");
        assert_eq!(camel_to_snake("_pad0"), "_pad0");
    }

    #[test]
    fn generate_shader_module_emits_manifest_relative_include_bytes_for_every_transitive_wesl_dep() {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let canon_manifest = std::fs::canonicalize(&manifest_dir).expect("canon manifest");
        let root = canon_manifest.join("tests").join("shaders");
        let entry = root.join("aurora.wesl");

        let mut opts = CompileOptions::default();
        opts.features.insert("vivid".to_owned(), true);
        let out = compile_wesl_file(&entry, &root, &opts).expect("compile aurora.wesl");
        assert!(
            out.dependencies.len() >= 3,
            "expected aurora.wesl + transitive palette & wave imports, got {:?}",
            out.dependencies
        );

        let decl: ShaderDecl = syn::parse2(quote! {
            #[cfg(test)]
            #[allow(dead_code)]
            pub struct TestAurora;
        })
        .expect("parse decl");
        let tokens =
            generate_shader_module(&decl, &out.compiled, &out.dependencies, Some(&canon_manifest))
                .expect("generate module");
        let rendered = tokens.to_string();

        assert!(rendered.contains("include_bytes"));
        assert!(rendered.contains("CARGO_MANIFEST_DIR"));
        assert!(
            !rendered.contains(r"\\?\"),
            "must never emit Windows verbatim prefix: {rendered}"
        );
        for expected_rel in [
            "tests/shaders/aurora.wesl",
            "tests/shaders/palette/colors.wesl",
            "tests/shaders/math/waves.wesl",
        ] {
            assert!(
                rendered.contains(expected_rel),
                "generated tokens missing manifest-relative include_bytes! for `{expected_rel}`:\n{rendered}"
            );
        }
    }
}
