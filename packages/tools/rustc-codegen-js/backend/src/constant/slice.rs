//! Constant lowering for slice and string references (`&[T]`, `&str`).

use rustc_abi::Size;
use rustc_middle::mir::interpret::Allocation;
use rustc_middle::ty::{self, Ty};
use rustc_span::Span;

use super::{HOIST_STRING_BYTES, maybe_hoist_b64_str, maybe_hoist_const, read_alloc, zombie};
use crate::cgu::CguCx;
use crate::item::ZombieLog;
use crate::jsast::{self, Expr};
use crate::value::typing_env;

/// Builds a fat slice over a `static` binding, handling both Object-model arrays and statics
/// promoted to linear memory at link time via `__rt.slice`.
pub(super) fn static_slice_expr<'tcx>(
    cgu: &CguCx<'tcx>,
    log: &ZombieLog,
    binding: Expr,
    offset: Size,
    pointee: Ty<'tcx>,
    meta: Option<u64>,
    span: Span,
) -> Expr {
    let tcx = cgu.tcx;
    let (Some(length), ty::Slice(elem_ty)) = (meta, pointee.kind()) else {
        return zombie(cgu, log, span, format!("a `&{pointee}` static slice with no length"));
    };
    let elem_size = tcx.layout_of(typing_env().as_query_input(elem_ty)).map_or(1, |l| l.size.bytes());
    let elem_off = if elem_size == 0 {
        0
    } else if offset.bytes().is_multiple_of(elem_size) {
        offset.bytes() / elem_size
    } else {
        return zombie(
            cgu,
            log,
            span,
            format!("unaligned offset into `static` slice (pointee `{pointee}`)"),
        );
    };
    let kind = crate::interop::vec::scalar_kind(tcx, elem_ty);
    let mut args = vec![binding, jsast::num(length as f64)];
    if offset != Size::ZERO || kind.is_some_and(|k| k != "u8") {
        args.push(match kind {
            Some(k) => jsast::string(k),
            None => jsast::null(),
        });
    }
    if offset != Size::ZERO {
        args.push(jsast::num(elem_off as f64));
        args.push(jsast::num(offset.bytes() as f64));
    }
    jsast::rt_call("slice", args)
}

/// The `&[T]` whose `meta` elements start at `offset` in `alloc`.
#[allow(clippy::too_many_arguments)]
pub(super) fn slice_expr<'tcx>(
    cgu: &CguCx<'tcx>,
    log: &ZombieLog,
    alloc: &Allocation,
    offset: Size,
    pointee: Ty<'tcx>,
    meta: Option<u64>,
    immutable: bool,
    span: Span,
) -> Expr {
    let tcx = cgu.tcx;
    let (Some(length), ty::Slice(element_ty)) = (meta, pointee.kind()) else {
        return zombie(cgu, log, span, format!("a `&{pointee}` constant with no length"));
    };
    let Ok(element) = tcx.layout_of(typing_env().as_query_input(element_ty)) else {
        return zombie(cgu, log, span, format!("no layout for `{element_ty}` in a slice constant"));
    };
    let stride = element.size.bytes();
    let length = usize::try_from(length).unwrap_or(usize::MAX);
    if !super::raw::slice_fits(alloc, offset, stride, length) {
        return zombie(
            cgu,
            log,
            span,
            format!("a `&{pointee}` constant runs past the end of its allocation"),
        );
    }
    let can_hoist = immutable && element_ty.is_freeze(tcx, typing_env());
    if let Some(encoded) = super::raw::encode_u8_slice_b64(tcx, alloc, offset, element_ty, length) {
        let buf = jsast::rt_call("b64a", vec![maybe_hoist_b64_str(cgu, encoded)]);
        let fat = crate::ptr::fat_slice(buf, jsast::num(0), jsast::num(length as f64));
        return if can_hoist { maybe_hoist_const(cgu, fat, "const byte slice") } else { fat };
    }
    let elements = (0..length)
        .map(|index| {
            let at = offset + Size::from_bytes(stride * index as u64);
            read_alloc(cgu, log, alloc, at, element_ty, span)
        })
        .collect();
    let fat = crate::ptr::fat_slice(jsast::array(elements), jsast::num(0), jsast::num(length as f64));
    if can_hoist { maybe_hoist_const(cgu, fat, "const slice") } else { fat }
}

/// The `&str` whose bytes start at `offset` in `alloc` and run for `meta` bytes.
pub(super) fn str_expr<'tcx>(
    cgu: &CguCx<'tcx>,
    log: &ZombieLog,
    alloc: &Allocation,
    offset: Size,
    meta: Option<u64>,
    span: Span,
) -> Expr {
    let Some(length) = meta else {
        return zombie(cgu, log, span, "a `&str` constant with no length".to_string());
    };
    match super::raw::read_str(alloc, offset, length) {
        Ok(text) if text.len() >= HOIST_STRING_BYTES => cgu.hoist(
            crate::naming::STRING_PREFIX,
            text,
            format!("string constant {}", abbreviated(text)),
            || jsast::string(text),
        ),
        Ok(text) => jsast::string(text),
        Err(super::raw::StrError::PastEnd) => zombie(
            cgu,
            log,
            span,
            "a `&str` constant runs past the end of its allocation".to_string(),
        ),
        Err(super::raw::StrError::NotUtf8) => {
            zombie(cgu, log, span, "string constant is not valid UTF-8".to_string())
        }
    }
}

/// A string as a one line header comment: escaped, and cut short if it is long.
pub(crate) fn abbreviated(text: &str) -> String {
    const LIMIT: usize = 48;
    let mut end = LIMIT.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    match end == text.len() {
        true => format!("{text:?}"),
        false => format!("{:?}...", &text[..end]),
    }
}
