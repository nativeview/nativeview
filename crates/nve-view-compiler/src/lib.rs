//! The `view!` template compiler, shared by the proc macro (`nve-view-macro`) and by tooling:
//! the dev server recompiles an edited file with [`compile_source`] and ships the changed
//! [`CompiledTemplate`]s as Tier-1 hot patches, byte-identical to what the macro embedded.

mod codegen;
mod parse;
mod style;

pub use codegen::CompiledTemplate;
use proc_macro2::TokenStream;
use syn::visit::Visit;

/// Where a `view!` invocation starts: `file` as `file!()` prints it, 1-based line and column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Site {
    pub file: String,
    pub line: u32,
    pub column: u32,
}

/// Stable template id: FNV-1a over `file:line:column:ordinal` (ordinal = template index inside
/// one invocation in traversal order: root, then `if` branches / `for` rows depth-first).
pub fn template_id(site: &Site, ordinal: u32) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let s = format!("{}:{}:{}:{}", site.file, site.line, site.column, ordinal);
    for b in s.bytes() {
        h = (h ^ b as u64).wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Expands one `view! { … }` body.
pub fn expand(input: TokenStream, site: Site) -> TokenStream {
    let run = || -> syn::Result<TokenStream> {
        let nodes: parse::Nodes = syn::parse2(input)?;
        let mut ctx = codegen::Ctx::new(site);
        codegen::compile_root(&mut ctx, &nodes.0)
    };
    run().unwrap_or_else(syn::Error::into_compile_error)
}

/// Compiles every `view!` invocation of a source file (what the dev server does on save).
pub fn compile_source(file: &str, src: &str) -> syn::Result<Vec<CompiledTemplate>> {
    struct V<'a> {
        file: &'a str,
        out: Vec<CompiledTemplate>,
        err: Option<syn::Error>,
    }
    impl<'ast> Visit<'ast> for V<'_> {
        fn visit_macro(&mut self, m: &'ast syn::Macro) {
            if m.path.segments.last().is_some_and(|s| s.ident == "view") {
                let start = m.path.segments.first().unwrap().ident.span().start();
                let site = Site { file: self.file.to_owned(), line: start.line as u32, column: start.column as u32 + 1 };
                let res = syn::parse2::<parse::Nodes>(m.tokens.clone()).and_then(|nodes| {
                    let mut ctx = codegen::Ctx::new(site);
                    codegen::compile_root(&mut ctx, &nodes.0)?;
                    Ok(ctx.templates)
                });
                match res {
                    Ok(t) => self.out.extend(t),
                    Err(e) => self.err = Some(e),
                }
            }
            syn::visit::visit_macro(self, m);
        }
    }
    let ast = syn::parse_file(src)?;
    let mut v = V { file, out: Vec::new(), err: None };
    v.visit_file(&ast);
    match v.err {
        Some(e) => Err(e),
        None => Ok(v.out),
    }
}

/// The templates one invocation compiles to (tests, tooling).
pub fn compile_templates(input: TokenStream, site: Site) -> syn::Result<Vec<CompiledTemplate>> {
    let nodes: parse::Nodes = syn::parse2(input)?;
    let mut ctx = codegen::Ctx::new(site);
    codegen::compile_root(&mut ctx, &nodes.0)?;
    Ok(ctx.templates)
}
