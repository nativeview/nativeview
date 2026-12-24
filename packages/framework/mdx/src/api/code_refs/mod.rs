//! Multi-language code references: identifiers of a Rust, Swift, Kotlin, Dart, C++, or TypeScript
//! snippet (code block, API signature, or inline code) resolved to API items, members, crates,
//! and official standard-library docs via Tree-sitter CST analysis at compile/SSG time
//! (`feature = "compile"`), plus [`overlay_code_refs`] to cut highlighted lines at those ranges.

#[cfg(all(feature = "compile", not(target_arch = "wasm32")))]
mod bindings;
mod overlay;
#[cfg(feature = "compile")]
mod std_urls;
#[cfg(all(feature = "compile", not(target_arch = "wasm32")))]
mod ts_engine;

use std::ops::Range;

pub use overlay::{LinkedRun, highlighted_source, overlay_code_refs};
#[cfg(feature = "compile")]
pub use std_urls::{rust_std_doc_url, std_doc_url};

use crate::api::{ApiCrate, ApiIndex, ApiScope, ResolvedApiLink};

/// Target of one [`CodeRef`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodeRefTarget<'a> {
    /// A documented API item or member.
    Api(ResolvedApiLink<'a>),
    /// An indexed crate (`nativeview_camera` in `use nativeview_camera::…`).
    Crate(&'a ApiCrate),
    /// A standard-library type or primitive (official docs URL for the snippet's language).
    Std(&'a str),
}

impl<'a> CodeRefTarget<'a> {
    /// The API link, if this target is an API item or member.
    #[must_use]
    pub fn into_api(self) -> Option<ResolvedApiLink<'a>> {
        match self {
            Self::Api(link) => Some(link),
            Self::Crate(_) | Self::Std(_) => None,
        }
    }
}

/// One resolved identifier in a code snippet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeRef<'a> {
    /// Byte range of the identifier in the snippet.
    pub range: Range<usize>,
    /// What the identifier refers to.
    pub target: CodeRefTarget<'a>,
}

impl ApiIndex {
    /// Resolve every identifier of `source` (in `scope.language`) that names an indexed crate,
    /// item, or member, or a language standard-library type, in source order.
    ///
    /// Browser builds carry no analyzer and return the links stored in the crate's API shard.
    #[must_use]
    pub fn resolve_code_refs(&self, source: &str, scope: &ApiScope) -> Vec<CodeRef<'_>> {
        #[cfg(all(feature = "compile", not(target_arch = "wasm32")))]
        {
            ts_engine::analyze(self, source, scope)
        }
        #[cfg(not(all(feature = "compile", not(target_arch = "wasm32"))))]
        {
            self.stored_code_refs(source, scope)
        }
    }
}
