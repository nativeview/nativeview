//! Sectioned document reader state machine ([`DocumentReaderState`], [`DocumentReaderHandle`])
//! and two-column [`DocumentReader`] view with sticky outline rail, margin-number gutter, and
//! annotation badges.

pub mod block;
pub mod outline;
pub mod state;
pub mod view;

pub use block::ReaderBlockRenderContext;
pub use state::{
    use_document_reader, DocumentReaderAction, DocumentReaderHandle, DocumentReaderState,
    OutlineItem, ReaderBadge, ReaderBlock,
};
pub use view::{DocumentReader, DEFAULT_READER_MEASURE_PX};
