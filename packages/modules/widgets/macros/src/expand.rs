//! Code generation for `#[widget_action]` and `#[widget_rpc]`.

use std::fmt::Write as _;

use proc_macro2::{Span, TokenStream};

use crate::parse::{
    build_args_signature, compute_action_schema_hash, parse_fn, quote_tokens, ActionAttrs,
    ParsedParam, RpcAttrs,
};

fn render_params_list(params: &[ParsedParam], include_toggle: bool) -> String {
    params
        .iter()
        .filter(|p| include_toggle || !p.is_toggle)
        .map(|p| format!("{}: {}", p.ident, p.ty_tokens))
        .collect::<Vec<_>>()
        .join(", ")
}

fn render_call_args(params: &[ParsedParam], include_toggle: bool) -> String {
    params
        .iter()
        .filter(|p| include_toggle || !p.is_toggle)
        .map(|p| p.ident.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

fn render_encode_body(params: &[ParsedParam]) -> String {
    let mut out = String::from("let mut __w = ::nve_widgets::codec::ByteWriter::new();\n");
    for p in params.iter().filter(|p| !p.is_toggle) {
        let _ = writeln!(
            out,
            "::nve_widgets::codec::NveEncode::encode(&{}, &mut __w)?;",
            p.ident
        );
    }
    out.push_str("::core::result::Result::Ok(__w.into_bytes())");
    out
}

fn render_decode_body(params: &[ParsedParam]) -> String {
    let mut out = String::from("let mut __r = ::nve_widgets::codec::ByteReader::new(payload);\n");
    for p in params {
        if p.is_toggle {
            let _ = writeln!(
                out,
                "let {}: bool = toggle_value.ok_or(::nve_widgets::DispatchError::MissingToggleValue)?;",
                p.ident
            );
        } else {
            let _ = writeln!(
                out,
                "let {}: {} = <{} as ::nve_widgets::codec::NveDecode>::decode(&mut __r)\
                 .map_err(|e| ::nve_widgets::DispatchError::Codec(e.to_string()))?;",
                p.ident, p.ty_tokens, p.ty_tokens
            );
        }
    }
    out.push_str(
        "if __r.remaining() != 0 {\n\
            return ::core::result::Result::Err(::nve_widgets::DispatchError::Codec(\
                ::std::string::String::from(\"trailing bytes in widget action payload\")\
            ));\n\
         }\n",
    );
    let call_args = render_call_args(params, true);
    let _ = writeln!(out, "::core::result::Result::Ok(invoke({call_args}))");
    out
}

pub(crate) fn expand_widget_action(
    attr: TokenStream,
    item: TokenStream,
) -> syn::Result<TokenStream> {
    let attrs: ActionAttrs = syn::parse2(attr)?;
    let parsed = parse_fn(item, "#[widget_action]")?;

    let has_toggle = parsed.params.iter().any(|p| p.is_toggle);
    let action_id = nve_hash::xxh64(attrs.name.as_bytes(), 0);
    let args_sig = build_args_signature(&parsed.params, &parsed.canonical_ret);
    let schema_hash = compute_action_schema_hash(&attrs.name, &args_sig);

    let mut flags_expr = String::from("0u8");
    if has_toggle {
        flags_expr.push_str(" | ::nve_widgets::WIDGET_ACTION_TAKES_TOGGLE_BOOL");
    }
    if attrs.opens_app {
        flags_expr.push_str(" | ::nve_widgets::WIDGET_ACTION_OPENS_APP");
    }

    let call_ret_ty = if has_toggle {
        format!("::nve_widgets::WidgetToggleActionCall<{}>", parsed.ret_ty)
    } else {
        format!("::nve_widgets::WidgetActionCall<{}>", parsed.ret_ty)
    };
    let call_ctor = if has_toggle {
        "::nve_widgets::WidgetToggleActionCall::new"
    } else {
        "::nve_widgets::WidgetActionCall::new"
    };

    let docs = parsed.docs.join("\n");
    let static_params = render_params_list(&parsed.params, false);
    let all_params = render_params_list(&parsed.params, true);
    let static_call_args = render_call_args(&parsed.params, false);
    let encode_body = render_encode_body(&parsed.params);
    let decode_body = render_decode_body(&parsed.params);

    let code = format!(
        r#"
{docs}
#[allow(non_snake_case)]
{vis} mod {ident} {{
    #[allow(unused_imports)]
    use super::*;

    pub const NAME: &str = {name:?};
    pub const RELOAD_KIND: &str = {reload:?};
    pub const ACTION_ID: u64 = {action_id}u64;
    pub const SCHEMA_HASH: u64 = {schema_hash}u64;
    pub const FLAGS: u8 = {flags_expr};
    pub const CODEC: u8 = ::nve_widgets::WIDGET_ACTION_CODEC_NVE_CODEC;
    pub const ROUTE: &str = {route:?};

    pub const SPEC: ::nve_widgets::WidgetActionSpec = ::nve_widgets::WidgetActionSpec {{
        name: NAME,
        action_id: ACTION_ID,
        schema_hash: SCHEMA_HASH,
        reload_kind: RELOAD_KIND,
        flags: FLAGS,
        codec: CODEC,
        route: ROUTE,
    }};

    #[inline]
    pub fn invoke({all_params}) -> {ret_ty} {body}

    #[inline]
    pub fn encode_args({static_params}) -> ::core::result::Result<::std::vec::Vec<u8>, ::nve_widgets::codec::CodecError> {{
        {encode_body}
    }}

    #[inline]
    pub fn decode_and_invoke(
        payload: &[u8],
        toggle_value: ::core::option::Option<bool>,
    ) -> ::core::result::Result<{ret_ty}, ::nve_widgets::DispatchError> {{
        {decode_body}
    }}

    #[inline]
    pub const fn descriptor() -> ::nve_widgets::WidgetActionDescriptor<{ret_ty}> {{
        ::nve_widgets::WidgetActionDescriptor::new(SPEC, decode_and_invoke)
    }}
}}

{docs}
#[inline]
{vis} fn {ident}({static_params}) -> {call_ret_ty} {{
    let __payload = {ident}::encode_args({static_call_args})
        .expect("widget action arguments failed to encode");
    {call_ctor}({ident}::SPEC, __payload, {ident}::decode_and_invoke)
}}
"#,
        docs = docs,
        vis = parsed.vis,
        ident = parsed.ident,
        name = attrs.name,
        reload = attrs.reload,
        action_id = action_id,
        schema_hash = schema_hash,
        flags_expr = flags_expr,
        route = attrs.route,
        all_params = all_params,
        static_params = static_params,
        static_call_args = static_call_args,
        ret_ty = parsed.ret_ty,
        body = parsed.body,
        encode_body = encode_body,
        decode_body = decode_body,
        call_ret_ty = call_ret_ty,
        call_ctor = call_ctor,
    );

    code.parse::<TokenStream>()
        .map_err(|e| syn::Error::new(Span::call_site(), format!("macro expansion failed: {e}")))
}

pub(crate) fn expand_widget_rpc(attr: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let attrs: RpcAttrs = syn::parse2(attr)?;
    let parsed = parse_fn(item, "#[widget_rpc]")?;

    let has_toggle = parsed.params.iter().any(|p| p.is_toggle);
    let proc_ty = quote_tokens(&attrs.procedure);
    let args_sig = build_args_signature(&parsed.params, &parsed.canonical_ret);

    let flags_expr = if has_toggle {
        "::nve_widgets::WIDGET_ACTION_TAKES_TOGGLE_BOOL"
    } else {
        "0u8"
    };

    let call_ret_ty = if has_toggle {
        format!("::nve_widgets::WidgetToggleRpcCall<{}>", parsed.ret_ty)
    } else {
        format!("::nve_widgets::WidgetRpcCall<{}>", parsed.ret_ty)
    };
    let call_ctor = if has_toggle {
        "::nve_widgets::WidgetToggleRpcCall::new"
    } else {
        "::nve_widgets::WidgetRpcCall::new"
    };

    let docs = parsed.docs.join("\n");
    let static_params = render_params_list(&parsed.params, false);
    let all_params = render_params_list(&parsed.params, true);
    let static_call_args = render_call_args(&parsed.params, false);
    let encode_body = render_encode_body(&parsed.params);
    let decode_body = render_decode_body(&parsed.params);

    let code = format!(
        r#"
{docs}
#[allow(non_snake_case)]
{vis} mod {ident} {{
    #[allow(unused_imports)]
    use super::*;

    pub const NAME: &str = <{proc_ty} as ::nve_widgets::rpc::Procedure>::NAME;
    pub const RELOAD_KIND: &str = {reload:?};
    pub const HTTP_PREFIX: &str = {prefix:?};
    pub const ACTION_ID: u64 = ::nve_widgets::action_id(NAME);
    pub const SCHEMA_HASH: u64 = ::nve_widgets::rpc_schema_hash(NAME, {args_sig:?});
    pub const FLAGS: u8 = {flags_expr};
    pub const CODEC: u8 = ::nve_widgets::WIDGET_ACTION_CODEC_RPC_CBOR;
    pub const ROUTE: &str = NAME;

    pub const SPEC: ::nve_widgets::WidgetActionSpec = ::nve_widgets::WidgetActionSpec {{
        name: NAME,
        action_id: ACTION_ID,
        schema_hash: SCHEMA_HASH,
        reload_kind: RELOAD_KIND,
        flags: FLAGS,
        codec: CODEC,
        route: ROUTE,
    }};

    #[inline]
    pub fn invoke({all_params}) -> {ret_ty} {body}

    #[inline]
    pub fn encode_args({static_params}) -> ::core::result::Result<::std::vec::Vec<u8>, ::nve_widgets::codec::CodecError> {{
        {encode_body}
    }}

    #[inline]
    pub fn decode_and_invoke(
        payload: &[u8],
        toggle_value: ::core::option::Option<bool>,
    ) -> ::core::result::Result<{ret_ty}, ::nve_widgets::DispatchError> {{
        {decode_body}
    }}

    #[inline]
    pub const fn descriptor() -> ::nve_widgets::WidgetRpcDescriptor<{ret_ty}> {{
        ::nve_widgets::WidgetRpcDescriptor::new(SPEC, HTTP_PREFIX, decode_and_invoke)
    }}
}}

{docs}
#[inline]
{vis} fn {ident}({static_params}) -> {call_ret_ty} {{
    let __payload = {ident}::encode_args({static_call_args})
        .expect("widget rpc arguments failed to encode");
    {call_ctor}({ident}::SPEC, {ident}::HTTP_PREFIX, __payload, {ident}::decode_and_invoke)
}}
"#,
        docs = docs,
        vis = parsed.vis,
        ident = parsed.ident,
        proc_ty = proc_ty,
        reload = attrs.reload,
        prefix = attrs.prefix,
        args_sig = args_sig,
        flags_expr = flags_expr,
        all_params = all_params,
        static_params = static_params,
        static_call_args = static_call_args,
        ret_ty = parsed.ret_ty,
        body = parsed.body,
        encode_body = encode_body,
        decode_body = decode_body,
        call_ret_ty = call_ret_ty,
        call_ctor = call_ctor,
    );

    code.parse::<TokenStream>()
        .map_err(|e| syn::Error::new(Span::call_site(), format!("macro expansion failed: {e}")))
}

#[cfg(test)]
mod tests {
    use crate::parse::{build_args_signature, compute_action_schema_hash, ParsedParam};

    #[test]
    fn schema_hash_changes_on_arg_type_or_order() {
        let p1 = vec![
            ParsedParam {
                ident: "a".into(),
                ty_tokens: "u64".into(),
                canonical_ty: "u64".into(),
                is_toggle: false,
            },
            ParsedParam {
                ident: "b".into(),
                ty_tokens: "String".into(),
                canonical_ty: "String".into(),
                is_toggle: false,
            },
        ];
        let p_swapped = vec![
            ParsedParam {
                ident: "a".into(),
                ty_tokens: "String".into(),
                canonical_ty: "String".into(),
                is_toggle: false,
            },
            ParsedParam {
                ident: "b".into(),
                ty_tokens: "u64".into(),
                canonical_ty: "u64".into(),
                is_toggle: false,
            },
        ];
        let p_changed = vec![
            ParsedParam {
                ident: "a".into(),
                ty_tokens: "u32".into(),
                canonical_ty: "u32".into(),
                is_toggle: false,
            },
            ParsedParam {
                ident: "b".into(),
                ty_tokens: "String".into(),
                canonical_ty: "String".into(),
                is_toggle: false,
            },
        ];
        let h1 = compute_action_schema_hash("todos.v1.edit", &build_args_signature(&p1, "TodoOp"));
        let h2 = compute_action_schema_hash(
            "todos.v1.edit",
            &build_args_signature(&p_swapped, "TodoOp"),
        );
        let h3 = compute_action_schema_hash(
            "todos.v1.edit",
            &build_args_signature(&p_changed, "TodoOp"),
        );
        assert_ne!(h1, h2);
        assert_ne!(h1, h3);
        assert_ne!(h2, h3);
    }
}
