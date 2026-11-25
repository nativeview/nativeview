//! `view!`: compiles rsx-like markup into static NVE1 template bytes + fine-grained slots.
//! All logic lives in `nve-view-compiler` so the dev server produces identical template bytes.

use proc_macro::{Span, TokenStream};

#[proc_macro]
pub fn view(input: TokenStream) -> TokenStream {
    let site = Span::call_site();
    let site = nve_view_compiler::Site { file: site.file(), line: site.line() as u32, column: site.column() as u32 };
    nve_view_compiler::expand(input.into(), site).into()
}
