//! Phase 5 Wave 0b real-runtime fixture exercising EXT-2 (`async fn` wire dispatch + cancel),
//! EXT-3 (push `#[event]` + `#[event(retained)]` for `impl = "rust"`), EXT-4 (serializable
//! `#[nv_hybrid_handle(close = "...")]` with RAII/use-after-close/double-close), and EXT-5
//! (recursive `#[nv_hybrid_tagged_enum]` with unit, tuple, named-struct, `Vec<Self>`, `Box<Self>`).

#[nativeview_hybrid_spec(namespace = "phase5_ext")]
pub mod ffi {
    /// Handle to an open document owned by the Rust service.
    #[nv_hybrid_handle(close = "close_doc")]
    pub struct DocHandle;

    /// Recursive algebraic AST node tagged union.
    #[nv_hybrid_tagged_enum]
    pub enum AstNode {
        /// Empty line break (unit variant, tag 0).
        Empty,
        /// Plain text leaf (single-element tuple variant, tag 1).
        Text(String),
        /// Source byte range (multi-element tuple variant, tag 2).
        Span(u32, u32),
        /// Paragraph holding nested child nodes (`Vec<AstNode>` recursion, tag 3).
        Paragraph {
            id: u32,
            children: Vec<AstNode>,
        },
        /// Hyperlink wrapping a boxed child node (`Box<AstNode>` recursion, tag 4).
        Link {
            href: String,
            body: Box<AstNode>,
        },
    }

    /// Stateful Rust service proving EXT-2, EXT-3, EXT-4, and EXT-5 end-to-end.
    #[nv_hybrid_module(name = "Phase5Ext", binding = "direct", impl = "rust")]
    pub trait Phase5ExtSpec {
        /// Opens a new document initialized with `title` and `root`, returning its handle.
        fn open_doc(&self, title: String, root: AstNode) -> Result<DocHandle, NvModStatus>;
        /// Reads the document's current AST node.
        fn read_doc(&self, doc: DocHandle) -> Result<AstNode, NvModStatus>;
        /// Replaces the document's AST, increments its revision, and pushes `on_doc_updated` + `on_last_status`.
        fn update_doc(&self, doc: DocHandle, root: AstNode) -> Result<u32, NvModStatus>;
        /// Computes a document summary asynchronously off-thread (`delay_ms == 9999` stays pending until cancelled).
        async fn summarize_async(&self, doc: DocHandle, delay_ms: u32) -> Result<String, NvModStatus>;
        /// Closes the document handle and frees its backing state.
        fn close_doc(&self, doc: DocHandle) -> Result<(), NvModStatus>;
        /// Returns the count of currently open handles (for RAII leak assertions).
        fn live_handle_count(&self) -> u32;

        /// Emitted whenever a document is updated.
        #[event]
        fn on_doc_updated(&self, doc_id: u64, revision: u32, node: AstNode);

        /// Retained status snapshot emitted on document mutations.
        #[event(retained)]
        fn on_last_status(&self, status: String);
    }
}
