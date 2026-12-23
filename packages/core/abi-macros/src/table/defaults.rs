//! Default-value const emission helpers for `#[derive(NvTable)]`.

use crate::tok::render_expr_tokens;

use super::{upper, Field, S};

/// Encodes an already type-checked local/const identifier `val` of declared scalar type `short_ty`
/// into `(default_lo, default_hi)` raw words.
fn encode_typed_scalar(short_ty: &str, val: &str) -> (String, String) {
    match short_ty {
        "f32" => (format!("f32::to_bits({val})"), "0u32".into()),
        "f64" => (
            format!("(f64::to_bits({val}) as u32)"),
            format!("((f64::to_bits({val}) >> 32) as u32)"),
        ),
        "u64" => (format!("({val} as u32)"), format!("(({val} >> 32) as u32)")),
        "i64" => (
            format!("(({val} as u64) as u32)"),
            format!("((({val} as u64) >> 32) as u32)"),
        ),
        "u32" | "u16" | "u8" | "i32" | "bool" => (format!("({val} as u32)"), "0u32".into()),
        "i16" => (format!("(({val} as u16) as u32)"), "0u32".into()),
        "i8" => (format!("(({val} as u8) as u32)"), "0u32".into()),
        "NodeId" | "SurfaceId" => (format!("{val}.raw()"), "0u32".into()),
        _ => (format!("{val}.to_word()"), "0u32".into()),
    }
}

fn is_wide_opt_inner(inner_short: &str) -> bool {
    matches!(inner_short, "f32" | "u32" | "i32" | "Rgba")
}

fn narrow_opt_default_expr(inner_short: &str, inner_full: &str, opt_ident: &str) -> String {
    match inner_short {
        "bool" => format!("{S}::__private::opt_bool_to_word({opt_ident})"),
        "u8" => format!("{S}::__private::opt_u8_to_word({opt_ident})"),
        "i8" => format!("{S}::__private::opt_i8_to_word({opt_ident})"),
        "u16" => format!("{S}::__private::opt_u16_to_word({opt_ident})"),
        "i16" => format!("{S}::__private::opt_i16_to_word({opt_ident})"),
        "NonZeroU8" | "NonZero<u8>" => format!("{S}::__private::opt_nz_u8_to_word({opt_ident})"),
        "NonZeroU16" | "NonZero<u16>" => format!("{S}::__private::opt_nz_u16_to_word({opt_ident})"),
        "NonZeroU32" | "NonZero<u32>" => format!("{S}::__private::opt_nz_u32_to_word({opt_ident})"),
        "NodeId" => format!("{S}::__private::opt_node_to_word({opt_ident})"),
        "SurfaceId" => format!("{S}::__private::opt_surf_to_word({opt_ident})"),
        _ => format!("<{inner_full}>::opt_to_word({opt_ident})"),
    }
}

/// Emits a single-evaluated, concretely typed `const __NV_DEF_{idx}_{FIELD}: {ty} = ...;` binding
/// (plus a compile-time narrowed `#[bits(N)]` range assertion naming the field) and returns
/// `(default_lo, default_hi, default_present)`.
pub(super) fn emit_field_default(
    idx: usize,
    f: &Field,
    def_consts: &mut String,
) -> (String, String, String) {
    let Some(toks) = f.default_toks.as_deref() else {
        return ("0u32".into(), "0u32".into(), "false".into());
    };
    let expr = render_expr_tokens(toks);
    let ty = &f.ty;
    let fname = &f.name;
    let ident = format!("__NV_DEF_{idx}_{}", upper(fname));
    def_consts.push_str(&format!("const {ident}: {ty} = ({expr});\n"));

    if let Some(n) = f.bits {
        match f.short_ty.as_str() {
            "u8" | "u16" | "u32" => {
                def_consts.push_str(&format!(
                    "const _: () = assert!(({ident} as u64) < (1u64 << {n}), \"default for `{fname}` overflows #[bits({n})] unsigned range\");\n"
                ));
            }
            "i8" | "i16" | "i32" => {
                def_consts.push_str(&format!(
                    "const _: () = assert!(({ident} as i64) >= -(1i64 << ({n} - 1)) && ({ident} as i64) < (1i64 << ({n} - 1)), \"default for `{fname}` overflows #[bits({n})] signed range\");\n"
                ));
            }
            _ => {}
        }
    }

    if let (Some(inner_short), Some(inner_full)) =
        (f.inner_opt_short.as_deref(), f.inner_opt_full.as_deref())
    {
        if is_wide_opt_inner(inner_short) {
            let (some_lo, _) = encode_typed_scalar(inner_short, "__nv_v");
            let lo = format!(
                "match {ident} {{ ::core::option::Option::Some(__nv_v) => {some_lo}, ::core::option::Option::None => 0u32 }}"
            );
            let present = format!("::core::option::Option::is_some(&{ident})");
            return (lo, "0u32".into(), present);
        }
        return (
            narrow_opt_default_expr(inner_short, inner_full, &ident),
            "0u32".into(),
            "false".into(),
        );
    }

    if f.short_ty == "f32" {
        def_consts.push_str(&format!(
            "const _: () = assert!((f32::to_bits({ident}) & 0x7F80_0000) != 0x7F80_0000, \"default for `{fname}` must be finite (NaN/Inf sentinels are forbidden; use `Option<f32>`)\");\n"
        ));
    } else if f.short_ty == "f64" {
        def_consts.push_str(&format!(
            "const _: () = assert!((f64::to_bits({ident}) & 0x7FF0_0000_0000_0000) != 0x7FF0_0000_0000_0000, \"default for `{fname}` must be finite (NaN/Inf sentinels are forbidden; use `Option<f64>`)\");\n"
        ));
    }

    let (lo, hi) = encode_typed_scalar(&f.short_ty, &ident);
    (lo, hi, "false".into())
}
