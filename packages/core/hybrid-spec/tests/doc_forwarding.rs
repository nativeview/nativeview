//! Verifies that `///` docs on modules, sync/async methods (including indented code examples),
//! and event parameters are forwarded onto generated `Direct<Name>Client` items and event structs.

use nativeview_hybrid_spec::{generate_hybrid_rust, parse_hybrid_rust_spec};

const SPEC: &str = r#"
#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "demo")]
pub mod ffi {
    /// Demo camera-like service for testing doc forwarding.
    ///
    /// Handles capture sessions and device controls.
    #[nv_hybrid_module(
        name = "Demo",
        binding = "direct",
        impl = "host",
        interface_id = 0x5599,
        surface_scoped = true
    )]
    pub trait DemoSpec {
        /// Lists available capture devices.
        ///
        /// ```no_run
        /// let count = 1 + 1;
        /// if count == 2 {
        ///     assert_eq!(count, 2);
        /// }
        /// ```
        fn list_devices(&self) -> Result<u32, NvModStatus>;

        /// Opens a session and returns a non-zero `session_id`.
        async fn open_session(&self, quality: u8) -> Result<u32, NvModStatus>;

        /// Fired whenever a session progresses.
        #[event]
        fn progress(
            &self,
            /// Active session identifier returned by `open_session`.
            session_id: u32,
            /// Elapsed capture time in milliseconds.
            duration_ms: u64,
        );
    }
}
"#;

#[test]
fn forwards_module_method_and_event_field_docs_onto_direct_client() {
    let spec = parse_hybrid_rust_spec(SPEC).expect("parse spec");
    let rust = generate_hybrid_rust(&spec).expect("generate rust").content;

    // 1. Module doc forwarded onto `pub struct DirectDemoClient` alongside usage note.
    let struct_pos = rust
        .find("pub struct DirectDemoClient(")
        .expect("DirectDemoClient struct emitted");
    let struct_prefix = &rust[struct_pos.saturating_sub(420)..struct_pos];
    assert!(
        struct_prefix.contains("/// Demo camera-like service for testing doc forwarding."),
        "module doc first line missing on DirectDemoClient:\n{struct_prefix}"
    );
    assert!(
        struct_prefix.contains("/// Handles capture sessions and device controls."),
        "module doc second line missing on DirectDemoClient:\n{struct_prefix}"
    );
    assert!(
        struct_prefix.contains("use_direct_host().client::<DirectDemoClient>()"),
        "usage note missing on DirectDemoClient:\n{struct_prefix}"
    );

    // 2. Inherent `impl DirectDemoClient` methods carry method docs (both sync and async) and preserve code indentation.
    let impl_pos = rust
        .find("impl DirectDemoClient {")
        .expect("inherent impl DirectDemoClient emitted");
    let impl_end = rust[impl_pos..]
        .find("\n}\n")
        .map(|off| impl_pos + off)
        .expect("inherent impl closes");
    let client_impl = &rust[impl_pos..impl_end];

    assert!(
        client_impl.contains("/// Lists available capture devices."),
        "sync method doc missing on DirectDemoClient:\n{client_impl}"
    );
    assert!(
        client_impl.contains("///     assert_eq!(count, 2);"),
        "indented code example line lost indentation:\n{client_impl}"
    );
    assert!(
        client_impl.contains("/// Opens a session and returns a non-zero `session_id`."),
        "async method doc missing on DirectDemoClient:\n{client_impl}"
    );
    assert!(
        client_impl.contains("/// Cancels an in-flight async request"),
        "cancel doc missing on DirectDemoClient:\n{client_impl}"
    );

    // 3. Advanced / host-side constructors clearly marked.
    for ctor in ["pub fn from_owned_ops", "pub unsafe fn from_static_ops", "pub unsafe fn from_env"] {
        let pos = client_impl
            .find(ctor)
            .unwrap_or_else(|| panic!("missing constructor {ctor}"));
        let doc_window = &client_impl[pos.saturating_sub(320)..pos];
        assert!(
            doc_window.contains("Advanced / host-side"),
            "{ctor} must be clearly documented as advanced / host-side:\n{doc_window}"
        );
    }

    // 4. Event struct fields carry parameter docs parsed from the `#[event]` signature.
    let ev_pos = rust
        .find("pub struct DemoProgressEvent {")
        .expect("DemoProgressEvent emitted");
    let ev_end = rust[ev_pos..]
        .find("\n}\n")
        .map(|off| ev_pos + off)
        .expect("DemoProgressEvent closes");
    let ev_block = &rust[ev_pos..ev_end];
    assert!(
        ev_block.contains("/// Active session identifier returned by `open_session`."),
        "session_id field doc missing on DemoProgressEvent:\n{ev_block}"
    );
    assert!(
        ev_block.contains("/// Elapsed capture time in milliseconds."),
        "duration_ms field doc missing on DemoProgressEvent:\n{ev_block}"
    );
}
