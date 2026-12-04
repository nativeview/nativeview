//! Enum codegen for `#[derive(FlatState)]` (unit-only fast path `FIXED_WORDS = Some(1)` +
//! payload variants with zero-copy `<Name>View<'a>`).

use nativeview_hash::xxh64;
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use syn::{DataEnum, DeriveInput, Fields, Type};

use super::{add_trait_bounds, const_generic_tag_mixes, split_view_generics};

pub(super) fn generate_enum(
    input: &DeriveInput,
    data: &DataEnum,
    view_only: bool,
) -> syn::Result<TokenStream> {
    if data.variants.is_empty() {
        return Err(syn::Error::new_spanned(
            &input.ident,
            "`#[derive(FlatState)]` requires at least one enum variant",
        ));
    }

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
    let const_mixes = const_generic_tag_mixes(&input.generics);

    let all_unit = data.variants.iter().all(|v| v.fields.is_empty());
    let view_name = format_ident!("{name}View");

    let mut sig = format!("nv.flat.enum:{name}:");
    let mut all_field_tys: Vec<&Type> = Vec::new();
    let mut all_field_mix: Vec<u64> = Vec::new();
    for (vi, v) in data.variants.iter().enumerate() {
        sig.push_str(&v.ident.to_string());
        sig.push('(');
        for (fi, f) in v.fields.iter().enumerate() {
            if let Some(ref id) = f.ident {
                sig.push_str(&id.to_string());
                sig.push(',');
            } else {
                sig.push_str(&fi.to_string());
                sig.push(',');
            }
            all_field_tys.push(&f.ty);
            all_field_mix.push(((vi as u64) << 32) | (fi as u64));
        }
        sig.push_str(");");
    }
    let base_tag = xxh64(sig.as_bytes(), 0);

    let (lt_def, lt_arg, ty_def, ty_arg, const_def, const_arg) =
        split_view_generics(&flat_generics);
    let (view_def_tokens, view_ty, view_prefix) = if all_unit {
        (quote! {}, quote! { Self }, quote! { Self })
    } else {
        let mut variants_def = Vec::with_capacity(data.variants.len());
        let mut clone_arms = Vec::with_capacity(data.variants.len());
        for v in &data.variants {
            let v_ident = &v.ident;
            match &v.fields {
                Fields::Unit => {
                    variants_def.push(quote! { #v_ident });
                    clone_arms.push(quote! { Self::#v_ident => Self::#v_ident });
                }
                Fields::Unnamed(u) => {
                    let tys = u.unnamed.iter().map(|f| {
                        let ty = &f.ty;
                        quote! { <#ty as ::nativeview_reactive::FlatState>::View<'__nv_a> }
                    });
                    let vars: Vec<Ident> = (0..u.unnamed.len())
                        .map(|i| format_ident!("__nv_c{i}"))
                        .collect();
                    variants_def.push(quote! { #v_ident(#(#tys),*) });
                    clone_arms.push(quote! {
                        Self::#v_ident(#(#vars),*) => Self::#v_ident(#(::core::clone::Clone::clone(#vars)),*)
                    });
                }
                Fields::Named(n) => {
                    let fs = n.named.iter().map(|f| {
                        let id = &f.ident;
                        let ty = &f.ty;
                        quote! { #id: <#ty as ::nativeview_reactive::FlatState>::View<'__nv_a> }
                    });
                    let f_idents: Vec<&Ident> =
                        n.named.iter().filter_map(|f| f.ident.as_ref()).collect();
                    variants_def.push(quote! { #v_ident { #(#fs,)* } });
                    clone_arms.push(quote! {
                        Self::#v_ident { #(#f_idents),* } => Self::#v_ident {
                            #(#f_idents: ::core::clone::Clone::clone(#f_idents),)*
                        }
                    });
                }
            }
        }
        let vt = quote! { #view_name<'__nv_a, #(#lt_arg,)* #(#ty_arg,)* #(#const_arg,)*> };
        let existing_preds: Vec<_> = flat_where
            .map(|w| w.predicates.iter().collect())
            .unwrap_or_default();
        let clone_preds = all_field_tys.iter().map(|ty| {
            quote! { <#ty as ::nativeview_reactive::FlatState>::View<'__nv_a>: ::core::clone::Clone }
        });
        let copy_preds = all_field_tys.iter().map(|ty| {
            quote! { <#ty as ::nativeview_reactive::FlatState>::View<'__nv_a>: ::core::marker::Copy }
        });
        let def = quote! {
            #[allow(dead_code)]
            #vis enum #view_name<'__nv_a, #(#lt_def,)* #(#ty_def,)* #(#const_def,)*> #flat_where {
                #(#variants_def,)*
            }

            impl<'__nv_a, #(#lt_def,)* #(#ty_def,)* #(#const_def,)*> ::core::clone::Clone
                for #vt
            where
                #(#existing_preds,)*
                #(#clone_preds,)*
            {
                #[inline]
                fn clone(&self) -> Self {
                    match self {
                        #(#clone_arms,)*
                    }
                }
            }

            impl<'__nv_a, #(#lt_def,)* #(#ty_def,)* #(#const_def,)*> ::core::marker::Copy
                for #vt
            where
                #(#existing_preds,)*
                #(#copy_preds,)*
            {}
        };
        (def, vt, quote! { #view_name })
    };

    let mut encode_arms = Vec::with_capacity(data.variants.len());
    let mut validate_arms = Vec::with_capacity(data.variants.len());
    let mut view_arms = Vec::with_capacity(data.variants.len());
    let mut decode_arms = Vec::with_capacity(data.variants.len());
    let mut fallback_view = TokenStream::new();

    for (vi, v) in data.variants.iter().enumerate() {
        let disc = u32::try_from(vi).map_err(|_| {
            syn::Error::new_spanned(&v.ident, "too many enum variants for `FlatState`")
        })?;
        let v_ident = &v.ident;

        match &v.fields {
            Fields::Unit => {
                encode_arms.push(quote! {
                    Self::#v_ident => {
                        out.push(#disc);
                    }
                });
                validate_arms.push(quote! {
                    #disc => ::core::option::Option::Some(1),
                });
                view_arms.push(quote! {
                    #disc => (#view_prefix::#v_ident, 1),
                });
                decode_arms.push(quote! {
                    #disc => ::core::option::Option::Some((Self::#v_ident, 1)),
                });
                if vi == 0 {
                    fallback_view = quote! { (#view_prefix::#v_ident, 1usize.min(words.len())) };
                }
            }
            Fields::Unnamed(u) => {
                let vars: Vec<Ident> = (0..u.unnamed.len())
                    .map(|i| format_ident!("__nv_f{i}"))
                    .collect();
                let tys: Vec<&Type> = u.unnamed.iter().map(|f| &f.ty).collect();
                encode_arms.push(quote! {
                    Self::#v_ident(#(#vars),*) => {
                        out.push(#disc);
                        #(::nativeview_reactive::FlatState::encode_words(#vars, out);)*
                    }
                });
                validate_arms.push(quote! {
                    #disc => {
                        let mut cursor: usize = 1;
                        #(
                            {
                                let used = <#tys as ::nativeview_reactive::FlatState>::validate_words(
                                    words.get(cursor..)?,
                                )?;
                                cursor = cursor.checked_add(used)?;
                            }
                        )*
                        ::core::option::Option::Some(cursor)
                    }
                });
                let view_body = quote! {
                    let mut cursor: usize = 1;
                    #(
                        let (#vars, __nv_used) =
                            <#tys as ::nativeview_reactive::FlatState>::view_from_words(
                                words.get(cursor..).unwrap_or(&[]),
                            );
                        cursor = cursor.saturating_add(__nv_used);
                    )*
                    (#view_prefix::#v_ident(#(#vars),*), cursor)
                };
                view_arms.push(quote! { #disc => { #view_body } });
                if vi == 0 {
                    fallback_view = quote! { { #view_body } };
                }
                decode_arms.push(quote! {
                    #disc => {
                        let mut cursor: usize = 1;
                        #(
                            let (#vars, __nv_used) =
                                <#tys as ::nativeview_reactive::FlatStateOwned>::decode_words(
                                    words.get(cursor..)?,
                                )?;
                            cursor = cursor.checked_add(__nv_used)?;
                        )*
                        ::core::option::Option::Some((Self::#v_ident(#(#vars),*), cursor))
                    }
                });
            }
            Fields::Named(n) => {
                let f_idents: Vec<&Ident> =
                    n.named.iter().filter_map(|f| f.ident.as_ref()).collect();
                let vars: Vec<Ident> = (0..f_idents.len())
                    .map(|i| format_ident!("__nv_f{i}"))
                    .collect();
                let tys: Vec<&Type> = n.named.iter().map(|f| &f.ty).collect();
                encode_arms.push(quote! {
                    Self::#v_ident { #(#f_idents: #vars),* } => {
                        out.push(#disc);
                        #(::nativeview_reactive::FlatState::encode_words(#vars, out);)*
                    }
                });
                validate_arms.push(quote! {
                    #disc => {
                        let mut cursor: usize = 1;
                        #(
                            {
                                let used = <#tys as ::nativeview_reactive::FlatState>::validate_words(
                                    words.get(cursor..)?,
                                )?;
                                cursor = cursor.checked_add(used)?;
                            }
                        )*
                        ::core::option::Option::Some(cursor)
                    }
                });
                let view_body = quote! {
                    let mut cursor: usize = 1;
                    #(
                        let (#vars, __nv_used) =
                            <#tys as ::nativeview_reactive::FlatState>::view_from_words(
                                words.get(cursor..).unwrap_or(&[]),
                            );
                        cursor = cursor.saturating_add(__nv_used);
                    )*
                    (#view_prefix::#v_ident { #(#f_idents: #vars),* }, cursor)
                };
                view_arms.push(quote! { #disc => { #view_body } });
                if vi == 0 {
                    fallback_view = quote! { { #view_body } };
                }
                decode_arms.push(quote! {
                    #disc => {
                        let mut cursor: usize = 1;
                        #(
                            let (#vars, __nv_used) =
                                <#tys as ::nativeview_reactive::FlatStateOwned>::decode_words(
                                    words.get(cursor..)?,
                                )?;
                            cursor = cursor.checked_add(__nv_used)?;
                        )*
                        ::core::option::Option::Some((
                            Self::#v_ident { #(#f_idents: #vars),* },
                            cursor,
                        ))
                    }
                });
            }
        }
    }

    let fixed_words = if all_unit {
        quote! { ::core::option::Option::Some(1) }
    } else {
        quote! { ::core::option::Option::None }
    };

    let owned_impl = (!view_only).then(|| {
        quote! {
            impl #owned_impl_gen ::nativeview_reactive::FlatStateOwned for #name #ty_gen #owned_where {
                #[inline]
                fn from_slab(data: ::nativeview_reactive::SlabData<'_>) -> Self {
                    <Self as ::nativeview_reactive::FlatStateOwned>::decode_words(
                        data.as_words().unwrap_or(&[]),
                    )
                    .expect("validated FlatState enum slab words")
                    .0
                }

                fn decode_words(words: &[u32]) -> ::core::option::Option<(Self, usize)> {
                    match *words.first()? {
                        #(#decode_arms)*
                        _ => ::core::option::Option::None,
                    }
                }
            }
        }
    });

    let slab_adapters = super::slab_adapter_methods();

    Ok(quote! {
        #view_def_tokens

        impl #flat_impl_gen ::nativeview_reactive::FlatState for #name #ty_gen #flat_where {
            const TYPE_TAG: u64 = {
                #[allow(clippy::unnecessary_cast, clippy::cast_lossless)]
                {
                    let mut tag: u64 = #base_tag;
                    #(#const_mixes)*
                    #(
                        tag = ::nativeview_reactive::combine_type_tag(
                            b"nv.flat.variant_field",
                            tag,
                            <#all_field_tys as ::nativeview_reactive::FlatState>::TYPE_TAG,
                            #all_field_mix,
                        );
                    )*
                    tag
                }
            };

            const FIXED_WORDS: ::core::option::Option<usize> = #fixed_words;
            type View<'__nv_a> = #view_ty;

            #slab_adapters

            fn encode_words(&self, out: &mut ::std::vec::Vec<u32>) {
                match self {
                    #(#encode_arms)*
                }
            }

            fn validate_words(words: &[u32]) -> ::core::option::Option<usize> {
                match *words.first()? {
                    #(#validate_arms)*
                    _ => ::core::option::Option::None,
                }
            }

            fn view_from_words<'__nv_a>(words: &'__nv_a [u32]) -> (Self::View<'__nv_a>, usize) {
                match words.first().copied() {
                    ::core::option::Option::Some(disc) => match disc {
                        #(#view_arms)*
                        _ => #fallback_view,
                    },
                    ::core::option::Option::None => #fallback_view,
                }
            }
        }

        #owned_impl
    })
}
