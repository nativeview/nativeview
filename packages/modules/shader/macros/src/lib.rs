//! Compile-time `shader!` and `include_shader!` proc-macros for Native View Engine.
//!
//! Compiles inline WGSL/WESL or multi-file WESL fragment shaders at build time via
//! `nativeview-shader-compiler` into pre-compiled 6-target `nativeview_shader::ShaderSource`
//! bundles with reflection-generated typed uniform builders and zero runtime compilation overhead.

#![warn(missing_docs)]

mod codegen;
mod parse;

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use nativeview_shader_compiler::{compile_wesl_file, compile_wesl_virtual, compile_wgsl};
use proc_macro::TokenStream;
use proc_macro2::Span;
use syn::parse_macro_input;

use crate::codegen::generate_shader_module;
use crate::parse::{IncludeShaderInput, ShaderInput};

/// Compiles an inline WGSL or WESL fragment shader at compile time.
///
/// Generates a zero-sized marker struct with pre-compiled static target constants (`SKSL`,
/// `GLSL_ES300`, `WGSL`, `MSL`, `HLSL`, `SPIRV`), `source()`, `view()`, and a reflection-generated
/// typed `<Name>Builder`.
///
/// # Example
///
/// ```rust,ignore
/// use nativeview_shader_macros::shader;
///
/// shader! {
///     pub struct PlasmaShader;
///     source = r#"
///         struct Uniforms { iResolution: vec2<f32>, iTime: f32, uSpeed: f32 };
///         @group(0) @binding(0) var<uniform> u: Uniforms;
///         @fragment fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
///             let uv = pos.xy / max(u.iResolution, vec2<f32>(1.0));
///             return vec4<f32>(uv, 0.5 + 0.5 * sin(u.iTime * u.uSpeed), 1.0);
///         }
///     "#;
///     targets = [sksl, glsl_es300, wgsl, msl, hlsl, spirv];
///     features = [high_quality = true];
/// }
/// ```
#[proc_macro]
pub fn shader(input: TokenStream) -> TokenStream {
    let parsed = parse_macro_input!(input as ShaderInput);
    match expand_inline_shader(parsed) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

/// Compiles a filesystem-backed WGSL/WESL fragment shader with automatic multi-file import
/// resolution and Cargo dependency tracking.
///
/// Resolves `path` (and optional `root`, defaulting to `path`'s parent directory) relative to
/// `CARGO_MANIFEST_DIR`, links all WESL imports via `nativeview_shader_compiler::compile_wesl_file`,
/// emits `include_bytes!` markers for every resolved dependency file so Cargo tracks rebuilds, and
/// generates the same pre-compiled target constants and typed `<Name>Builder` as [`shader!`].
#[proc_macro]
pub fn include_shader(input: TokenStream) -> TokenStream {
    let parsed = parse_macro_input!(input as IncludeShaderInput);
    match expand_include_shader(parsed) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

fn expand_inline_shader(input: ShaderInput) -> syn::Result<proc_macro2::TokenStream> {
    let source_text = input.source.value();
    let needs_wesl = needs_wesl_preprocessing(&source_text, !input.options.features.is_empty());

    let compiled = if needs_wesl {
        let mut modules = BTreeMap::new();
        modules.insert("package::main".to_owned(), source_text);
        compile_wesl_virtual("package::main", &modules, &input.options)
    } else {
        compile_wgsl(&source_text, &input.options)
    }
    .map_err(|err| syn::Error::new(input.source.span(), err.to_string()))?;

    generate_shader_module(&input.decl, &compiled, &[], None)
}

fn needs_wesl_preprocessing(src: &str, has_features: bool) -> bool {
    if has_features {
        return true;
    }
    let stripped = strip_wgsl_comments(src);
    has_wesl_if_attr(&stripped) || has_wesl_import_stmt(&stripped)
}

/// Strips WGSL `//` line comments and nested `/* ... */` block comments while preserving line
/// breaks and replacing block comments with a separating space.
fn strip_wgsl_comments(src: &str) -> String {
    let bytes = src.as_bytes();
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    let mut block_depth: usize = 0;

    while i < bytes.len() {
        if block_depth > 0 {
            if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                block_depth += 1;
                i += 2;
            } else if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                block_depth -= 1;
                i += 2;
                if block_depth == 0 {
                    out.push(' ');
                }
            } else {
                if bytes[i] == b'\n' {
                    out.push('\n');
                }
                i += 1;
            }
        } else if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
        } else if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            block_depth = 1;
            i += 2;
        } else {
            let Some(ch) = src[i..].chars().next() else {
                break;
            };
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

/// Detects WESL `@if(...)` conditional attributes, permitting optional whitespace between `@`,
/// `if`, and `(`.
fn has_wesl_if_attr(stripped: &str) -> bool {
    let bytes = stripped.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'@' {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if bytes[j..].starts_with(b"if") {
                let mut k = j + 2;
                while k < bytes.len() && bytes[k].is_ascii_whitespace() {
                    k += 1;
                }
                if bytes.get(k) == Some(&b'(') {
                    return true;
                }
            }
        }
        i += 1;
    }
    false
}

fn has_wesl_import_stmt(src: &str) -> bool {
    src.lines().any(|line| {
        let trimmed = line.trim_start();
        trimmed.starts_with("import")
            && trimmed
                .as_bytes()
                .get(6)
                .is_some_and(u8::is_ascii_whitespace)
    })
}

fn expand_include_shader(input: IncludeShaderInput) -> syn::Result<proc_macro2::TokenStream> {
    let manifest_raw = std::env::var("CARGO_MANIFEST_DIR").map_err(|_| {
        syn::Error::new(
            input.path.span(),
            "CARGO_MANIFEST_DIR environment variable is not set",
        )
    })?;
    let manifest_dir = PathBuf::from(&manifest_raw);
    let canon_manifest = std::fs::canonicalize(&manifest_dir).map_err(|err| {
        syn::Error::new(
            input.path.span(),
            format!("cannot canonicalize CARGO_MANIFEST_DIR: {err}"),
        )
    })?;

    let rel_entry = input.path.value();
    let entry_candidate = resolve_manifest_rel_path(
        &manifest_dir,
        &rel_entry,
        input.path.span(),
        "shader `path`",
    )?;
    if !entry_candidate.is_file() {
        return Err(syn::Error::new(
            input.path.span(),
            format!(
                "shader file `{rel_entry}` not found relative to crate manifest directory"
            ),
        ));
    }
    let canon_entry = std::fs::canonicalize(&entry_candidate).map_err(|err| {
        syn::Error::new(
            input.path.span(),
            format!("cannot resolve shader file `{rel_entry}`: {err}"),
        )
    })?;
    if !canon_entry.starts_with(&canon_manifest) {
        return Err(syn::Error::new(
            input.path.span(),
            format!("shader `path` `{rel_entry}` escapes crate manifest directory"),
        ));
    }

    let (canon_root, root_span) = if let Some(root_lit) = &input.root {
        let rel_root = root_lit.value();
        let root_candidate = resolve_manifest_rel_path(
            &manifest_dir,
            &rel_root,
            root_lit.span(),
            "shader `root`",
        )?;
        if !root_candidate.is_dir() {
            return Err(syn::Error::new(
                root_lit.span(),
                format!(
                    "shader root directory `{rel_root}` not found relative to crate manifest directory"
                ),
            ));
        }
        let canon = std::fs::canonicalize(&root_candidate).map_err(|err| {
            syn::Error::new(
                root_lit.span(),
                format!("cannot resolve shader root `{rel_root}`: {err}"),
            )
        })?;
        if !canon.starts_with(&canon_manifest) {
            return Err(syn::Error::new(
                root_lit.span(),
                format!("shader `root` `{rel_root}` escapes crate manifest directory"),
            ));
        }
        (canon, root_lit.span())
    } else {
        let parent = canon_entry
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| canon_manifest.clone());
        (parent, input.path.span())
    };

    if !canon_entry.starts_with(&canon_root) {
        return Err(syn::Error::new(
            root_span,
            format!("shader `path` `{rel_entry}` is outside the configured shader `root`"),
        ));
    }

    let out = compile_wesl_file(&canon_entry, &canon_root, &input.options).map_err(|err| {
        let sanitized = sanitize_manifest_paths(&err.to_string(), &manifest_dir, &canon_manifest);
        syn::Error::new(input.path.span(), sanitized)
    })?;

    generate_shader_module(&input.decl, &out.compiled, &out.dependencies, Some(&canon_manifest))
}

fn resolve_manifest_rel_path(
    manifest_dir: &Path,
    raw: &str,
    span: Span,
    label: &str,
) -> syn::Result<PathBuf> {
    if raw.trim().is_empty() {
        return Err(syn::Error::new(span, format!("{label} cannot be empty")));
    }
    let rel = Path::new(raw);
    if rel.is_absolute() {
        return Err(syn::Error::new(
            span,
            format!("{label} `{raw}` must be relative to CARGO_MANIFEST_DIR"),
        ));
    }
    let mut depth: isize = 0;
    for comp in rel.components() {
        match comp {
            Component::Normal(_) => depth += 1,
            Component::CurDir => {}
            Component::ParentDir => {
                depth -= 1;
                if depth < 0 {
                    return Err(syn::Error::new(
                        span,
                        format!("{label} `{raw}` must not traverse outside CARGO_MANIFEST_DIR"),
                    ));
                }
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(syn::Error::new(
                    span,
                    format!("{label} `{raw}` must be relative to CARGO_MANIFEST_DIR"),
                ));
            }
        }
    }
    Ok(manifest_dir.join(rel))
}

fn sanitize_manifest_paths(msg: &str, manifest_dir: &Path, canon_manifest: &Path) -> String {
    let mut out = msg.to_owned();
    for base in [canon_manifest, manifest_dir] {
        let base_str = base.to_string_lossy();
        if !base_str.is_empty() {
            let with_slash = format!("{base_str}/");
            let with_backslash = format!("{base_str}\\");
            out = out.replace(&with_slash, "");
            out = out.replace(&with_backslash, "");
            out = out.replace(base_str.as_ref(), "<manifest>");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{needs_wesl_preprocessing, strip_wgsl_comments};

    #[test]
    fn strip_wgsl_comments_handles_line_and_nested_block_comments() {
        let src = r#"
// @if(disabled_in_line_comment)
/* outer /* nested @if(also_comment) */ import ignored::mod; */
@fragment fn fs_main() -> @location(0) vec4<f32> { return vec4<f32>(1.0); }
"#;
        let stripped = strip_wgsl_comments(src);
        assert!(!stripped.contains("disabled_in_line_comment"));
        assert!(!stripped.contains("also_comment"));
        assert!(!stripped.contains("ignored::mod"));
        assert!(stripped.contains("@fragment fn fs_main"));
    }

    #[test]
    fn wesl_detection_ignores_comments_and_handles_whitespace_in_if_attr() {
        assert!(!needs_wesl_preprocessing(
            "// @if(foo)\n/* /* @if(bar) */ import a::b; */\n@fragment fn fs_main() {}",
            false
        ));
        assert!(!needs_wesl_preprocessing(
            "@if_not_wesl\n@fragment fn fs_main() {}",
            false
        ));
        assert!(needs_wesl_preprocessing("@if(foo)\nfn f() {}", false));
        assert!(needs_wesl_preprocessing("@ if (foo)\nfn f() {}", false));
        assert!(needs_wesl_preprocessing("@/*c*/if(foo)\nfn f() {}", false));
        assert!(needs_wesl_preprocessing("/* header */ import pkg::foo;\n", false));
        assert!(needs_wesl_preprocessing("@fragment fn fs_main() {}", true));
    }
}
