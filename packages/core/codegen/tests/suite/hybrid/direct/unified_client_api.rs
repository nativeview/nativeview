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
            "Future<String?> readTextAsync({NvCancelToken? cancelToken})",
        ),
        (
            HybridTarget::Cpp,
            "cpp",
            "class ClipboardClient final {",
            "read_text",
            "nv::host::Expected<std::optional<std::string>, DirectError> read_text() const",
        ),
        (
            HybridTarget::TypeScript,
            "typescript",
            "export class ClipboardClient {",
            "readText",
            "async readTextAsync(options?: _nv.DirectCallOptions)",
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

        // Ergonomic & soundness regression assertions (Findings 9, 10, 11, 17, 20, 21).
        assert!(
            !combined_src.contains("HybridClipboardHost"),
            "{lang_slug}: internal HybridClipboardHost name must not leak into generated API"
        );
        match target {
            HybridTarget::Swift => {
                assert!(combined_src.contains("public protocol ClipboardProvider: AnyObject, Sendable"));
                assert!(combined_src.contains("public init() {"));
                assert!(combined_src.contains("public func writeText(_ text: String) throws"));
                assert!(combined_src.contains("public init(provider: any ClipboardProvider"));
                assert!(combined_src.contains("public static let methodReadText: UInt32"));
                assert!(combined_src.contains("_cancelState"), "Swift in-process async must guard pre-cancel race");
                assert!(!combined_src.contains("init(inProcess"));
            }
            HybridTarget::Kotlin => {
                assert!(combined_src.contains("interface ClipboardProvider"));
                assert!(combined_src.contains("constructor() : this("));
                assert!(combined_src.contains("suspendCancellableCoroutine"));
                assert!(!combined_src.contains("readTextResult("), "duplicate *Result() wrappers must be removed");
                assert!(combined_src.contains("WireCodec.decodeOptRawStr("));
                assert!(!combined_src.contains("`InvalidArg`"), "Rust doc jargon must be sanitized");
            }
            HybridTarget::Dart => {
                assert!(combined_src.contains("abstract class ClipboardProvider"));
                assert!(combined_src.contains("factory ClipboardClient() {"));
                assert!(combined_src.contains("NvServiceRegistry.ensureModuleLoaded("));
                assert!(combined_src.contains("static const int methodReadText ="));
                assert!(combined_src.contains("const RichClipboardPayload({this.plainText, this.html, this.rtf, });"));
                assert!(combined_src.contains("nvDecodeOptRawStr(_reply)"));
                assert!(combined_src.contains("ModStatus.unsupported.code"));
            }
            HybridTarget::Cpp => {
                assert!(combined_src.contains("class ClipboardProvider"));
                assert!(combined_src.contains("ClipboardClient() noexcept {"));
                assert!(combined_src.contains("ServiceRegistry::ensure_module_loaded(kServiceId)"));
                assert!(combined_src.contains("write_text(std::string_view text) const"));
                assert!(combined_src.contains("nv::host::decode_opt_raw_str(_reply, _s)"));
                assert!(combined_src.contains("NV_MOD_UNSUPPORTED"));
                assert!(!combined_src.contains("`InvalidArg`"));
            }
            HybridTarget::TypeScript => {
                assert!(combined_src.contains("export interface ClipboardProvider"));
                assert!(combined_src.contains("constructor() {"));
                assert!(combined_src.contains("static fromProvider(provider: ClipboardProvider)"));
                assert!(!combined_src.contains("nvCallOptions"), "TS async options param must be `options`");
                assert!(combined_src.contains("_nv.decodeOptRawStr(_reply)"));
            }
        }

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
                /// Asynchronously computes the next beat.
                async fn beat_async(seed: u32) -> Result<u32, NvModStatus>;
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
        match target {
            HybridTarget::Cpp => {
                assert!(combined.contains("on_tick("), "C++ must strip on_ prefix (never on_on_tick)");
                assert!(!combined.contains("on_on_tick"), "C++ must not stutter on_on_tick");
                assert!(combined.contains("beatAsyncCancel(_req_id)"), "C++ impl=rust async must cancel via monotonic reqId");
                assert!(!combined.contains("direct_->beatAsync(1u,"), "C++ impl=rust async must not hardcode requestId=1");
            }
            HybridTarget::Swift => {
                assert!(combined.contains("public var tick: AsyncThrowingStream<PulseOnTickEvent, Error>"));
                assert!(combined.contains("_direct.beatAsyncCancel(requestId: _reqId)"));
                assert!(!combined.contains("requestId: 1"), "Swift impl=rust async must not hardcode requestId=1");
            }
            HybridTarget::Kotlin => {
                assert!(combined.contains("val tick: Flow<PulseOnTickEvent>"), "Kotlin must expose real kotlinx.coroutines.flow.Flow");
                assert!(combined.contains("callbackFlow {"), "Kotlin Flow must use callbackFlow + awaitClose");
                assert!(!combined.contains("class EventFlow"), "custom EventFlow class must be removed");
                assert!(!combined.contains("onTickEvents"), "Kotlin must strip on_ prefix and Events suffix");
            }
            HybridTarget::Dart => {
                assert!(combined.contains("Stream<PulseOnTickEvent> get tick"));
            }
            HybridTarget::TypeScript => {
                assert!(combined.contains("async *tick(signal?: AbortSignal)"));
            }
        }
    }
}

#[test]
fn dart_recursive_struct_no_stack_overflow_and_ts_event_encoders_size_dynamic_values() {
    let spec = parse_hybrid_rust_spec(
        r#"
        #[nativeview_hybrid_spec(namespace = "fetch_demo")]
        pub mod ffi {
            #[repr(u16)]
            #[nv_hybrid_enum]
            pub enum StatusCode { Ok = 200, Missing = 404 }

            #[nv_hybrid_tagged_enum]
            pub enum Mode {
                #[tag(0)]
                Foreground,
                #[tag(1)]
                Background(String),
            }

            #[nv_hybrid_struct]
            pub struct Header {
                pub name: String,
                pub value: String,
            }

            #[nv_hybrid_struct]
            pub struct NestedCfg {
                pub retries: u32,
                pub enabled: bool,
            }

            #[nv_hybrid_struct]
            pub struct SessionCfg {
                pub nested: NestedCfg,
                pub mode: Mode,
                pub headers: Vec<Header>,
            }

            #[nv_hybrid_struct]
            pub struct TreeNode {
                pub label: String,
                pub children: Vec<TreeNode>,
            }

            #[nv_hybrid_module(binding = "direct", impl = "rust")]
            pub trait FetchDemo {
                fn create_session(cfg: SessionCfg) -> Result<u64, NvModStatus>;
                #[event]
                fn stream_chunk(stream_id: u64, chunk: Vec<u8>, eof: bool);
                #[event]
                fn rich_update(
                    code: StatusCode,
                    title: String,
                    headers: Vec<Header>,
                    cfg: SessionCfg,
                    note: Option<String>,
                    scores: Vec<Option<u32>>,
                    tree: TreeNode,
                    extra: NvValue,
                );
            }

            #[nv_hybrid_module(binding = "direct", impl = "host")]
            pub trait ClipboardDemo {
                async fn write_files(paths: Vec<String>) -> Result<(), NvModStatus>;
            }
        }
        "#,
    )
    .expect("parse fetch_demo spec");

    // Cycle-aware `struct_supports_bin_codec` must not stack overflow on recursive `TreeNode`.
    let dart = generate_hybrid_target(&spec, HybridTarget::Dart).expect("generate dart");
    let dart_src: String = dart.files.iter().map(|f| f.content.as_str()).collect();
    assert!(dart_src.contains("class TreeNode"), "Dart must emit recursive TreeNode");

    let ts = generate_hybrid_target(&spec, HybridTarget::TypeScript).expect("generate ts");
    let ts_src: String = ts.files.iter().map(|f| f.content.as_str()).collect();
    assert!(
        ts_src.contains("writeFiles(paths: ReadonlyArray<string>, requestId: number): void | Promise<void>;"),
        "TS host provider must accept ReadonlyArray<string> matching client signature:\n{ts_src}"
    );
    assert!(
        ts_src.contains("export function encodeFetchDemoStreamChunkEventPayload(ev: FetchDemoStreamChunkEvent): Uint8Array"),
        "TS direct codegen must generate single-source event wire encoders:\n{ts_src}"
    );
    assert!(
        ts_src.contains("new _nv.WireWriter(13 + ev.chunk.byteLength)"),
        "generated TS event encoder must pre-size WireWriter to avoid chunk buffer growth:\n{ts_src}"
    );
    let rich_fn = ts_src
        .split("export function encodeFetchDemoRichUpdateEventPayload")
        .nth(1)
        .and_then(|s| s.split("\n}\n").next())
        .expect("rich event function body");
    assert!(
        rich_fn.contains("function sizeTreeNode(_v: TreeNode): number {"),
        "recursive struct must emit named local `sizeTreeNode` helper:\n{rich_fn}"
    );
    assert!(
        rich_fn.contains("new _nv.WireWriter(28 + (ev.title.length <= 64 ? ev.title.length * 3 : _nv.utf8ByteLen(ev.title))"),
        "u16 enum (2B) + putStr exact reservation + vec/nested/value fixed headers must sum canonically to 28:\n{rich_fn}"
    );
    assert!(
        rich_fn.contains("sizeTreeNode(ev.tree)"),
        "recursive struct event field must invoke `sizeTreeNode(ev.tree)`:\n{rich_fn}"
    );
    assert!(
        rich_fn.contains("_nv.dynamicValueByteLen(ev.extra)"),
        "HybridType::Value event field must size dynamically via `_nv.dynamicValueByteLen`:\n{rich_fn}"
    );

    let dir = std::env::temp_dir().join(format!("nv_fetch_demo_tsc_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp tsc dir");
    let _ = crate::common::ts::prepare_offline_host_ts_pkg(&dir);
    for file in &ts.files {
        let name = std::path::Path::new(&file.relative_path)
            .file_name()
            .expect("ts filename");
        std::fs::write(dir.join(name), &file.content).expect("write generated ts");
    }
    let tsconfig = dir.join("tsconfig.json");
    std::fs::write(&tsconfig, crate::common::ts::STRICT_TSCONFIG).expect("write tsconfig");
    crate::common::ts::run_tsc_no_emit(&tsconfig);
    let _ = std::fs::remove_dir_all(&dir);
}
