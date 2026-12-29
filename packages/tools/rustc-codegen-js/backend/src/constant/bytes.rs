//! Compact byte constants for both the original object lowering and hybrid relowering.
//! Every expression produces a fresh, writable `Uint8Array` so static initialization avoids
//! per-element JS Array copies under `--jitless` and never aliases across independent statics.

use base64::Engine as _;
use rustc_abi::Size;
use rustc_middle::mir::interpret::Allocation;
use rustc_middle::ty::{self, Ty};

use super::raw::slice_fits;
use crate::cgu::CguCx;
use crate::jsast::{self, Expr};

pub(crate) const INLINE_LIMIT: usize = 64;

pub(super) fn array<'tcx>(
    cgu: &CguCx<'tcx>,
    alloc: &Allocation,
    offset: Size,
    element_ty: Ty<'tcx>,
    count: usize,
) -> Option<Expr> {
    if count <= INLINE_LIMIT
        || !matches!(
            crate::value::peel_pattern(crate::value::peel_transparent(cgu.tcx, element_ty)).kind(),
            ty::Uint(ty::UintTy::U8)
        )
        || !slice_fits(alloc, offset, 1, count)
    {
        return None;
    }
    let start = offset.bytes_usize();
    let bytes = alloc.inspect_with_uninit_and_ptr_outside_interpreter(start..start + count);
    Some(encode(bytes, |s| super::maybe_hoist_bytes(cgu, s)))
}

pub(crate) fn encode(bytes: &[u8], literal: impl FnOnce(String) -> Expr) -> Expr {
    if let Some(&first) = bytes.first()
        && bytes.iter().all(|&b| b == first)
    {
        let buf = jsast::new(jsast::id("Uint8Array"), vec![jsast::num(bytes.len() as f64)]);
        if first == 0 {
            return buf;
        }
        return jsast::call(jsast::member(buf, "fill"), vec![jsast::num(f64::from(first))]);
    }
    // Compare the escaped JS literal, not the input length. A block of control bytes
    // can be valid UTF-8 but would cost up to four source bytes per byte.
    if let Ok(text) = std::str::from_utf8(bytes) {
        let expr = jsast::string(text);
        let printed_len = jsast::expr_to_string_styled(&expr, jsast::Style::Compact).len();
        if printed_len < 2 + bytes.len().div_ceil(3) * 4 {
            return jsast::rt_call("utf8", vec![literal(text.to_owned())]);
        }
    }
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
    jsast::rt_call("b64", vec![literal(encoded)])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(bytes: &[u8]) -> String {
        jsast::expr_to_string_styled(&encode(bytes, jsast::string), jsast::Style::Compact)
    }

    #[test]
    fn repeated_bytes_allocate_a_typed_buffer_instead_of_decoding_a_blob() {
        assert_eq!(render(&[0; 65536]), "new Uint8Array(65536)");
        assert_eq!(render(&[255; 257]), "new Uint8Array(257).fill(255)");
    }

    #[test]
    fn choose_text_only_for_exact_utf8_that_saves_source_bytes_after_escaping() {
        assert!(render("a🦀b".repeat(32).as_bytes()).starts_with("__rt.utf8("));
        assert!(render(&[0xff, 0].repeat(64)).starts_with("__rt.b64("));
        assert!(render(&b"\\\"".repeat(64)).starts_with("__rt.b64("));
        assert!(render(&[0, 1, 2, 3].repeat(64)).starts_with("__rt.b64("));
    }
}
