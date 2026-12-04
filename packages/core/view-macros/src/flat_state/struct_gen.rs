//! Struct codegen for `#[derive(FlatState)]` (unit, tuple, named; fixed-width fast path +
//! variable-width bounds-checked field directory).

use nativeview_hash::xxh64;
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use syn::{DataStruct, DeriveInput, Fields, Index, Type, Visibility};

use super::{add_trait_bounds, split_view_generics};

pub(super) fn generate_struct(
    input: &DeriveInput,
    data: &DataStruct,
    view_only: bool,
) -> syn::Result<TokenStream> {
    let name = &input.ident;
    let vis = &input.vis;
    let flat_generics =
        add_trait_bounds(&input.generics, quote! { ::nativeview_reactive::FlatState });
    let owned_generics = add_trait_bounds(
        &input.generics,
        quote! { ::nativeview_reactive::FlatStateOwned },
    );
    let (flat_impl_gen, ty_gen, flat_where) = flat_generics.split_for_impl();
    let (owned_impl_gen, _, owned_where) = owned_generics.split_for_impl();

    let field_count = data.fields.len();
    if field_count == 0 {
        let sig = format!("nv.flat.unit:{name}");
        let base_tag = xxh64(sig.as_bytes(), 0);
        let ctor = match &data.fields {
            Fields::Unit => quote! { Self },
            Fields::Named(_) => quote! { Self {} },
            Fields::Unnamed(_) => quote! { Self() },
        };
        let owned_impl = (!view_only).then(|| {
            quote! {
                impl #owned_impl_gen ::nativeview_reactive::FlatStateOwned for #name #ty_gen #owned_where {
                    #[inline]
                    fn from_slab(_data: ::nativeview_reactive::SlabData<'_>) -> Self {
                        #ctor
                    }
                    #[inline]
                    fn decode_words(_words: &[u32]) -> ::core::option::Option<(Self, usize)> {
                        ::core::option::Option::Some((#ctor, 0))
                    }
                }
            }
        });
        return Ok(quote! {
            impl #flat_impl_gen ::nativeview_reactive::FlatState for #name #ty_gen #flat_where {
                const TYPE_TAG: u64 = #base_tag;
                const FIXED_WORDS: ::core::option::Option<usize> = ::core::option::Option::Some(0);
                type View<'__nv_a> = Self;

                #[inline]
                fn write_to_slab(&self, _words_out: &mut ::std::vec::Vec<u32>, _bytes_out: &mut ::std::vec::Vec<u8>) {}
                #[inline]
                fn validate_slab_bytes(data: ::nativeview_reactive::SlabData<'_>) -> bool {
                    ::core::matches!(data, ::nativeview_reactive::SlabData::Words([]))
                }
                #[inline]
                fn view_from_slab<'__nv_a>(_data: ::nativeview_reactive::SlabData<'__nv_a>) -> Self::View<'__nv_a> {
                    #ctor
                }
                #[inline]
                fn encode_words(&self, _out: &mut ::std::vec::Vec<u32>) {}
                #[inline]
                fn validate_words(_words: &[u32]) -> ::core::option::Option<usize> {
                    ::core::option::Option::Some(0)
                }
                #[inline]
                fn view_from_words<'__nv_a>(_words: &'__nv_a [u32]) -> (Self::View<'__nv_a>, usize) {
                    (#ctor, 0)
                }
            }
            #owned_impl
        });
    }

    let view_name = format_ident!("{name}View");
    let is_named = matches!(data.fields, Fields::Named(_));

    let mut sig = format!("nv.flat.struct:{name}:");
    let mut field_tys: Vec<&Type> = Vec::with_capacity(field_count);
    let mut field_vis: Vec<&Visibility> = Vec::with_capacity(field_count);
    let mut field_idents: Vec<Option<&Ident>> = Vec::with_capacity(field_count);
    let mut field_vars: Vec<Ident> = Vec::with_capacity(field_count);
    let mut field_accessors: Vec<TokenStream> = Vec::with_capacity(field_count);

    for (idx, f) in data.fields.iter().enumerate() {
        field_tys.push(&f.ty);
        field_vis.push(&f.vis);
        field_idents.push(f.ident.as_ref());
        field_vars.push(format_ident!("__nv_f{idx}"));
        if let Some(ref id) = f.ident {
            sig.push_str(&id.to_string());
            sig.push(',');
            field_accessors.push(quote! { self.#id });
        } else {
            sig.push_str(&idx.to_string());
            sig.push(',');
            let index = Index::from(idx);
            field_accessors.push(quote! { self.#index });
        }
    }
    let base_tag = xxh64(sig.as_bytes(), 0);
    let field_indices_u64: Vec<u64> = (0..field_count as u64).collect();

    let (lt_def, lt_arg, ty_def, ty_arg, const_def, const_arg) =
        split_view_generics(&flat_generics);
    let view_def = if is_named {
        let defs = field_idents
            .iter()
            .zip(&field_vis)
            .zip(&field_tys)
            .map(|((id, v), ty)| {
                quote! { #v #id: <#ty as ::nativeview_reactive::FlatState>::View<'__nv_a> }
            });
        quote! {
            #[allow(dead_code)]
            #vis struct #view_name<'__nv_a, #(#lt_def,)* #(#ty_def,)* #(#const_def,)*> #flat_where {
                #(#defs,)*
            }
        }
    } else {
        let defs = field_vis.iter().zip(&field_tys).map(|(v, ty)| {
            quote! { #v <#ty as ::nativeview_reactive::FlatState>::View<'__nv_a> }
        });
        quote! {
            #[allow(dead_code)]
            #vis struct #view_name<'__nv_a, #(#lt_def,)* #(#ty_def,)* #(#const_def,)*>(#(#defs,)*) #flat_where;
        }
    };

    let view_ty = quote! { #view_name<'__nv_a, #(#lt_arg,)* #(#ty_arg,)* #(#const_arg,)*> };

    let view_clone_impl = {
        let clone_preds = field_tys.iter().map(|ty| {
            quote! { <#ty as ::nativeview_reactive::FlatState>::View<'__nv_a>: ::core::clone::Clone }
        });
        let copy_preds = field_tys.iter().map(|ty| {
            quote! { <#ty as ::nativeview_reactive::FlatState>::View<'__nv_a>: ::core::marker::Copy }
        });
        let existing_preds = flat_where.and_then(|w| {
            if w.predicates.is_empty() {
                None
            } else {
                let p = &w.predicates;
                Some(quote! { #p, })
            }
        });
        let clone_body = if is_named {
            let fs = field_idents
                .iter()
                .map(|id| quote! { #id: ::core::clone::Clone::clone(&self.#id) });
            quote! { #view_name { #(#fs,)* } }
        } else {
            let fs = (0..field_count).map(|i| {
                let idx = Index::from(i);
                quote! { ::core::clone::Clone::clone(&self.#idx) }
            });
            quote! { #view_name(#(#fs,)*) }
        };
        quote! {
            impl<'__nv_a, #(#lt_def,)* #(#ty_def,)* #(#const_def,)*> ::core::clone::Clone
                for #view_ty
            where
                #existing_preds
                #(#clone_preds,)*
            {
                #[inline]
                fn clone(&self) -> Self {
                    #clone_body
                }
            }

            impl<'__nv_a, #(#lt_def,)* #(#ty_def,)* #(#const_def,)*> ::core::marker::Copy
                for #view_ty
            where
                #existing_preds
                #(#copy_preds,)*
            {}
        }
    };

    let construct_view = if is_named {
        let inits = field_idents
            .iter()
            .zip(&field_vars)
            .map(|(id, v)| quote! { #id: #v });
        quote! { #view_name { #(#inits,)* } }
    } else {
        quote! { #view_name(#(#field_vars,)*) }
    };

    let construct_self = if is_named {
        let inits = field_idents
            .iter()
            .zip(&field_vars)
            .map(|(id, v)| quote! { #id: #v });
        quote! { Self { #(#inits,)* } }
    } else {
        quote! { Self(#(#field_vars,)*) }
    };

    let dir_words: usize = field_count * 2;
    let dir_offs: Vec<usize> = (0..field_count).map(|i| i * 2).collect();
    let dir_lens: Vec<usize> = (0..field_count).map(|i| i * 2 + 1).collect();
    let last_dir_off: usize = (field_count - 1) * 2;
    let last_dir_len: usize = (field_count - 1) * 2 + 1;

    let owned_impl = (!view_only).then(|| {
        quote! {
            impl #owned_impl_gen ::nativeview_reactive::FlatStateOwned for #name #ty_gen #owned_where {
                #[inline]
                fn from_slab(data: ::nativeview_reactive::SlabData<'_>) -> Self {
                    <Self as ::nativeview_reactive::FlatStateOwned>::decode_words(
                        data.as_words().unwrap_or(&[]),
                    )
                    .expect("validated FlatState slab words")
                    .0
                }

                fn decode_words(words: &[u32]) -> ::core::option::Option<(Self, usize)> {
                    if <Self as ::nativeview_reactive::FlatState>::FIXED_WORDS.is_some() {
                        let mut cursor: usize = 0;
                        #(
                            let (#field_vars, __nv_used) =
                                <#field_tys as ::nativeview_reactive::FlatStateOwned>::decode_words(
                                    words.get(cursor..)?,
                                )?;
                            cursor = cursor.checked_add(__nv_used)?;
                        )*
                        ::core::option::Option::Some((#construct_self, cursor))
                    } else {
                        let header_end: usize = #dir_words;
                        if words.len() < header_end {
                            return ::core::option::Option::None;
                        }
                        let mut cursor: usize = header_end;
                        #(
                            let #field_vars = {
                                let off = *words.get(#dir_offs)? as usize;
                                let len = *words.get(#dir_lens)? as usize;
                                if off != cursor {
                                    return ::core::option::Option::None;
                                }
                                let end = off.checked_add(len)?;
                                if end > words.len() {
                                    return ::core::option::Option::None;
                                }
                                let (val, used) =
                                    <#field_tys as ::nativeview_reactive::FlatStateOwned>::decode_words(
                                        &words[off..end],
                                    )?;
                                if used != len {
                                    return ::core::option::Option::None;
                                }
                                cursor = end;
                                val
                            };
                        )*
                        ::core::option::Option::Some((#construct_self, cursor))
                    }
                }
            }
        }
    });

    Ok(quote! {
        #view_def
        #view_clone_impl

        impl #flat_impl_gen ::nativeview_reactive::FlatState for #name #ty_gen #flat_where {
            const TYPE_TAG: u64 = {
                let mut tag: u64 = #base_tag;
                #(
                    tag = ::nativeview_reactive::combine_type_tag(
                        b"nv.flat.field",
                        tag,
                        <#field_tys as ::nativeview_reactive::FlatState>::TYPE_TAG,
                        #field_indices_u64,
                    );
                )*
                tag
            };

            const FIXED_WORDS: ::core::option::Option<usize> = {
                let mut total: usize = 0;
                let mut fixed = true;
                #(
                    match <#field_tys as ::nativeview_reactive::FlatState>::FIXED_WORDS {
                        ::core::option::Option::Some(w) => {
                            total += w;
                        }
                        ::core::option::Option::None => {
                            fixed = false;
                        }
                    }
                )*
                if fixed {
                    ::core::option::Option::Some(total)
                } else {
                    ::core::option::Option::None
                }
            };

            type View<'__nv_a> = #view_ty;

            #[inline]
            fn write_to_slab(
                &self,
                words_out: &mut ::std::vec::Vec<u32>,
                _bytes_out: &mut ::std::vec::Vec<u8>,
            ) {
                self.encode_words(words_out);
            }

            #[inline]
            fn validate_slab_bytes(data: ::nativeview_reactive::SlabData<'_>) -> bool {
                match data {
                    ::nativeview_reactive::SlabData::Words(w) => {
                        Self::validate_words(w) == ::core::option::Option::Some(w.len())
                    }
                    ::nativeview_reactive::SlabData::Bytes(_) => false,
                }
            }

            #[inline]
            fn view_from_slab<'__nv_a>(
                data: ::nativeview_reactive::SlabData<'__nv_a>,
            ) -> Self::View<'__nv_a> {
                match data {
                    ::nativeview_reactive::SlabData::Words(w) => Self::view_from_words(w).0,
                    ::nativeview_reactive::SlabData::Bytes(_) => Self::view_from_words(&[]).0,
                }
            }

            fn encode_words(&self, out: &mut ::std::vec::Vec<u32>) {
                if Self::FIXED_WORDS.is_some() {
                    #(
                        ::nativeview_reactive::FlatState::encode_words(&#field_accessors, out);
                    )*
                } else {
                    let base = out.len();
                    out.resize(base + #dir_words, 0);
                    #(
                        {
                            let f_start = out.len();
                            ::nativeview_reactive::FlatState::encode_words(&#field_accessors, out);
                            let f_len = out.len() - f_start;
                            out[base + #dir_offs] = u32::try_from(f_start - base)
                                .expect("FlatState field offset overflow");
                            out[base + #dir_lens] = u32::try_from(f_len)
                                .expect("FlatState field length overflow");
                        }
                    )*
                }
            }

            fn validate_words(words: &[u32]) -> ::core::option::Option<usize> {
                if Self::FIXED_WORDS.is_some() {
                    let mut cursor: usize = 0;
                    #(
                        {
                            let used = <#field_tys as ::nativeview_reactive::FlatState>::validate_words(
                                words.get(cursor..)?,
                            )?;
                            cursor = cursor.checked_add(used)?;
                        }
                    )*
                    ::core::option::Option::Some(cursor)
                } else {
                    let header_end: usize = #dir_words;
                    if words.len() < header_end {
                        return ::core::option::Option::None;
                    }
                    let mut cursor: usize = header_end;
                    #(
                        {
                            let off = *words.get(#dir_offs)? as usize;
                            let len = *words.get(#dir_lens)? as usize;
                            if off != cursor {
                                return ::core::option::Option::None;
                            }
                            let end = off.checked_add(len)?;
                            if end > words.len() {
                                return ::core::option::Option::None;
                            }
                            if <#field_tys as ::nativeview_reactive::FlatState>::validate_words(
                                &words[off..end],
                            )? != len
                            {
                                return ::core::option::Option::None;
                            }
                            cursor = end;
                        }
                    )*
                    ::core::option::Option::Some(cursor)
                }
            }

            fn view_from_words<'__nv_a>(words: &'__nv_a [u32]) -> (Self::View<'__nv_a>, usize) {
                if Self::FIXED_WORDS.is_some() {
                    let mut cursor: usize = 0;
                    #(
                        let (#field_vars, __nv_used) =
                            <#field_tys as ::nativeview_reactive::FlatState>::view_from_words(
                                words.get(cursor..).unwrap_or(&[]),
                            );
                        cursor = cursor.saturating_add(__nv_used);
                    )*
                    (#construct_view, cursor)
                } else {
                    #(
                        let #field_vars = {
                            let off = words.get(#dir_offs).copied().unwrap_or(0) as usize;
                            let len = words.get(#dir_lens).copied().unwrap_or(0) as usize;
                            let slice = off
                                .checked_add(len)
                                .and_then(|end| words.get(off..end))
                                .unwrap_or(&[]);
                            <#field_tys as ::nativeview_reactive::FlatState>::view_from_words(slice).0
                        };
                    )*
                    let last_off = words.get(#last_dir_off).copied().unwrap_or(0) as usize;
                    let last_len = words.get(#last_dir_len).copied().unwrap_or(0) as usize;
                    let total = last_off.saturating_add(last_len);
                    (#construct_view, total)
                }
            }
        }

        #owned_impl
    })
}
