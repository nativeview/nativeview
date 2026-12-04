//! End-to-end compilation, runtime execution, and dual-format parser parity tests for
//! `#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "...")]`.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    BatchError, NvModStatus, SurfaceId, SurfaceToken,
};
use nativeview_hybrid_macros::nativeview_hybrid_spec;

/// End-to-end Direct-FFI specification expanded inline by `#[nativeview_hybrid_spec]`.
#[nativeview_hybrid_spec(namespace = "macro_e2e")]
pub mod ffi {
    /// Non-zero `#[repr(u8)]` enum.
    #[nv_hybrid_enum]
    #[repr(u8)]
    pub enum ColorMode {
        Light = 1,
        Dark = 2,
        System = 3,
    }

    /// Custom signed `#[repr(i32)]` domain error enum.
    #[nv_hybrid_enum]
    #[repr(i32)]
    pub enum VaultError {
        DuplicateKey = -100,
        NotFound = -101,
    }

    /// Fixed-size POD struct.
    #[nv_hybrid_struct]
    #[repr(C)]
    pub struct ThemeInfo {
        pub mode: ColorMode,
        pub high_contrast: bool,
        pub pad: [u8; 2],
        pub accent_rgba: u32,
    }

    /// Owned non-POD struct containing String, Bytes, Vec<String>, Option<String>.
    #[nv_hybrid_struct]
    pub struct VaultEntry {
        pub key: String,
        pub payload: Vec<u8>,
        pub tags: Vec<String>,
        pub note: Option<String>,
    }

    /// Host-implemented Direct-FFI module combining sync, async, #[optional], #[batchable],
    /// #[event], and #[event(retained)].
    #[nv_hybrid_module(
        name = "VaultHost",
        binding = "direct",
        impl = "host",
        interface_id = 0x2501
    )]
    pub trait VaultHostSpec {
        #[batchable]
        fn put(&self, entry: VaultEntry) -> Result<(), VaultError>;
        #[batchable]
        fn get(&self, key: String) -> Result<Option<VaultEntry>, VaultError>;
        fn current_theme(&self) -> Result<ThemeInfo, NvModStatus>;
        #[optional]
        fn clear(&self) -> Result<(), NvModStatus>;
        async fn fetch_async(&self, key: String) -> Result<Option<String>, VaultError>;
        #[event(retained)]
        fn on_theme_changed(&self, theme: ThemeInfo);
        #[event]
        fn on_entry_written(&self, key: String);
    }

    /// Stateless Rust-implemented Direct-FFI module with #[batchable] and async fn.
    #[nv_hybrid_module(
        name = "MathService",
        binding = "direct",
        impl = "rust",
        stateless = true,
        interface_id = 0x2502
    )]
    pub trait MathServiceSpec {
        #[batchable]
        fn add(a: i64, b: i64) -> i64;
        #[batchable]
        fn format_pair(prefix: &str, value: i32) -> Result<String, NvModStatus>;
        fn echo_theme(theme: ThemeInfo) -> ThemeInfo;
        async fn compute_async(seed: u64) -> Result<String, NvModStatus>;
    }
}

pub use ffi::*;

/// Regression: standard safe module attributes (`#[allow]`, `#[doc(hidden)]`, `#[deprecated]`,
/// inner `#![allow]`) are preserved on the emitted module without being dropped or rejected.
#[nativeview_hybrid_spec(namespace = "mod_attr_preserve")]
#[allow(dead_code)]
#[doc(hidden)]
#[deprecated(note = "testing module attribute forwarding")]
mod attr_forwarded_ffi {
    #![allow(unused)]

    #[nv_hybrid_enum]
    #[repr(u8)]
    pub enum Flag {
        Off = 0,
        On = 1,
    }
}

// ===========================================================================
// Host module runtime implementation
// ===========================================================================

#[derive(Default)]
struct MemoryVault {
    entries: Mutex<BTreeMap<String, VaultEntry>>,
}

impl VaultHostBackend for MemoryVault {
    fn put(&self, entry: VaultEntry) -> Result<(), VaultError> {
        let mut map = self.entries.lock().expect("lock");
        if map.contains_key(&entry.key) {
            return Err(VaultError::DuplicateKey);
        }
        map.insert(entry.key.clone(), entry);
        Ok(())
    }

    fn get(&self, key: &str) -> Result<Option<VaultEntry>, VaultError> {
        let map = self.entries.lock().expect("lock");
        Ok(map.get(key).cloned())
    }

    fn current_theme(&self) -> Result<ThemeInfo, NvModStatus> {
        Ok(ThemeInfo {
            mode: ColorMode::Dark,
            high_contrast: true,
            pad: [0, 0],
            accent_rgba: 0x1122_3344,
        })
    }

    fn clear(&self) -> Result<(), NvModStatus> {
        self.entries.lock().expect("lock").clear();
        Ok(())
    }
}

impl VaultHostAsyncBackend for MemoryVault {
    fn fetch_async(
        &self,
        key: &str,
        on_done: Box<dyn FnOnce(Result<Option<String>, VaultError>) + Send>,
    ) -> Option<u64> {
        if key == "missing_err" {
            on_done(Err(VaultError::NotFound));
            return None;
        }
        let map = self.entries.lock().expect("lock");
        let res = map.get(key).and_then(|e| e.note.clone());
        on_done(Ok(res));
        None
    }
}

// ===========================================================================
// Rust module runtime implementation + C-ABI export macro
// ===========================================================================

struct MathImpl;

impl MathServiceHybrid for MathImpl {
    fn add(a: i64, b: i64) -> i64 {
        a.wrapping_add(b)
    }

    fn format_pair(prefix: &str, value: i32) -> Result<String, NvModStatus> {
        if prefix.is_empty() {
            return Err(NvModStatus::InvalidArg);
        }
        Ok(format!("{prefix}={value}"))
    }

    fn echo_theme(theme: ThemeInfo) -> ThemeInfo {
        theme
    }

    fn compute_async(
        _request_id: u64,
        seed: u64,
        on_done: impl FnOnce(Result<String, NvModStatus>) + Send + 'static,
    ) {
        on_done(Ok(format!("seed:{seed}")));
    }
}

export_math_service_direct!(MathImpl);

fn live_surface() -> SurfaceToken {
    SurfaceToken::new(SurfaceId::from_raw_or_null(1), 1)
}

#[test]
fn host_module_sync_batch_async_and_events_work_end_to_end() {
    let backend = Arc::new(MemoryVault::default());
    let owned = box_vault_host_host_ops(Arc::clone(&backend));
    let surface = live_surface();
    // SAFETY: `owned` stays alive for the entire scope of `client`.
    let client = unsafe { DirectVaultHostClient::from_static_ops(owned.as_ptr(), surface) }
        .expect("valid host ops");

    // 1. POD struct return
    let theme = client.current_theme().expect("current_theme");
    assert_eq!(theme.mode, ColorMode::Dark);
    assert!(theme.high_contrast);
    assert_eq!(theme.accent_rgba, 0x1122_3344);

    // 2. Owned struct sync round-trip + domain error
    let e1 = VaultEntry {
        key: "alpha".into(),
        payload: vec![1, 2, 3, 4],
        tags: vec!["one".into(), "two".into()],
        note: Some("first".into()),
    };
    client.put(e1.clone()).expect("put alpha");
    assert_eq!(client.put(e1.clone()), Err(VaultError::DuplicateKey));
    assert_eq!(client.get("alpha"), Ok(Some(e1.clone())));
    assert_eq!(client.get("absent"), Ok(None));

    // 3. Batch command buffer (mixed void + value replies)
    let e2 = VaultEntry {
        key: "beta".into(),
        payload: vec![9, 8],
        tags: vec![],
        note: None,
    };
    let (replies, (tok_beta, tok_alpha)) = client
        .batch(|b| {
            b.put(e2.clone());
            let t_b = b.get("beta");
            let t_a = b.get("alpha");
            (t_b, t_a)
        })
        .expect("batch succeeds");
    assert_eq!(replies.read(tok_beta), Ok(Some(e2)));
    assert_eq!(replies.read(tok_alpha), Ok(Some(e1.clone())));

    // 4. Batch fail-fast domain error carries exact op index + VaultError
    let err = client
        .batch(|b| {
            let _ = b.get("alpha");
            b.put(e1.clone());
        })
        .expect_err("duplicate key fails at op 1");
    assert_eq!(
        err,
        BatchError::Op {
            index: 1,
            error: VaultError::DuplicateKey,
        }
    );

    // 5. Async method via callback
    type AsyncSlot = Arc<Mutex<Option<Result<Option<String>, VaultError>>>>;
    let async_res: AsyncSlot = Arc::new(Mutex::new(None));
    let slot = Arc::clone(&async_res);
    let _req = client.fetch_async(
        "alpha",
        Box::new(move |res| {
            *slot.lock().expect("lock") = Some(res);
        }),
    );
    assert_eq!(
        async_res.lock().expect("lock").take(),
        Some(Ok(Some("first".into())))
    );

    let err_slot: AsyncSlot = Arc::new(Mutex::new(None));
    let slot2 = Arc::clone(&err_slot);
    let _req2 = client.fetch_async(
        "missing_err",
        Box::new(move |res| {
            *slot2.lock().expect("lock") = Some(res);
        }),
    );
    assert_eq!(
        err_slot.lock().expect("lock").take(),
        Some(Err(VaultError::NotFound))
    );

    // 6. Optional method
    client.clear().expect("clear");
    assert_eq!(client.get("alpha"), Ok(None));

    // 7. Retained & non-retained event encoding/decoding
    unsafe extern "C" fn capture_event(
        user_ctx: *mut core::ffi::c_void,
        _target: SurfaceToken,
        _service_id: nativeview_abi::HostServiceId,
        event_id: u32,
        flags: u32,
        ptr: *const u8,
        len: usize,
    ) -> i32 {
        // SAFETY: `user_ctx` points to our local `Vec`.
        let out = unsafe { &mut *user_ctx.cast::<Vec<(u32, u32, Vec<u8>)>>() };
        // SAFETY: `(ptr, len)` is valid for the duration of this synchronous callback.
        let slice = unsafe { nativeview_abi::sink_bytes(ptr, len) }.unwrap_or(&[]);
        out.push((event_id, flags, slice.to_vec()));
        NvModStatus::Ok.as_i32()
    }
    let mut captured: Vec<(u32, u32, Vec<u8>)> = Vec::new();
    let sink = nativeview_abi::NvDirectEventSink {
        sink_ctx: (&mut captured as *mut Vec<(u32, u32, Vec<u8>)>).cast(),
        emit_fn: Some(capture_event),
    };
    let theme_ev = VaultHostOnThemeChangedEvent { theme };
    assert_eq!(
        emit_vault_host_on_theme_changed(sink, surface, theme),
        NvModStatus::Ok
    );
    assert_eq!(
        emit_vault_host_on_entry_written(sink, surface, "gamma"),
        NvModStatus::Ok
    );
    assert_eq!(captured.len(), 2);
    assert_eq!(captured[0].0, NV_MOD_VAULT_HOST_EVENT_ON_THEME_CHANGED);
    assert_eq!(captured[0].1, nativeview_abi::NV_DIRECT_EVENT_FLAG_RETAINED);
    assert_eq!(
        decode_vault_host_on_theme_changed(&captured[0].2).expect("decode theme event"),
        theme_ev
    );
    assert_eq!(captured[1].0, NV_MOD_VAULT_HOST_EVENT_ON_ENTRY_WRITTEN);
    assert_eq!(captured[1].1, 0);
    assert_eq!(
        decode_vault_host_on_entry_written(&captured[1].2).expect("decode key event"),
        VaultHostOnEntryWrittenEvent {
            key: "gamma".into(),
        }
    );
}

#[test]
fn rust_module_direct_c_exports_and_batch_work_end_to_end() {
    assert_eq!(
        nv_mod_math_service_abi_version(),
        nativeview_abi::NV_DIRECT_ABI_VERSION
    );
    assert_eq!(
        nv_mod_math_service_schema_hash(),
        NV_MOD_MATH_SERVICE_SCHEMA_HASH
    );
    // SAFETY: Stateless C-ABI export taking plain scalars.
    assert_eq!(unsafe { nv_mod_math_service_add(17, 25) }, 42);

    #[cfg(not(target_arch = "wasm32"))]
    {
        let input_theme = ThemeInfo {
            mode: ColorMode::System,
            high_contrast: false,
            pad: [0, 0],
            accent_rgba: 0xDEAD_BEEF,
        };
        let raw_in = NvHybridRawThemeInfo::from(input_theme);
        // SAFETY: Stateless C-ABI export taking a valid by-value POD raw carrier.
        let raw_out = unsafe { nv_mod_math_service_echo_theme(raw_in) };
        assert_eq!(raw_out.decode().expect("valid raw"), input_theme);
    }

    // Execute a Rust-side batch buffer directly against `MathImpl::execute_batch`.
    let mut batch = MathServiceBatch::new();
    let t_add = batch.add(100, 23);
    let t_fmt = batch.format_pair("answer", 42);
    let bytes = batch.batch_bytes().expect("batch bytes");
    let mut reply_buf = Vec::new();
    MathImpl::execute_batch(bytes, &mut |r| reply_buf.extend_from_slice(r))
        .expect("execute_batch");
    let table = nativeview_abi::BatchReplyTable::parse(&reply_buf, batch.batch_gen(), batch.expected_replies())
        .expect("parse replies");
    assert_eq!(table.read(t_add), Ok(123));
    assert_eq!(table.read(t_fmt), Ok("answer=42".to_owned()));
}

#[test]
fn dual_format_parser_produces_identical_ir_and_hashes() {
    let body = r#"
    /// Non-zero `#[repr(u8)]` enum.
    #[nv_hybrid_enum]
    #[repr(u8)]
    pub enum ColorMode {
        Light = 1,
        Dark = 2,
        System = 3,
    }

    /// Custom signed `#[repr(i32)]` domain error enum.
    #[nv_hybrid_enum]
    #[repr(i32)]
    pub enum VaultError {
        DuplicateKey = -100,
        NotFound = -101,
    }

    /// Fixed-size POD struct.
    #[nv_hybrid_struct]
    #[repr(C)]
    pub struct ThemeInfo {
        pub mode: ColorMode,
        pub high_contrast: bool,
        pub pad: [u8; 2],
        pub accent_rgba: u32,
    }

    /// Owned non-POD struct containing String, Bytes, Vec<String>, Option<String>.
    #[nv_hybrid_struct]
    pub struct VaultEntry {
        pub key: String,
        pub payload: Vec<u8>,
        pub tags: Vec<String>,
        pub note: Option<String>,
    }

    /// Host-implemented Direct-FFI module combining sync, async, #[optional], #[batchable],
    /// #[event], and #[event(retained)].
    #[nv_hybrid_module(
        name = "VaultHost",
        binding = "direct",
        impl = "host",
        interface_id = 0x2501
    )]
    pub trait VaultHostSpec {
        #[batchable]
        fn put(&self, entry: VaultEntry) -> Result<(), VaultError>;
        #[batchable]
        fn get(&self, key: String) -> Result<Option<VaultEntry>, VaultError>;
        fn current_theme(&self) -> Result<ThemeInfo, NvModStatus>;
        #[optional]
        fn clear(&self) -> Result<(), NvModStatus>;
        async fn fetch_async(&self, key: String) -> Result<Option<String>, VaultError>;
        #[event(retained)]
        fn on_theme_changed(&self, theme: ThemeInfo);
        #[event]
        fn on_entry_written(&self, key: String);
    }

    /// Stateless Rust-implemented Direct-FFI module with #[batchable] and async fn.
    #[nv_hybrid_module(
        name = "MathService",
        binding = "direct",
        impl = "rust",
        stateless = true,
        interface_id = 0x2502
    )]
    pub trait MathServiceSpec {
        #[batchable]
        fn add(a: i64, b: i64) -> i64;
        #[batchable]
        fn format_pair(prefix: &str, value: i32) -> Result<String, NvModStatus>;
        fn echo_theme(theme: ThemeInfo) -> ThemeInfo;
        async fn compute_async(seed: u64) -> Result<String, NvModStatus>;
    }
    "#;

    let short_attr_src = format!(
        "use nativeview_hybrid_macros::nativeview_hybrid_spec;\n#[nativeview_hybrid_spec(namespace = \"macro_e2e\")]\npub mod ffi {{\n{body}\n}}\npub use ffi::*;\n"
    );
    let qualified_attr_src = format!(
        "#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = \"macro_e2e\")]\npub mod ffi {{\n{body}\n}}\npub use ffi::*;\n"
    );

    let short = nativeview_hybrid_spec::parse_hybrid_rust_spec(&short_attr_src).expect("short parses");
    let qualified =
        nativeview_hybrid_spec::parse_hybrid_rust_spec(&qualified_attr_src).expect("qualified parses");

    assert_eq!(short, qualified);
    assert_eq!(short.stem_snake(), "macro_e2e");
    assert_eq!(short.file_schema_hash(), NV_HYBRID_FILE_SCHEMA_HASH);
    assert_eq!(
        short.modules[0].schema_hash(&short),
        NV_MOD_VAULT_HOST_SCHEMA_HASH
    );
    assert_eq!(
        short.modules[1].schema_hash(&short),
        NV_MOD_MATH_SERVICE_SCHEMA_HASH
    );

    // Also verify the real codegen fixtures (`direct_services.rs` and `batch_services.rs`) parse
    // identically through both `parse_hybrid_rust_spec` and `parse_hybrid_mod`.
    let parse_via_mod = |src: &str| -> nativeview_hybrid_spec::HybridFileSpec {
        let ast = syn::parse_file(src).expect("fixture syn::parse_file");
        let mut item_mod = ast
            .items
            .into_iter()
            .find_map(|item| match item {
                syn::Item::Mod(m)
                    if m.attrs
                        .iter()
                        .any(|a| a.path().segments.last().is_some_and(|s| s.ident == "nativeview_hybrid_spec")) =>
                {
                    Some(m)
                }
                _ => None,
            })
            .expect("fixture has #[nativeview_hybrid_spec] mod");
        let spec_pos = item_mod
            .attrs
            .iter()
            .position(|a| a.path().segments.last().is_some_and(|s| s.ident == "nativeview_hybrid_spec"))
            .expect("spec attr position");
        let spec_attr = item_mod.attrs.remove(spec_pos);
        let attr_tokens = match spec_attr.meta {
            syn::Meta::Path(_) => proc_macro2::TokenStream::new(),
            syn::Meta::List(list) => list.tokens,
            syn::Meta::NameValue(_) => panic!("unexpected name-value spec attr"),
        };
        nativeview_hybrid_spec::parse_hybrid_mod(attr_tokens, &item_mod).expect("parse_hybrid_mod")
    };

    assert_eq!(short, parse_via_mod(&short_attr_src));
    for (ns, fixture) in [
        (
            "direct_services",
            include_str!("../../codegen/tests/fixtures/direct_services.rs"),
        ),
        (
            "batch_services",
            include_str!("../../codegen/tests/fixtures/batch_services.rs"),
        ),
    ] {
        let parsed_file =
            nativeview_hybrid_spec::parse_hybrid_rust_spec(fixture).expect("fixture file parses");
        let parsed_mod = parse_via_mod(fixture);
        assert_eq!(parsed_file, parsed_mod, "parse_hybrid_rust_spec vs parse_hybrid_mod parity for {ns}");
        assert_eq!(parsed_file.stem_snake(), ns);
        assert!(!parsed_file.modules.is_empty());
    }
}
