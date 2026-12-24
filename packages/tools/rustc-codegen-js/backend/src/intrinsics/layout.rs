//! Types and layout: `size_of`, `align_of`, the `*_of_val` family and vtable sizes.

use super::*;

impl<'tcx> Intrinsic<'_, 'tcx> {
    pub(super) fn layout(&self, name: &str) -> Option<Outcome> {
        let tcx = self.fx.tcx;
        Some(match name {
            "size_of" | "align_of" => {
                let ty = self.type_at(0);
                let Ok(layout) = tcx.layout_of(typing_env().as_query_input(ty)) else {
                    return Some(self.unsupported(format!("`{ty}` has no layout")));
                };
                let bytes =
                    if name == "size_of" { layout.size.bytes() } else { layout.align.bytes() };
                Outcome::Value(self.usize_literal(bytes))
            }
            "size_of_val" | "align_of_val" => self.size_of_val(name == "size_of_val"),
            "vtable_size" | "vtable_align" => {
                let slot = if name == "vtable_size" { VTABLE_SIZE_SLOT } else { VTABLE_ALIGN_SLOT };
                Outcome::Value(jsast::index(self.arg(0), jsast::num(slot)))
            }
            "variant_count" => {
                let count = match self.type_at(0).kind() {
                    ty::Adt(def, _) => def.variants().len(),
                    // Everything else has exactly one variant.
                    _ => 1,
                };
                Outcome::Value(self.usize_literal(count as u64))
            }
            "needs_drop" => {
                Outcome::Value(jsast::boolean(self.type_at(0).needs_drop(tcx, typing_env())))
            }
            // Returns a `&'static str`, which is a JavaScript string.
            "type_name" => {
                let ty = self.type_at(0);
                Outcome::Value(jsast::string(with_no_trimmed_paths!(format!("{ty}"))))
            }
            // A `TypeId` has layout `struct TypeId { data: [*const (); 4] }` on `wasm32`: four
            // little-endian 32-bit words of the stable 128-bit type hash. Keeping the exact field
            // shape makes `PartialOrd`, `Ord`, `Debug`, `Hash`, `as_u128`, and `transmute::<TypeId, u128>`
            // all agree in the Object model without pulling `TypeId` into `ByteSet`.
            "type_id" => {
                let hash = tcx.type_id_hash(self.type_at(0)).as_u128();
                let words = (0..4u32)
                    .map(|i| jsast::num(((hash >> (i * 32)) & 0xffff_ffff) as f64))
                    .collect();
                Outcome::Value(jsast::object_of(vec![("data", jsast::array(words))]))
            }
            "type_id_eq" => {
                let a = jsast::id("$a");
                let b = jsast::id("$b");
                let ad = jsast::member(a.clone(), "data");
                let bd = jsast::member(b.clone(), "data");
                let word_eq = |i: u32| {
                    jsast::binary(
                        JsBinOp::StrictEq,
                        jsast::index(ad.clone(), jsast::num(i)),
                        jsast::index(bd.clone(), jsast::num(i)),
                    )
                };
                let words_eq = jsast::binary(
                    JsBinOp::And,
                    jsast::binary(JsBinOp::And, word_eq(0), word_eq(1)),
                    jsast::binary(JsBinOp::And, word_eq(2), word_eq(3)),
                );
                let body = jsast::binary(
                    JsBinOp::Or,
                    jsast::binary(JsBinOp::StrictEq, a.clone(), b.clone()),
                    jsast::binary(
                        JsBinOp::And,
                        jsast::binary(JsBinOp::And, ad, bd),
                        words_eq,
                    ),
                );
                Outcome::Value(jsast::call(
                    jsast::arrow(vec!["$a".to_owned(), "$b".to_owned()], body),
                    vec![self.arg(0), self.arg(1)],
                ))
            }
            // Byte offsets do not exist in a model where a struct is a JavaScript object.
            "offset_of" | "field_offset" => self.unsupported(format!(
                "`{name}` is not supported by rustc_codegen_js: a struct is a JavaScript object, \
                 which has no byte offsets"
            )),
            // Normally rewritten to `Rvalue::Discriminant` by `LowerIntrinsics`.
            //
            // The **number**, never the tag: the result is a `mem::Discriminant<T>` wrapping the
            // raw integer, and a caller may hash it as well as compare it. `value/` spells the
            // number for whichever shape the enum has.
            "discriminant_value" => {
                let ty = self.type_at(0);
                match ty.kind() {
                    ty::Adt(def, _) if def.is_enum() => Outcome::Value(
                        value::discriminant_number(tcx, ty, self.arg(0))
                            .unwrap_or_else(|| jsast::num(0)),
                    ),
                    _ => Outcome::Value(jsast::num(0)),
                }
            }
            _ => return None,
        })
    }

    /// `size_of_val` / `align_of_val`, whose answer depends on a fat pointer's metadata.
    pub(super) fn size_of_val(&self, size: bool) -> Outcome {
        let tcx = self.fx.tcx;
        let ty = self.type_at(0);

        // A sized pointee needs no metadata: the answer is a constant.
        if ty.is_sized(tcx, typing_env()) {
            let Ok(layout) = tcx.layout_of(typing_env().as_query_input(ty)) else {
                return self.unsupported(format!("`{ty}` has no layout"));
            };
            let bytes = if size { layout.size.bytes() } else { layout.align.bytes() };
            return Outcome::Value(self.usize_literal(bytes));
        }

        match ty.kind() {
            ty::Slice(element) => {
                let Ok(layout) = tcx.layout_of(typing_env().as_query_input(element)) else {
                    return self.unsupported(format!("`{element}` has no layout"));
                };
                if !size {
                    return Outcome::Value(self.usize_literal(layout.align.bytes()));
                }
                // `{ buf, off, len }`: the element count times the element size.
                let len = jsast::member(self.arg(0), "len");
                Outcome::Value(match layout.size.bytes() {
                    1 => len,
                    stride => jsast::binary(JsBinOp::Mul, len, jsast::num(stride as f64)),
                })
            }
            // A `&str` is a JavaScript string, whose size is the number of bytes it encodes to
            // rather than the number of UTF-16 code units it is stored as — the two agree only for
            // ASCII. `__rt.str_len` is the same answer `PtrMetadata` gives (`place.rs`).
            ty::Str => Outcome::Value(if size {
                crate::ptr::str_len(self.arg(0))
            } else {
                self.usize_literal(1)
            }),
            // `{ ptr, meta }`, where `meta` is the vtable array.
            ty::Dynamic(..) => {
                let slot = if size { VTABLE_SIZE_SLOT } else { VTABLE_ALIGN_SLOT };
                Outcome::Value(jsast::index(jsast::member(self.arg(0), "meta"), jsast::num(slot)))
            }
            _ => match crate::value::unsized_tail(tcx, ty) {
                Some(tail) => self.size_of_tail(ty, tail, size),
                None => {
                    self.unsupported(format!("the size of `{ty}` is not known to rustc_codegen_js"))
                }
            },
        }
    }

    /// `size_of_val` / `align_of_val` of a **struct with an unsized tail**, whose pointer is
    /// `{ ptr, meta }` (`value/`).
    ///
    /// The size is the offset of the tail field plus the tail the metadata measures, which is the
    /// layout's own answer with the run of elements filled in. Alignment is a property of the type
    /// alone, so the layout answers it outright.
    pub(super) fn size_of_tail(&self, ty: Ty<'tcx>, tail: Ty<'tcx>, size: bool) -> Outcome {
        let tcx = self.fx.tcx;
        let Ok(layout) = tcx.layout_of(typing_env().as_query_input(ty)) else {
            return self.unsupported(format!("`{ty}` has no layout"));
        };
        let leaf = value::leaf_unsized_tail(tcx, tail);
        match leaf.kind() {
            ty::Slice(element) => {
                if !size {
                    return Outcome::Value(self.usize_literal(layout.align.bytes()));
                }
                let Ok(element) = tcx.layout_of(typing_env().as_query_input(element)) else {
                    return self.unsupported(format!("`{tail}` has no layout"));
                };
                let prefix = self.usize_literal(layout.size.bytes());
                let meta = jsast::member(self.arg(0), "meta");
                let tail_bytes = match element.size.bytes() {
                    1 => meta,
                    stride => jsast::binary(JsBinOp::Mul, meta, jsast::num(stride as f64)),
                };
                Outcome::Value(jsast::binary(JsBinOp::Add, prefix, tail_bytes))
            }
            ty::Str => {
                if !size {
                    return Outcome::Value(self.usize_literal(layout.align.bytes()));
                }
                let prefix = self.usize_literal(layout.size.bytes());
                let meta = jsast::member(self.arg(0), "meta");
                Outcome::Value(jsast::binary(JsBinOp::Add, prefix, meta))
            }
            ty::Dynamic(..) => {
                let meta = self.temp(jsast::member(self.arg(0), "meta"));
                let tail_align = jsast::index(meta.clone(), jsast::num(VTABLE_ALIGN_SLOT));
                let prefix_align = self.usize_literal(layout.align.bytes());
                let align_expr = jsast::method_call(
                    jsast::id("Math"),
                    "max",
                    vec![prefix_align, tail_align.clone()],
                );
                if !size {
                    return Outcome::Value(align_expr);
                }
                let prefix = self.usize_literal(layout.size.bytes());
                let tail_size = jsast::index(meta, jsast::num(VTABLE_SIZE_SLOT));
                // Align prefix up to `tail_align`, add `tail_size`, then round up to `align`.
                let align_up = |val: Expr, a: Expr| {
                    let mask = jsast::binary(JsBinOp::Sub, a, jsast::num(1));
                    jsast::binary(
                        JsBinOp::BitAnd,
                        jsast::binary(JsBinOp::Add, val, mask.clone()),
                        jsast::bit_not(mask),
                    )
                };
                let unaligned_total =
                    jsast::binary(JsBinOp::Add, align_up(prefix, tail_align), tail_size);
                Outcome::Value(align_up(unaligned_total, align_expr))
            }
            _ => self.unsupported(format!(
                "the size of a struct with a `{tail}` tail is not known to rustc_codegen_js: only \
                 a slice or `dyn` tail has a known layout"
            )),
        }
    }

    // ---------------------------------------------------------------------------------------
    // Control and compiler hints
    // ---------------------------------------------------------------------------------------
}
