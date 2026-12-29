//! Domain-neutral sans-IO find-in-page engine for virtualized lists.
//!
//! Searches offscreen rows via [`VirtualFindSource`] with zero UI mounting, Unicode-safe
//! char-boundary byte ranges, optional ASCII/Unicode case folding and whole-word matching,
//! bounded match caps, and incremental chunked scanning.

mod engine;
mod matcher;
mod types;

pub use engine::VirtualFindEngine;
pub use types::{
    FnFindSource, ItemFindHighlights, VirtualFindMatch, VirtualFindMatches, VirtualFindOptions,
    VirtualFindQuery, VirtualFindSource, VirtualFindStatus, VisitorFindSource,
};
