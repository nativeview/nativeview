//! `#[derive(FlatState)]` generating `nativeview_reactive::FlatState` (and `FlatStateOwned`)
//! with deterministic `XXH64` `TYPE_TAG`s, fixed-width zero-header fast paths, variable-width
//! bounds-checked directory validation, and zero-copy `View<'a>` projections.

mod enum_gen;
mod struct_gen;

use proc_macro2::TokenStream;
use quote::quote;
use syn::{Data, DeriveInput, GenericParam, Generics, Type, WherePredicate};

pub(crate) fn expand_flat_state(input: TokenStream) -> TokenStream {
    let derive_input = match syn::parse2::<DeriveInput>(input) {
        Ok(di) => di,
        Err(err) => return err.to_compile_error(),
    };
    match generate_flat_state(derive_input) {
        Ok(ts) => ts,
        Err(err) => err.to_compile_error(),
    }
}

fn has_view_only_attr(attrs: &[syn::Attribute]) -> syn::Result<bool> {
    let mut view_only = false;
    for attr in attrs {
        if !attr.path().is_ident("flat") {
            continue;
        }
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("view_only") {
                view_only = true;
                Ok(())
            } else {
                Err(meta.error("unsupported `#[flat(...)]` option; expected `view_only`"))
            }
        })?;
    }
    Ok(view_only)
}

fn generate_flat_state(input: DeriveInput) -> syn::Result<TokenStream> {
    let reactive = crate::crate_root::reactive_crate();
    let view_only = has_view_only_attr(&input.attrs)?;
    match &input.data {
        Data::Struct(s) => struct_gen::generate_struct(&input, s, view_only, &reactive),
        Data::Enum(e) => enum_gen::generate_enum(&input, e, view_only, &reactive),
        Data::Union(u) => Err(syn::Error::new_spanned(
            u.union_token,
            "`#[derive(FlatState)]` is not supported on `union` types",
        )),
    }
}

pub(super) fn slab_adapter_methods(reactive: &TokenStream) -> TokenStream {
    quote! {
        #[inline]
        fn write_to_slab(
            &self,
            words_out: &mut ::std::vec::Vec<u32>,
            _bytes_out: &mut ::std::vec::Vec<u8>,
        ) {
            self.encode_words(words_out);
        }

        #[inline]
        fn view_from_slab<'__nv_a>(
            data: #reactive::SlabData<'__nv_a>,
        ) -> Self::View<'__nv_a> {
            match data {
                #reactive::SlabData::Words(w) => Self::view_from_words(w).0,
                #reactive::SlabData::Bytes(_) => Self::view_from_words(&[]).0,
            }
        }
    }
}

pub(super) fn add_trait_bounds(generics: &Generics, trait_path: TokenStream) -> Generics {
    let mut g = generics.clone();
    let has_type_params = generics
        .params
        .iter()
        .any(|p| matches!(p, GenericParam::Type(_)));
    if has_type_params {
        let where_clause = g.make_where_clause();
        for param in &generics.params {
            if let GenericParam::Type(tp) = param {
                let ident = &tp.ident;
                let pred: WherePredicate = syn::parse_quote! { #ident: #trait_path };
                where_clause.predicates.push(pred);
            }
        }
    }
    g
}

pub(super) type SplitViewGenerics = (
    Vec<TokenStream>,
    Vec<TokenStream>,
    Vec<TokenStream>,
    Vec<TokenStream>,
    Vec<TokenStream>,
    Vec<TokenStream>,
);

pub(super) fn split_view_generics(generics: &Generics) -> SplitViewGenerics {
    let mut lt_def = Vec::new();
    let mut lt_arg = Vec::new();
    let mut ty_def = Vec::new();
    let mut ty_arg = Vec::new();
    let mut const_def = Vec::new();
    let mut const_arg = Vec::new();
    for param in &generics.params {
        match param {
            GenericParam::Lifetime(lt) => {
                lt_def.push(quote! { #lt });
                let l = &lt.lifetime;
                lt_arg.push(quote! { #l });
            }
            GenericParam::Type(tp) => {
                let id = &tp.ident;
                let mut stripped = tp.clone();
                stripped.eq_token = None;
                stripped.default = None;
                ty_def.push(quote! { #stripped });
                ty_arg.push(quote! { #id });
            }
            GenericParam::Const(cp) => {
                let id = &cp.ident;
                let mut stripped = cp.clone();
                stripped.eq_token = None;
                stripped.default = None;
                const_def.push(quote! { #stripped });
                const_arg.push(quote! { #id });
            }
        }
    }
    (lt_def, lt_arg, ty_def, ty_arg, const_def, const_arg)
}

/// Generates `const TYPE_TAG` mixing statements for every `const N: ...` generic parameter so
/// monomorphizations like `Grid<2>` and `Grid<4>` receive distinct `TYPE_TAG`s.
pub(super) fn const_generic_tag_mixes(
    generics: &Generics,
    reactive: &TokenStream,
) -> Vec<TokenStream> {
    let mut mixes = Vec::new();
    let mut const_idx = 0u64;
    for param in &generics.params {
        if let GenericParam::Const(cp) = param {
            let ident = &cp.ident;
            let is_128 = matches!(
                &cp.ty,
                Type::Path(tp) if tp.qself.is_none()
                    && tp.path.segments.last().is_some_and(|s| s.ident == "u128" || s.ident == "i128")
            );
            if is_128 {
                mixes.push(quote! {
                    tag = #reactive::combine_type_tag(
                        b"nv.flat.const_param_lo",
                        tag,
                        (#ident as u64),
                        #const_idx,
                    );
                    tag = #reactive::combine_type_tag(
                        b"nv.flat.const_param_hi",
                        tag,
                        ((#ident >> 64) as u64),
                        #const_idx,
                    );
                });
            } else {
                mixes.push(quote! {
                    tag = #reactive::combine_type_tag(
                        b"nv.flat.const_param",
                        tag,
                        (#ident as u64),
                        #const_idx,
                    );
                });
            }
            const_idx += 1;
        }
    }
    mixes
}
