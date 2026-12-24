//! Repository source indexing, Rust module-tree resolution, LOC counting, and language lexing.

pub mod files;
pub mod lexer;
pub mod lines;
pub mod memo;
pub(crate) mod parallel;
pub mod repo_index;
pub mod rust_modules;
