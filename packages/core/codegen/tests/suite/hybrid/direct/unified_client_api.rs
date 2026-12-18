//! Verifies unified `<Pascal>Client` emission and structured [`GeneratedApi`] output across all
//! five foreign languages (`Swift`, `Kotlin`, `Dart`, `Cpp`, `TypeScript`) for both `impl = "host"`
//! (live `packages/modules/clipboard/src/spec.rs`) and `impl = "rust"` modules.

use std::path::PathBuf;

use nativeview_codegen::{
    GeneratedApi, GeneratedApiKind, HybridTarget, generate_hybrid_target, parse_hybrid_rust_spec,
    parse_hybrid_rust_spec_file,
};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .and_then(|p| p.parent())
        .expect("repo root")
        .to_path_buf()
}

#[test]
fn clipboard_emits_unified_client_and_generated_api_for_all_five_languages() {
    let spec_path = repo_root().join("packages/modules/clipboard/src/spec.rs");
    let spec = parse_hybrid_rust_spec_file(&spec_path).expect("parse clipboard spec");

    let cases: &[(HybridTarget, &str, &str, &str, &str)] = &[
        (
            HybridTarget::Swift,
            "swift",
            "public final class ClipboardClient: Sendable",
            "readText",
            "public func readTextAsync() async throws -> String?",
        ),
        (
            HybridTarget::Kotlin,
            "kotlin",
            "class ClipboardClient private constructor(",
            "readText",
            "suspend fun readTextAsync(): String?",
        ),
        (
            HybridTarget::Dart,
            "dart",
            "class ClipboardClient {",
            "readText",
            "Future<String?> readTextAsync()",
        ),
        (
            HybridTarget::Cpp,
            "cpp",
            "class ClipboardClient final {",
            "readText",
            "nv::host::Expected<std::optional<std::string>, DirectError> readText() const",
        ),
        (
            HybridTarget::TypeScript,
            "typescript",
            "export class ClipboardClient {",
            "readText",
            "async readTextAsync(",
        ),
    ];

    for &(target, lang_slug, client_decl, read_method_name, async_or_sync_sig_substr) in cases {
        let out = generate_hybrid_target(&spec, target).expect("generate target");
        let combined_src: String = out.files.iter().map(|f| f.content.as_str()).collect();
        assert!(
            combined_src.contains(client_decl),
            "{lang_slug}: missing `{client_decl}` in generated files"
        );
        assert!(
            combined_src.contains("Reads the current UTF-8 text from the system clipboard"),
            "{lang_slug}: missing spec doc comment in generated output"
        );

        let api = &out.api;
        assert_eq!(api.language, lang_slug);
        assert_eq!(api.namespace, "clipboard");

        let client_item = api
            .items
            .iter()
            .find(|i| i.kind == GeneratedApiKind::Client && i.name == "ClipboardClient")
            .unwrap_or_else(|| panic!("{lang_slug}: missing ClipboardClient in GeneratedApi"));
        assert!(
            client_item
                .doc
                .as_deref()
                .is_some_and(|d| d.contains("system clipboard")),
            "{lang_slug}: ClipboardClient doc missing: {:?}",
            client_item.doc
        );

        let read_item = api
            .items
            .iter()
            .find(|i| {
                i.kind == GeneratedApiKind::Method
                    && i.parent.as_deref() == Some("ClipboardClient")
                    && i.name == read_method_name
            })
            .unwrap_or_else(|| panic!("{lang_slug}: missing {read_method_name} in GeneratedApi"));
        assert!(
            read_item
                .doc
                .as_deref()
                .is_some_and(|d| d.contains("UTF-8 text")),
            "{lang_slug}: {read_method_name} doc missing: {:?}",
            read_item.doc
        );

        assert!(
            api.items
                .iter()
                .any(|i| i.kind == GeneratedApiKind::Method
                    && i.parent.as_deref() == Some("ClipboardClient")
                    && i.signature.contains(async_or_sync_sig_substr)),
            "{lang_slug}: missing signature containing `{async_or_sync_sig_substr}` in GeneratedApi"
        );

        assert!(
            api.items.iter().any(|i| i.kind == GeneratedApiKind::Enum
                && i.name == "ClipboardFormat"
                && i.doc.as_deref().is_some_and(|d| d.contains("representation format"))),
            "{lang_slug}: missing documented ClipboardFormat enum in GeneratedApi"
        );
        assert!(
            api.items.iter().any(|i| i.kind == GeneratedApiKind::Struct
                && i.name == "RichClipboardPayload"
                && i.doc.as_deref().is_some_and(|d| d.contains("plain text, HTML, RTF"))),
            "{lang_slug}: missing documented RichClipboardPayload struct in GeneratedApi"
        );

        // Structured serde round-trip for downstream ApiIndex consumers.
        let encoded = toml::to_string(api).expect("serialize GeneratedApi");
        let parsed: GeneratedApi = toml::from_str(&encoded).expect("deserialize GeneratedApi");
        assert_eq!(&parsed, api);
    }
}

#[test]
fn rust_impl_direct_module_emits_unified_client_with_events_and_no_legacy_ts_wasm_client() {
    let spec = parse_hybrid_rust_spec(
        r#"
        #[nativeview_hybrid_spec(namespace = "pulse")]
        pub mod ffi {
            /// Emits periodic heartbeats.
            #[nv_hybrid_module(name = "Pulse", binding = "direct", impl = "rust", stateless = true)]
            pub trait PulseSpec {
                /// Returns the next beat number.
                fn beat(seed: u32) -> Result<u32, NvModStatus>;
                /// Fired on every heartbeat tick.
                #[event]
                fn on_tick(seq: u64);
            }
        }
        "#,
    )
    .expect("parse pulse spec");

    for target in [
        HybridTarget::Swift,
        HybridTarget::Kotlin,
        HybridTarget::Dart,
        HybridTarget::Cpp,
        HybridTarget::TypeScript,
    ] {
        let out = generate_hybrid_target(&spec, target).expect("generate target");
        let combined: String = out.files.iter().map(|f| f.content.as_str()).collect();
        assert!(
            combined.contains("PulseClient"),
            "{target:?}: missing unified PulseClient"
        );
        if target == HybridTarget::TypeScript {
            assert!(
                !combined.contains("export class PulseDirectWasmClient"),
                "legacy PulseDirectWasmClient must be replaced by PulseClient"
            );
            assert!(
                combined.contains("static fromWasm("),
                "PulseClient must expose static fromWasm()"
            );
        }
        assert!(
            out.api.items.iter().any(|i| i.kind == GeneratedApiKind::Event
                && i.parent.as_deref() == Some("PulseClient")
                && i.doc.as_deref().is_some_and(|d| d.contains("heartbeat tick"))),
            "{target:?}: missing documented on_tick event in GeneratedApi"
        );
    }
}
