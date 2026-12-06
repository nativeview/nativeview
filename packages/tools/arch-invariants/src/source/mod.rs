//! Repository source indexing, Rust module-tree resolution, LOC counting, and language lexing.

pub mod files;
pub mod lexer;
pub mod repo_index;
pub mod rust_modules;
mod span_cache;
