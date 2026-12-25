//! Compile-time token contract (`define_tokens!`) and theme builder (`create_theme!`) macros.

use nativeview_style_syntax::parse_color_expr;
use proc_macro2::{Span, TokenStream, TokenTree};
use quote::{format_ident, quote};
use syn::parse::{Parse, ParseStream};
use syn::{braced, parenthesized, Expr, Ident, LitBool, LitFloat, LitInt, LitStr, Token, Visibility};

use nativeview_style_lower::rgba_tokens;
use nativeview_style_syntax::eval::color::{eval_color_expr, oklch_to_srgb};

/// Entrypoint for `define_tokens! { ... }`.
pub(crate) fn expand_define_tokens(input: TokenStream) -> TokenStream {
    match syn::parse2::<DefineTokensInput>(input) {
        Ok(parsed) => emit_define_tokens(&parsed),
        Err(err) => err.to_compile_error(),
    }
}

/// Entrypoint for `create_theme! { ... }`.
pub(crate) fn expand_create_theme(input: TokenStream) -> TokenStream {
    match syn::parse2::<CreateThemeInput>(input) {
        Ok(parsed) => emit_create_theme(&parsed),
        Err(err) => err.to_compile_error(),
    }
}

// ---------------------------------------------------------------------------
// Shared color / length value parsers
// ---------------------------------------------------------------------------

enum ParsedColorVal {
    Tokens(TokenStream),
}

fn parse_color_val(input: ParseStream<'_>) -> syn::Result<ParsedColorVal> {
    let span = input.span();

    // 1. Bare `#hex` literal (e.g. `#3b82f6`, `#ffffff`, `#09090b80`)
    if input.peek(Token![#]) {
        let _hash: Token![#] = input.parse()?;
        let mut hex = String::from("#");
        while !input.is_empty()
            && !input.peek(Token![,])
            && !input.peek(Token![;])
        {
            let tt: TokenTree = input.parse()?;
            hex.push_str(&tt.to_string());
        }
        let expr = parse_color_expr(&hex).map_err(|e| {
            syn::Error::new(span, format!("invalid hex color `{hex}`: {}", e.message))
        })?;
        let rgba = eval_color_expr(&expr, false, &|_, _| None, 0)
            .map_err(|msg| syn::Error::new(span, msg))?;
        return Ok(ParsedColorVal::Tokens(rgba_tokens(rgba)));
    }

    // 2. String literal containing a CSS color expression (`"#1e293b"`, `"oklch(0.65 0.22 260)"`)
    if input.peek(LitStr) {
        let lit: LitStr = input.parse()?;
        let expr = parse_color_expr(&lit.value()).map_err(|e| {
            syn::Error::new(lit.span(), format!("invalid CSS color `{}`: {}", lit.value(), e.message))
        })?;
        let rgba = eval_color_expr(&expr, false, &|_, _| None, 0)
            .map_err(|msg| syn::Error::new(lit.span(), msg))?;
        return Ok(ParsedColorVal::Tokens(rgba_tokens(rgba)));
    }

    // 3. `oklch(L, C, H [, A])` or CSS-style `oklch(...)` / `oklab(...)` / `rgb(...)` / `hsl(...)`
    if input.peek(Ident) && input.peek2(syn::token::Paren) {
        let fork = input.fork();
        let ident: Ident = fork.parse()?;
        let name = ident.to_string();
        if matches!(
            name.as_str(),
            "oklch" | "oklab" | "rgb" | "rgba" | "hsl" | "hsla"
        ) {
            let ident: Ident = input.parse()?;
            let content;
            parenthesized!(content in input);
            if name == "oklch"
                && let Ok(args) = parse_f32_csv(&content.fork())
                && (args.len() == 3 || args.len() == 4)
            {
                let _ = parse_f32_csv(&content)?;
                let alpha = args.get(3).copied();
                let rgba = oklch_to_srgb(args[0], args[1], args[2], alpha);
                return Ok(ParsedColorVal::Tokens(rgba_tokens(rgba)));
            }
            let inner: TokenStream = content.parse()?;
            let css_str = format!("{name}({})", inner);
            let expr = parse_color_expr(&css_str).map_err(|e| {
                syn::Error::new(ident.span(), format!("invalid `{name}(...)` color: {}", e.message))
            })?;
            let rgba = eval_color_expr(&expr, false, &|_, _| None, 0)
                .map_err(|msg| syn::Error::new(ident.span(), msg))?;
            return Ok(ParsedColorVal::Tokens(rgba_tokens(rgba)));
        }
    }

    // 4. Fallback: arbitrary Rust expression evaluating to `ColorRgba`.
    let expr: Expr = input.parse()?;
    Ok(ParsedColorVal::Tokens(quote! { #expr }))
}

fn parse_f32_csv(input: ParseStream<'_>) -> syn::Result<Vec<f32>> {
    let mut out = Vec::new();
    while !input.is_empty() {
        let neg = input.peek(Token![-]);
        if neg {
            let _: Token![-] = input.parse()?;
        }
        let val = if input.peek(LitFloat) {
            let f: LitFloat = input.parse()?;
            f.base10_parse::<f32>()?
        } else if input.peek(LitInt) {
            let i: LitInt = input.parse()?;
            i.base10_parse::<f32>()?
        } else {
            return Err(syn::Error::new(input.span(), "expected numeric literal"));
        };
        out.push(if neg { -val } else { val });
        if input.peek(Token![,]) {
            let _: Token![,] = input.parse()?;
        } else if !input.is_empty() {
            return Err(syn::Error::new(input.span(), "expected `,`"));
        }
    }
    Ok(out)
}

fn parse_length_val(input: ParseStream<'_>) -> syn::Result<TokenStream> {
    let neg = input.peek(Token![-]);
    if neg {
        let fork = input.fork();
        let _: Token![-] = fork.parse()?;
        if fork.peek(LitFloat) {
            let _: Token![-] = input.parse()?;
            let f: LitFloat = input.parse()?;
            let v = -f.base10_parse::<f32>()?;
            return Ok(quote! { #v });
        }
        if fork.peek(LitInt) {
            let _: Token![-] = input.parse()?;
            let i: LitInt = input.parse()?;
            let v = -i.base10_parse::<f32>()?;
            return Ok(quote! { #v });
        }
    }
    if input.peek(LitFloat) {
        let f: LitFloat = input.parse()?;
        let v = f.base10_parse::<f32>()?;
        return Ok(quote! { #v });
    }
    if input.peek(LitInt) {
        let i: LitInt = input.parse()?;
        let v = i.base10_parse::<f32>()?;
        return Ok(quote! { #v });
    }
    let expr: Expr = input.parse()?;
    Ok(quote! { (#expr) as f32 })
}

// ---------------------------------------------------------------------------
// `define_tokens!`
// ---------------------------------------------------------------------------

struct DefineTokensInput {
    vis: Visibility,
    mod_name: Ident,
    colors: Vec<(Ident, TokenStream)>,
    lengths: Vec<(Ident, TokenStream)>,
    fonts: Vec<(Ident, LitStr)>,
}

impl Parse for DefineTokensInput {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let vis: Visibility = input.parse()?;
        let _mod_kw: Token![mod] = input.parse()?;
        let mod_name: Ident = input.parse()?;
        let body;
        braced!(body in input);

        let mut colors = Vec::new();
        let mut lengths = Vec::new();
        let mut fonts = Vec::new();

        while !body.is_empty() {
            let section: Ident = body.parse()?;
            let sec_body;
            braced!(sec_body in body);
            match section.to_string().as_str() {
                "colors" | "color" => {
                    while !sec_body.is_empty() {
                        let name: Ident = sec_body.parse()?;
                        let _: Token![:] = sec_body.parse()?;
                        skip_optional_type_eq(&sec_body)?;
                        let ParsedColorVal::Tokens(val) = parse_color_val(&sec_body)?;
                        colors.push((name, val));
                        let _ = sec_body.parse::<Token![,]>();
                    }
                }
                "spacing" | "radius" | "radii" | "lengths" | "length" => {
                    while !sec_body.is_empty() {
                        let name: Ident = sec_body.parse()?;
                        let _: Token![:] = sec_body.parse()?;
                        skip_optional_type_eq(&sec_body)?;
                        let val = parse_length_val(&sec_body)?;
                        lengths.push((name, val));
                        let _ = sec_body.parse::<Token![,]>();
                    }
                }
                "fonts" | "font" => {
                    while !sec_body.is_empty() {
                        let name: Ident = sec_body.parse()?;
                        let _: Token![:] = sec_body.parse()?;
                        skip_optional_type_eq(&sec_body)?;
                        let val: LitStr = sec_body.parse()?;
                        fonts.push((name, val));
                        let _ = sec_body.parse::<Token![,]>();
                    }
                }
                other => {
                    return Err(syn::Error::new(
                        section.span(),
                        format!(
                            "unknown `define_tokens!` section `{other}` (expected `colors`, `spacing`, `radius`, or `fonts`)"
                        ),
                    ));
                }
            }
            let _ = body.parse::<Token![,]>();
        }

        Ok(Self {
            vis,
            mod_name,
            colors,
            lengths,
            fonts,
        })
    }
}

/// Accepts optional `: Color = <val>` / `: Length = <val>` annotation before the value.
fn skip_optional_type_eq(input: ParseStream<'_>) -> syn::Result<()> {
    let fork = input.fork();
    if fork.peek(Ident) && fork.peek2(Token![=]) {
        let _: Ident = input.parse()?;
        let _: Token![=] = input.parse()?;
    }
    Ok(())
}

fn emit_define_tokens(spec: &DefineTokensInput) -> TokenStream {
    let vis = &spec.vis;
    let mod_name = &spec.mod_name;
    let mod_str = mod_name.to_string();

    let mut items = Vec::new();
    let mut default_chains = Vec::new();

    for (ident, color_ts) in &spec.colors {
        let upper = ident.to_string().to_ascii_uppercase();
        let id_ident = format_ident!("{}", upper, span = ident.span());
        let def_ident = format_ident!("{}_DEFAULT", upper, span = ident.span());
        let ref_ident = format_ident!("{}_COLOR", upper, span = ident.span());
        let key = format!("{mod_str}.{ident}");
        let doc_id = format!("Deterministic [`TokenId`](::nativeview_style::TokenId) for `{key}`.");
        let doc_def = format!("Default sRGB color value for `{key}`.");
        let doc_ref = format!("Typed [`ColorRef`](::nativeview_style::ColorRef) for `{key}`.");

        items.push(quote! {
            #[doc = #doc_id]
            pub const #id_ident: ::nativeview_style::TokenId = ::nativeview_style::TokenId::of(#key);
            #[doc = #doc_def]
            pub const #def_ident: ::nativeview_style::__macro_support::ColorRgba = #color_ts;
            #[doc = #doc_ref]
            pub const #ref_ident: ::nativeview_style::ColorRef =
                ::nativeview_style::ColorRef::custom(#id_ident, #def_ident);
        });
        default_chains.push(quote! { .custom_color(#id_ident, #def_ident) });
    }

    for (ident, len_ts) in &spec.lengths {
        let upper = ident.to_string().to_ascii_uppercase();
        let id_ident = format_ident!("{}", upper, span = ident.span());
        let def_ident = format_ident!("{}_DEFAULT", upper, span = ident.span());
        let expr_ident = format_ident!("{}_LEN", upper, span = ident.span());
        let key = format!("{mod_str}.{ident}");
        let doc_id = format!("Deterministic [`TokenId`](::nativeview_style::TokenId) for `{key}`.");
        let doc_def = format!("Default logical pixel length for `{key}`.");
        let doc_expr = format!("Typed [`LengthExpr`](::nativeview_style::LengthExpr) for `{key}`.");

        items.push(quote! {
            #[doc = #doc_id]
            pub const #id_ident: ::nativeview_style::TokenId = ::nativeview_style::TokenId::of(#key);
            #[doc = #doc_def]
            pub const #def_ident: f32 = #len_ts;
            #[doc = #doc_expr]
            pub const #expr_ident: ::nativeview_style::LengthExpr =
                ::nativeview_style::LengthExpr::Custom {
                    id: #id_ident,
                    fallback_px: #def_ident,
                };
        });
        default_chains.push(quote! { .custom_length(#id_ident, #def_ident) });
    }

    for (ident, font_lit) in &spec.fonts {
        let upper = ident.to_string().to_ascii_uppercase();
        let id_ident = format_ident!("{}", upper, span = ident.span());
        let def_ident = format_ident!("{}_DEFAULT", upper, span = ident.span());
        let key = format!("{mod_str}.{ident}");
        let doc_id = format!("Deterministic [`TokenId`](::nativeview_style::TokenId) for `{key}`.");
        let doc_def = format!("Default font stack for `{key}`.");

        items.push(quote! {
            #[doc = #doc_id]
            pub const #id_ident: ::nativeview_style::TokenId = ::nativeview_style::TokenId::of(#key);
            #[doc = #doc_def]
            pub const #def_ident: &'static str = #font_lit;
        });
        default_chains.push(quote! {
            .custom(
                #id_ident,
                ::nativeview_style::TokenValue::FontFamily(
                    ::nativeview_style::__macro_support::Cow::Borrowed(#def_ident)
                ),
            )
        });
    }

    let mod_doc = format!("Generated design token contract `{mod_str}`.");
    quote! {
        #[doc = #mod_doc]
        #vis mod #mod_name {
            #(#items)*

            /// Builds a [`ThemeOverride`](::nativeview_style::ThemeOverride) containing every
            /// default token value declared in this contract.
            pub fn defaults() -> ::nativeview_style::ThemeOverride {
                ::nativeview_style::ThemeOverride::new()
                    #(#default_chains)*
            }
        }
    }
}

// ---------------------------------------------------------------------------
// `create_theme!`
// ---------------------------------------------------------------------------

struct CreateThemeInput {
    ops: Vec<TokenStream>,
}

impl Parse for CreateThemeInput {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut ops = Vec::new();
        while !input.is_empty() {
            let key: Ident = input.parse()?;
            let key_str = key.to_string();

            if input.peek(syn::token::Brace) {
                let body;
                braced!(body in input);
                match key_str.as_str() {
                    "semantic" => parse_semantic_block(&body, &mut ops)?,
                    "radii" | "radius" => parse_radii_block(&body, &mut ops)?,
                    "fonts" | "font" => parse_fonts_block(&body, &mut ops)?,
                    "custom" => parse_custom_block(&body, &mut ops)?,
                    _ => parse_token_module_block(&key, &body, &mut ops)?,
                }
            } else {
                let _: Token![:] = input.parse()?;
                match key_str.as_str() {
                    "is_dark" | "dark" => {
                        let b: LitBool = input.parse()?;
                        ops.push(quote! { .dark(#b) });
                    }
                    "high_contrast" => {
                        let b: LitBool = input.parse()?;
                        ops.push(quote! { .high_contrast(#b) });
                    }
                    "spacing_unit" => {
                        let v = parse_length_val(input)?;
                        ops.push(quote! { .spacing_unit(#v) });
                    }
                    "base_radius" | "radius" => {
                        let v = parse_length_val(input)?;
                        ops.push(quote! { .base_radius(#v) });
                    }
                    other => {
                        return Err(syn::Error::new(
                            key.span(),
                            format!(
                                "unknown `create_theme!` field `{other}` (expected `is_dark`, `high_contrast`, `spacing_unit`, `base_radius`, `semantic {{ ... }}`, `radii {{ ... }}`, `fonts {{ ... }}`, or `custom {{ ... }}`)"
                            ),
                        ));
                    }
                }
            }
            let _ = input.parse::<Token![,]>();
        }
        Ok(Self { ops })
    }
}

fn parse_semantic_block(body: ParseStream<'_>, ops: &mut Vec<TokenStream>) -> syn::Result<()> {
    while !body.is_empty() {
        let name: Ident = body.parse()?;
        let _: Token![:] = body.parse()?;
        let n = name.to_string();
        if n == "radius" || n == "base_radius" {
            let v = parse_length_val(body)?;
            ops.push(quote! { .base_radius(#v) });
        } else if n == "spacing" || n == "spacing_unit" {
            let v = parse_length_val(body)?;
            ops.push(quote! { .spacing_unit(#v) });
        } else {
            let role = semantic_color_ident(&n, name.span())?;
            let ParsedColorVal::Tokens(val) = parse_color_val(body)?;
            ops.push(quote! { .color(#role, #val) });
        }
        let _ = body.parse::<Token![,]>();
    }
    Ok(())
}

fn parse_radii_block(body: ParseStream<'_>, ops: &mut Vec<TokenStream>) -> syn::Result<()> {
    while !body.is_empty() {
        let name: Ident = body.parse()?;
        let _: Token![:] = body.parse()?;
        let step = semantic_radius_ident(&name.to_string(), name.span())?;
        let v = parse_length_val(body)?;
        ops.push(quote! { .radius(#step, #v) });
        let _ = body.parse::<Token![,]>();
    }
    Ok(())
}

fn parse_fonts_block(body: ParseStream<'_>, ops: &mut Vec<TokenStream>) -> syn::Result<()> {
    while !body.is_empty() {
        let name: Ident = body.parse()?;
        let _: Token![:] = body.parse()?;
        let val: Expr = body.parse()?;
        match name.to_string().as_str() {
            "sans" => ops.push(quote! { .font_sans(#val) }),
            "serif" => ops.push(quote! { .font_serif(#val) }),
            "mono" => ops.push(quote! { .font_mono(#val) }),
            other => {
                return Err(syn::Error::new(
                    name.span(),
                    format!("unknown font role `{other}` (expected `sans`, `serif`, or `mono`)"),
                ));
            }
        }
        let _ = body.parse::<Token![,]>();
    }
    Ok(())
}

fn parse_custom_block(body: ParseStream<'_>, ops: &mut Vec<TokenStream>) -> syn::Result<()> {
    while !body.is_empty() {
        let key_tokens = if body.peek(LitStr) {
            let lit: LitStr = body.parse()?;
            quote! { ::nativeview_style::TokenId::of(#lit) }
        } else {
            let key_expr: Expr = body.parse()?;
            quote! { #key_expr }
        };
        let _: Token![=>] = body.parse()?;
        let op = parse_custom_value_op(body, key_tokens)?;
        ops.push(op);
        let _ = body.parse::<Token![,]>();
    }
    Ok(())
}

fn parse_token_module_block(
    mod_ident: &Ident,
    body: ParseStream<'_>,
    ops: &mut Vec<TokenStream>,
) -> syn::Result<()> {
    while !body.is_empty() {
        let field: Ident = body.parse()?;
        let _: Token![:] = body.parse()?;
        let const_ident = format_ident!("{}", field.to_string().to_ascii_uppercase(), span = field.span());
        let key_tokens = quote! { #mod_ident::#const_ident };
        let op = parse_custom_value_op(body, key_tokens)?;
        ops.push(op);
        let _ = body.parse::<Token![,]>();
    }
    Ok(())
}

fn parse_custom_value_op(body: ParseStream<'_>, key_tokens: TokenStream) -> syn::Result<TokenStream> {
    if body.peek(Token![#]) {
        let ParsedColorVal::Tokens(c) = parse_color_val(body)?;
        return Ok(quote! { .custom_color(#key_tokens, #c) });
    }
    if body.peek(LitStr) {
        let lit: LitStr = body.parse()?;
        let val = lit.value();
        let trimmed = val.trim();
        let looks_like_color = trimmed.starts_with('#')
            || trimmed.starts_with("oklch(")
            || trimmed.starts_with("oklab(")
            || trimmed.starts_with("rgb(")
            || trimmed.starts_with("rgba(")
            || trimmed.starts_with("hsl(")
            || trimmed.starts_with("hsla(")
            || trimmed.starts_with("color-mix(");
        if looks_like_color {
            let expr = parse_color_expr(trimmed).map_err(|e| {
                syn::Error::new(lit.span(), format!("invalid CSS color `{val}`: {}", e.message))
            })?;
            let rgba = eval_color_expr(&expr, false, &|_, _| None, 0)
                .map_err(|msg| syn::Error::new(lit.span(), msg))?;
            let c = rgba_tokens(rgba);
            return Ok(quote! { .custom_color(#key_tokens, #c) });
        }
        return Ok(quote! {
            .custom(
                #key_tokens,
                ::nativeview_style::TokenValue::FontFamily(
                    ::nativeview_style::__macro_support::Cow::Borrowed(#lit)
                ),
            )
        });
    }
    if body.peek(Ident) && body.peek2(syn::token::Paren) {
        let fork = body.fork();
        let ident: Ident = fork.parse()?;
        if matches!(
            ident.to_string().as_str(),
            "oklch" | "oklab" | "rgb" | "rgba" | "hsl" | "hsla"
        ) {
            let ParsedColorVal::Tokens(c) = parse_color_val(body)?;
            return Ok(quote! { .custom_color(#key_tokens, #c) });
        }
    }
    if body.peek(LitFloat) || body.peek(LitInt) {
        let v = parse_length_val(body)?;
        return Ok(quote! { .custom_length(#key_tokens, #v) });
    }
    if body.peek(Token![-]) {
        let fork = body.fork();
        let _: Token![-] = fork.parse()?;
        if fork.peek(LitFloat) || fork.peek(LitInt) {
            let v = parse_length_val(body)?;
            return Ok(quote! { .custom_length(#key_tokens, #v) });
        }
    }
    let expr: Expr = body.parse()?;
    Ok(quote! {
        .custom(
            #key_tokens,
            ::nativeview_style::__macro_support::IntoTokenValue::into_token_value(#expr),
        )
    })
}

fn emit_create_theme(spec: &CreateThemeInput) -> TokenStream {
    let ops = &spec.ops;
    quote! {
        ::nativeview_style::ThemeOverride::new()
            #(#ops)*
    }
}

/// Maps a semantic color role name (snake_case or kebab-case) to `::nativeview_style::SemanticColor::<Var>`.
pub(crate) fn semantic_color_ident(name: &str, span: Span) -> syn::Result<TokenStream> {
    let sc = quote! { ::nativeview_style::SemanticColor };
    let var = match name {
        "background" => quote! { #sc::Background },
        "foreground" => quote! { #sc::Foreground },
        "surface" => quote! { #sc::Surface },
        "surface_foreground" | "surface-foreground" => quote! { #sc::SurfaceForeground },
        "card" => quote! { #sc::Card },
        "card_foreground" | "card-foreground" => quote! { #sc::CardForeground },
        "popover" => quote! { #sc::Popover },
        "popover_foreground" | "popover-foreground" => quote! { #sc::PopoverForeground },
        "sunken" => quote! { #sc::Sunken },
        "muted" => quote! { #sc::Muted },
        "muted_foreground" | "muted-foreground" => quote! { #sc::MutedForeground },
        "subtle" => quote! { #sc::Subtle },
        "subtle_foreground" | "subtle-foreground" => quote! { #sc::SubtleForeground },
        "primary" => quote! { #sc::Primary },
        "primary_foreground" | "primary-foreground" => quote! { #sc::PrimaryForeground },
        "secondary" => quote! { #sc::Secondary },
        "secondary_foreground" | "secondary-foreground" => quote! { #sc::SecondaryForeground },
        "accent" => quote! { #sc::Accent },
        "accent_foreground" | "accent-foreground" => quote! { #sc::AccentForeground },
        "accent_border" | "accent-border" => quote! { #sc::AccentBorder },
        "destructive" => quote! { #sc::Destructive },
        "destructive_foreground" | "destructive-foreground" => quote! { #sc::DestructiveForeground },
        "success" => quote! { #sc::Success },
        "success_foreground" | "success-foreground" => quote! { #sc::SuccessForeground },
        "success_subtle" | "success-subtle" => quote! { #sc::SuccessSubtle },
        "success_border" | "success-border" => quote! { #sc::SuccessBorder },
        "success_text" | "success-text" => quote! { #sc::SuccessText },
        "warning" => quote! { #sc::Warning },
        "warning_foreground" | "warning-foreground" => quote! { #sc::WarningForeground },
        "warning_subtle" | "warning-subtle" => quote! { #sc::WarningSubtle },
        "warning_border" | "warning-border" => quote! { #sc::WarningBorder },
        "warning_text" | "warning-text" => quote! { #sc::WarningText },
        "info" => quote! { #sc::Info },
        "info_foreground" | "info-foreground" => quote! { #sc::InfoForeground },
        "info_subtle" | "info-subtle" => quote! { #sc::InfoSubtle },
        "info_border" | "info-border" => quote! { #sc::InfoBorder },
        "info_text" | "info-text" => quote! { #sc::InfoText },
        "border" => quote! { #sc::Border },
        "border_subtle" | "border-subtle" => quote! { #sc::BorderSubtle },
        "border_strong" | "border-strong" => quote! { #sc::BorderStrong },
        "input" => quote! { #sc::Input },
        "ring" => quote! { #sc::Ring },
        _ => return Err(syn::Error::new(span, format!("unknown semantic color role `{name}`"))),
    };
    Ok(var)
}

/// Maps a semantic radius step name to `::nativeview_style::SemanticRadius::<Var>`.
pub(crate) fn semantic_radius_ident(name: &str, span: Span) -> syn::Result<TokenStream> {
    let sr = quote! { ::nativeview_style::SemanticRadius };
    let var = match name {
        "none" => quote! { #sr::None },
        "xs" => quote! { #sr::Xs },
        "sm" => quote! { #sr::Sm },
        "md" => quote! { #sr::Md },
        "lg" => quote! { #sr::Lg },
        "xl" => quote! { #sr::Xl },
        "2xl" | "xl2" => quote! { #sr::Xl2 },
        "3xl" | "xl3" => quote! { #sr::Xl3 },
        "full" => quote! { #sr::Full },
        _ => return Err(syn::Error::new(span, format!("unknown semantic radius step `{name}`"))),
    };
    Ok(var)
}
