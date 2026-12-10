//! Macro input syntax parsing for `shader!` and `include_shader!`.

use std::collections::BTreeMap;

use nativeview_shader_compiler::{CompileOptions, TargetMask};
use syn::ext::IdentExt;
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{Attribute, Ident, LitBool, LitStr, Token, Visibility, bracketed};

/// Common struct declaration header parsed by both `shader!` and `include_shader!`.
pub(crate) struct ShaderDecl {
    pub(crate) attrs: Vec<Attribute>,
    pub(crate) vis: Visibility,
    pub(crate) ident: Ident,
}

impl Parse for ShaderDecl {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let attrs = input.call(Attribute::parse_outer)?;
        let vis: Visibility = input.parse()?;
        let _struct_token: Token![struct] = input.parse()?;
        let ident: Ident = input.parse()?;
        let _semi: Token![;] = input.parse()?;
        Ok(Self { attrs, vis, ident })
    }
}

/// Parsed invocation of `shader! { ... }`.
pub(crate) struct ShaderInput {
    pub(crate) decl: ShaderDecl,
    pub(crate) source: LitStr,
    pub(crate) options: CompileOptions,
}

impl Parse for ShaderInput {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let decl: ShaderDecl = input.parse()?;
        let mut source: Option<LitStr> = None;
        let mut targets: Option<TargetMask> = None;
        let mut features: Option<BTreeMap<String, bool>> = None;

        while !input.is_empty() {
            let key: Ident = input.parse()?;
            let _eq: Token![=] = input.parse()?;
            match key.to_string().as_str() {
                "source" => {
                    if source.is_some() {
                        return Err(syn::Error::new(key.span(), "duplicate `source` field"));
                    }
                    source = Some(input.parse()?);
                }
                "targets" => {
                    if targets.is_some() {
                        return Err(syn::Error::new(key.span(), "duplicate `targets` field"));
                    }
                    targets = Some(parse_target_list(input)?);
                }
                "features" => {
                    if features.is_some() {
                        return Err(syn::Error::new(key.span(), "duplicate `features` field"));
                    }
                    features = Some(parse_feature_list(input)?);
                }
                other => {
                    return Err(syn::Error::new(
                        key.span(),
                        format!(
                            "unknown `shader!` field `{other}`; expected `source`, `targets`, or `features`"
                        ),
                    ));
                }
            }
            if !input.is_empty() {
                let _semi: Token![;] = input.parse()?;
            }
        }

        let source = source.ok_or_else(|| {
            syn::Error::new(
                decl.ident.span(),
                "missing required `source = \"...\";` field in `shader!`",
            )
        })?;

        let options = CompileOptions {
            targets: targets.unwrap_or(TargetMask::ALL),
            features: features.unwrap_or_default(),
        };

        Ok(Self {
            decl,
            source,
            options,
        })
    }
}

/// Parsed invocation of `include_shader! { ... }`.
pub(crate) struct IncludeShaderInput {
    pub(crate) decl: ShaderDecl,
    pub(crate) path: LitStr,
    pub(crate) root: Option<LitStr>,
    pub(crate) options: CompileOptions,
}

impl Parse for IncludeShaderInput {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let decl: ShaderDecl = input.parse()?;
        let mut path: Option<LitStr> = None;
        let mut root: Option<LitStr> = None;
        let mut targets: Option<TargetMask> = None;
        let mut features: Option<BTreeMap<String, bool>> = None;

        while !input.is_empty() {
            let key: Ident = input.parse()?;
            let _eq: Token![=] = input.parse()?;
            match key.to_string().as_str() {
                "path" => {
                    if path.is_some() {
                        return Err(syn::Error::new(key.span(), "duplicate `path` field"));
                    }
                    path = Some(input.parse()?);
                }
                "root" => {
                    if root.is_some() {
                        return Err(syn::Error::new(key.span(), "duplicate `root` field"));
                    }
                    root = Some(input.parse()?);
                }
                "targets" => {
                    if targets.is_some() {
                        return Err(syn::Error::new(key.span(), "duplicate `targets` field"));
                    }
                    targets = Some(parse_target_list(input)?);
                }
                "features" => {
                    if features.is_some() {
                        return Err(syn::Error::new(key.span(), "duplicate `features` field"));
                    }
                    features = Some(parse_feature_list(input)?);
                }
                other => {
                    return Err(syn::Error::new(
                        key.span(),
                        format!(
                            "unknown `include_shader!` field `{other}`; expected `path`, `root`, `targets`, or `features`"
                        ),
                    ));
                }
            }
            if !input.is_empty() {
                let _semi: Token![;] = input.parse()?;
            }
        }

        let path = path.ok_or_else(|| {
            syn::Error::new(
                decl.ident.span(),
                "missing required `path = \"...\";` field in `include_shader!`",
            )
        })?;

        let options = CompileOptions {
            targets: targets.unwrap_or(TargetMask::ALL),
            features: features.unwrap_or_default(),
        };

        Ok(Self {
            decl,
            path,
            root,
            options,
        })
    }
}

fn parse_target_list(input: ParseStream<'_>) -> syn::Result<TargetMask> {
    let content;
    let bracket = bracketed!(content in input);
    let idents: Punctuated<Ident, Token![,]> = Punctuated::parse_terminated(&content)?;
    if idents.is_empty() {
        return Err(syn::Error::new(
            bracket.span.join(),
            "`targets` list must contain at least one target (`sksl`, `glsl_es300`, `wgsl`, `msl`, `hlsl`, `spirv`)",
        ));
    }

    let mut mask = TargetMask::empty();
    for ident in idents {
        let bit = match ident.to_string().as_str() {
            "sksl" => TargetMask::SKSL,
            "glsl_es300" => TargetMask::GLSL_ES300,
            "wgsl" => TargetMask::WGSL,
            "msl" => TargetMask::MSL,
            "hlsl" => TargetMask::HLSL,
            "spirv" => TargetMask::SPIRV,
            other => {
                return Err(syn::Error::new(
                    ident.span(),
                    format!(
                        "unknown shader target `{other}`; expected one of `sksl`, `glsl_es300`, `wgsl`, `msl`, `hlsl`, `spirv`"
                    ),
                ));
            }
        };
        if mask.contains(bit) {
            return Err(syn::Error::new(
                ident.span(),
                format!("duplicate shader target `{ident}`"),
            ));
        }
        mask |= bit;
    }
    Ok(mask)
}

struct FeatureEntry {
    name: Ident,
    enabled: bool,
}

impl Parse for FeatureEntry {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let name = input.call(Ident::parse_any)?;
        let enabled = if input.peek(Token![=]) {
            let _eq: Token![=] = input.parse()?;
            let lit: LitBool = input.parse()?;
            lit.value()
        } else {
            true
        };
        Ok(Self { name, enabled })
    }
}

fn parse_feature_list(input: ParseStream<'_>) -> syn::Result<BTreeMap<String, bool>> {
    let content;
    let _bracket = bracketed!(content in input);
    let entries: Punctuated<FeatureEntry, Token![,]> = Punctuated::parse_terminated(&content)?;
    let mut map = BTreeMap::new();
    for entry in entries {
        let key = entry.name.unraw().to_string();
        if map.insert(key.clone(), entry.enabled).is_some() {
            return Err(syn::Error::new(
                entry.name.span(),
                format!("duplicate WESL feature flag `{key}`"),
            ));
        }
    }
    Ok(map)
}
