use std::sync::{Arc, Mutex};

use nativeview_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
use nativeview_abi::{NvModStatus, SurfaceToken};
use nativeview_filesystem::spec::wire::{
    dispatch_filesystem_wire, dispatch_filesystem_wire_async, WireFilesystemClient,
};
use nativeview_filesystem::{
    box_filesystem_host_ops, AccessMode, DirectFilesystemClient, FileFilter, FilePickerOptions,
    FilesystemAsyncBackend, FilesystemBackend, FilesystemCapabilities, FilesystemService,
    GrantState, MemoryFilesystem, NativeFilesystem, SaveFileOptions, StandardPathKind,
    METHOD_CAPABILITIES, METHOD_CHECK_GRANT, METHOD_DELETE_FILE, METHOD_PERSIST_GRANT,
    METHOD_PICK_FILES, METHOD_READ_FILE, METHOD_RELEASE_GRANT, METHOD_REQUEST_GRANT,
    METHOD_RESOLVE_GRANT, METHOD_SAVE_FILE, METHOD_STANDARD_PATH, METHOD_WRITE_FILE,
    NV_MOD_FILESYSTEM_SERVICE_ID,
};
use nativeview_host_services::ServiceSlotsBuilder;
use nativeview_test_support::{file_uri, file_uri_with_authority};

struct DirectWireLoopback(Arc<MemoryFilesystem>);

impl ByteTransport for DirectWireLoopback {
    fn call_sync(
        &self,
        service_id: u32,
        method_id: u32,
        req: &[u8],
        on_reply: &mut dyn FnMut(&[u8]),
    ) -> Result<(), TransportError> {
        if service_id != NV_MOD_FILESYSTEM_SERVICE_ID.0 {
            return Err(TransportError::Unsupported);
        }
        dispatch_filesystem_wire(&*self.0, method_id, req, on_reply)
    }

    fn call_async(
        &self,
        service_id: u32,
        method_id: u32,
        req: &[u8],
        on_done: TransportDoneFn,
    ) {
        if service_id != NV_MOD_FILESYSTEM_SERVICE_ID.0 {
            on_done(Err(TransportError::Unsupported));
            return;
        }
        dispatch_filesystem_wire_async(&*self.0, method_id, req, on_done);
    }
}

fn await_async<T: Send + 'static>(
    start: impl FnOnce(Box<dyn FnOnce(Result<T, NvModStatus>) + Send>) -> Option<u64>,
) -> Result<T, NvModStatus> {
    let (tx, rx) = std::sync::mpsc::channel();
    let _ = start(Box::new(move |res| {
        let _ = tx.send(res);
    }));
    rx.recv_timeout(std::time::Duration::from_secs(5))
        .expect("async operation must complete within 5s")
}

fn await_pick(
    backend: &impl FilesystemAsyncBackend,
    opts: FilePickerOptions,
) -> Result<Vec<String>, NvModStatus> {
    await_async(|cb| backend.pick_files(opts, cb))
}

fn await_save(
    backend: &impl FilesystemAsyncBackend,
    opts: SaveFileOptions,
) -> Result<Option<String>, NvModStatus> {
    await_async(|cb| backend.save_file(opts, cb))
}

#[test]
fn filesystem_memory_native_direct_c_abi_async_and_truncation_fuzz() {
    let fs_mem = Arc::new(MemoryFilesystem::new());

    // ServiceSlots single-binary dispatch.
    let slots = ServiceSlotsBuilder::new()
        .set::<FilesystemService>(Arc::new(FilesystemService::new(fs_mem.clone())))
        .build();
    let handle = slots.get::<FilesystemService>().expect("fs slot");
    for (kind, expected) in [
        (StandardPathKind::Data, "/mem/data"),
        (StandardPathKind::Cache, "/mem/cache"),
        (StandardPathKind::Config, "/mem/config"),
        (StandardPathKind::Temp, "/mem/tmp"),
        (StandardPathKind::Documents, "/mem/documents"),
        (StandardPathKind::Downloads, "/mem/downloads"),
    ] {
        assert_eq!(handle.standard_path(kind).unwrap(), expected);
    }

    let pick_opts = FilePickerOptions {
        title: Some("Select Assets".into()),
        initial_dir: Some("/mem/documents".into()),
        filters: vec![FileFilter::new("Images", ["png", "webp"])],
        allow_multiple: true,
        pick_directories: false,
    };
    let save_opts = SaveFileOptions {
        title: Some("Export Scene".into()),
        default_name: Some("scene.nv".into()),
        initial_dir: None,
        filters: vec![FileFilter::new("NV Binary", ["nv"])],
    };

    {
        let out = Arc::new(Mutex::new(None));
        let out_c = Arc::clone(&out);
        let _ = handle.pick_files(pick_opts.clone(), Box::new(move |r| *out_c.lock().unwrap() = Some(r)));
        assert_eq!(
            out.lock().unwrap().take().unwrap().unwrap(),
            vec!["/mem/documents/sample.txt".to_string()]
        );
    }
    {
        let out = Arc::new(Mutex::new(None));
        let out_c = Arc::clone(&out);
        let _ = handle.save_file(save_opts.clone(), Box::new(move |r| *out_c.lock().unwrap() = Some(r)));
        assert_eq!(
            out.lock().unwrap().take().unwrap().unwrap().as_deref(),
            Some("/mem/documents/output.bin")
        );
    }

    // Direct C-ABI host ops (sync standard_path + async pick_files / save_file).
    let owned_ops = box_filesystem_host_ops(fs_mem.clone());
    let direct = DirectFilesystemClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");
    assert_eq!(
        direct.standard_path(StandardPathKind::Config).unwrap(),
        "/mem/config"
    );
    assert_eq!(
        await_pick(&direct, pick_opts.clone()).unwrap(),
        vec!["/mem/documents/sample.txt".to_string()]
    );
    fs_mem.set_pick_files_result(Err(NvModStatus::Cancelled));
    assert_eq!(
        await_pick(&direct, pick_opts.clone()),
        Err(NvModStatus::Cancelled)
    );
    fs_mem.set_pick_files_result(Ok(vec!["/mem/documents/sample.txt".into()]));
    assert_eq!(
        await_save(&direct, save_opts.clone()).unwrap().as_deref(),
        Some("/mem/documents/output.bin")
    );

    // Wire remote ByteTransport roundtrip (sync + async).
    let wire = WireFilesystemClient::new(DirectWireLoopback(fs_mem.clone()));
    assert_eq!(
        wire.standard_path(StandardPathKind::Cache).unwrap(),
        "/mem/cache"
    );
    assert_eq!(
        await_pick(&wire, pick_opts.clone()).unwrap(),
        vec!["/mem/documents/sample.txt".to_string()]
    );
    assert_eq!(
        await_save(&wire, save_opts).unwrap().as_deref(),
        Some("/mem/documents/output.bin")
    );

    // Safe non-modal native standard paths.
    let native = NativeFilesystem::new();
    for kind in [
        StandardPathKind::Data,
        StandardPathKind::Cache,
        StandardPathKind::Config,
        StandardPathKind::Temp,
        StandardPathKind::Documents,
        StandardPathKind::Downloads,
    ] {
        assert!(!native.standard_path(kind).unwrap().is_empty());
    }

    // Prefix truncation + PRNG fuzz on generated wire codecs and dispatchers.
    let valid_picker = nativeview_abi::codec::with_stack_writer::<512, _>(
        |w| nativeview_abi::codec::NvEncode::encode(&pick_opts, w),
        |b| b.to_vec(),
    )
    .unwrap();
    for len in 0..valid_picker.len() {
        let mut r = nativeview_abi::codec::ByteReader::new(&valid_picker[..len]);
        assert!(<FilePickerOptions as nativeview_abi::codec::NvDecode>::decode(&mut r).is_err());
    }
    let mut seed: u64 = 0xF11E_5757_5EED_0002;
    let mut next_u8 = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed & 0xFF) as u8
    };
    for i in 0..512 {
        let len = i % 64;
        let buf: Vec<u8> = (0..len).map(|_| next_u8()).collect();
        let _ = dispatch_filesystem_wire(&*fs_mem, METHOD_CAPABILITIES, &buf, |_| {});
        let _ = dispatch_filesystem_wire(&*fs_mem, METHOD_STANDARD_PATH, &buf, |_| {});
        let _ = dispatch_filesystem_wire(&*fs_mem, 99, &buf, |_| {});
        for method in [
            METHOD_PICK_FILES,
            METHOD_SAVE_FILE,
            METHOD_READ_FILE,
            METHOD_WRITE_FILE,
            METHOD_DELETE_FILE,
            METHOD_PERSIST_GRANT,
            METHOD_RESOLVE_GRANT,
            METHOD_CHECK_GRANT,
            METHOD_REQUEST_GRANT,
            METHOD_RELEASE_GRANT,
            99,
        ] {
            dispatch_filesystem_wire_async(&*fs_mem, method, &buf, Box::new(|_| {}));
        }
    }
}

#[test]
fn filesystem_v2_capabilities_file_io_and_grants_roundtrip() {
    let fs_mem = Arc::new(MemoryFilesystem::new());
    let owned_ops = box_filesystem_host_ops(fs_mem.clone());
    let direct = DirectFilesystemClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");
    let wire = WireFilesystemClient::new(DirectWireLoopback(fs_mem.clone()));

    let expected_caps = FilesystemCapabilities {
        supports_app_storage: true,
        supports_user_dirs: true,
        supports_pick_files: true,
        supports_pick_directories: true,
        supports_save_in_place: true,
        supports_file_io: true,
        supports_persistable_grants: true,
        supports_raw_paths: true,
    };
    assert_eq!(fs_mem.capabilities().unwrap(), expected_caps);
    assert_eq!(direct.capabilities().unwrap(), expected_caps);
    assert_eq!(wire.capabilities().unwrap(), expected_caps);

    // Memory file I/O via Direct and Wire.
    let uri = "/mem/documents/v2.bin";
    let payload = vec![0u8, 1, 2, 127, 128, 255];
    assert_eq!(
        await_async(|cb| direct.read_file(uri, cb)),
        Err(NvModStatus::NotFound)
    );
    await_async(|cb| direct.write_file(uri, &payload, cb)).unwrap();
    assert_eq!(await_async(|cb| wire.read_file(uri, cb)).unwrap(), payload);
    assert_eq!(
        await_async(|cb| direct.write_file("", [], cb)),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(
        await_async(|cb| direct.read_file("bad\0uri", cb)),
        Err(NvModStatus::InvalidArg)
    );

    // Grant lifecycle via Direct and Wire.
    assert_eq!(
        await_async(|cb| direct.check_grant(uri, AccessMode::Read, cb)).unwrap(),
        GrantState::Prompt
    );
    assert_eq!(
        await_async(|cb| wire.request_grant(uri, AccessMode::Read, cb)).unwrap(),
        GrantState::Granted
    );
    assert_eq!(
        await_async(|cb| direct.check_grant(uri, AccessMode::Read, cb)).unwrap(),
        GrantState::Granted
    );
    assert_eq!(
        await_async(|cb| direct.check_grant(uri, AccessMode::ReadWrite, cb)).unwrap(),
        GrantState::Prompt
    );
    let token = await_async(|cb| direct.persist_grant(uri, AccessMode::ReadWrite, cb)).unwrap();
    assert_eq!(
        await_async(|cb| wire.resolve_grant(&token, cb)).unwrap(),
        uri
    );
    assert_eq!(
        await_async(|cb| wire.check_grant(uri, AccessMode::ReadWrite, cb)).unwrap(),
        GrantState::Granted
    );
    await_async(|cb| direct.release_grant(&token, cb)).unwrap();
    assert_eq!(
        await_async(|cb| direct.resolve_grant(&token, cb)),
        Err(NvModStatus::NotFound)
    );

    // Delete file and verify NotFound afterward.
    await_async(|cb| wire.delete_file(uri, cb)).unwrap();
    assert_eq!(
        await_async(|cb| direct.delete_file(uri, cb)),
        Err(NvModStatus::NotFound)
    );

    // NativeFilesystem real OS file I/O + grant lifecycle + file:// URI handling.
    let native = NativeFilesystem::new();
    let native_caps = native.capabilities().unwrap();
    assert!(native_caps.supports_app_storage);
    assert!(native_caps.supports_file_io);
    assert!(native_caps.supports_persistable_grants);
    assert!(native_caps.supports_raw_paths);

    let tmp_dir = std::env::temp_dir();
    let file_path = tmp_dir.join(format!(
        "nv_fs_v2_test_{}_{}.bin",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let path_str = file_path.to_string_lossy().into_owned();
    let file_uri = file_uri(&file_path);

    assert_eq!(
        await_async(|cb| native.read_file(&path_str, cb)),
        Err(NvModStatus::NotFound)
    );
    assert_eq!(
        await_async(|cb| native.write_file("", &[1], cb)),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(
        await_async(|cb| native.read_file("a\0b", cb)),
        Err(NvModStatus::InvalidArg)
    );

    await_async(|cb| native.write_file(&path_str, b"hello-v2", cb)).unwrap();
    assert_eq!(
        await_async(|cb| native.read_file(&file_uri, cb)).unwrap(),
        b"hello-v2"
    );
    assert_eq!(
        await_async(|cb| native.check_grant(&path_str, AccessMode::ReadWrite, cb)).unwrap(),
        GrantState::Granted
    );
    assert_eq!(
        await_async(|cb| native.request_grant(&file_uri, AccessMode::Read, cb)).unwrap(),
        GrantState::Granted
    );
    let native_token =
        await_async(|cb| native.persist_grant(&file_uri, AccessMode::ReadWrite, cb)).unwrap();
    let resolved = await_async(|cb| native.resolve_grant(&native_token, cb)).unwrap();
    assert_eq!(
        std::fs::canonicalize(&file_path).unwrap(),
        std::path::PathBuf::from(&resolved)
    );
    await_async(|cb| native.release_grant(&native_token, cb)).unwrap();
    await_async(|cb| native.delete_file(&path_str, cb)).unwrap();
    assert_eq!(
        await_async(|cb| native.check_grant(&path_str, AccessMode::Read, cb)).unwrap(),
        GrantState::Denied
    );
}

#[test]
fn filesystem_v2_review_regressions_uri_dirs_grants_and_overrides() {
    // Finding 12: MemoryFilesystem::set_grant_state overrides persisted grants cleanly.
    let mem = MemoryFilesystem::new();
    let tok = await_async(|cb| mem.persist_grant("/mem/a", AccessMode::ReadWrite, cb)).unwrap();
    assert_eq!(
        await_async(|cb| mem.check_grant("/mem/a", AccessMode::ReadWrite, cb)).unwrap(),
        GrantState::Granted
    );
    mem.set_grant_state("/mem/a", AccessMode::ReadWrite, GrantState::Denied);
    assert_eq!(
        await_async(|cb| mem.check_grant("/mem/a", AccessMode::ReadWrite, cb)).unwrap(),
        GrantState::Denied
    );
    assert_eq!(
        await_async(|cb| mem.request_grant("/mem/a", AccessMode::ReadWrite, cb)).unwrap(),
        GrantState::Denied
    );
    assert_eq!(
        await_async(|cb| mem.resolve_grant(&tok, cb)).unwrap(),
        "/mem/a"
    );

    // Finding 6: RFC 8089 file:// parsing, authority validation, malformed escapes, raw path with `://`.
    let native = NativeFilesystem::new();
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!("nv_fs_reg_{}_{}", std::process::id(), nonce));
    std::fs::create_dir_all(&root).unwrap();
    let file_path = root.join("hello world.txt");
    let file_str = file_path.to_string_lossy().into_owned();
    await_async(|cb| native.write_file(&file_str, b"rfc8089", cb)).unwrap();

    // Case-insensitive scheme + localhost authority + percent encoding.
    let localhost_uri = file_uri_with_authority("FILE", "LOCALHOST", &file_path);
    assert_eq!(
        await_async(|cb| native.read_file(&localhost_uri, cb)).unwrap(),
        b"rfc8089"
    );
    // Reject non-local authority and localhost-prefix boundary attacks on POSIX.
    #[cfg(not(windows))]
    {
        assert_eq!(
            await_async(|cb| native.read_file("file://evil.com/etc/passwd", cb)),
            Err(NvModStatus::InvalidArg)
        );
        assert_eq!(
            await_async(|cb| native.read_file("file://localhostfoo/etc/passwd", cb)),
            Err(NvModStatus::InvalidArg)
        );
    }
    // Reject NUL, malformed %ZZ, truncated %2, invalid UTF-8 %FF, and unsupported schemes.
    for bad in [
        "file:///tmp/a%00b",
        "file:///tmp/a\0b",
        "file:///tmp/a%ZZb",
        "file:///tmp/a%2",
        "file:///tmp/a%FFb",
        "file://localhost",
    ] {
        assert_eq!(
            await_async(|cb| native.read_file(bad, cb)),
            Err(NvModStatus::InvalidArg),
            "expected InvalidArg for {bad}"
        );
    }
    // Literal `+` in file:// URIs is preserved (not decoded as space); `%2B` decodes to `+`.
    let plus_path = root.join("a+b.txt");
    let plus_str = plus_path.to_string_lossy().into_owned();
    let plus_uri = file_uri(&plus_path);
    await_async(|cb| native.write_file(&plus_str, b"plus", cb)).unwrap();
    assert_eq!(
        await_async(|cb| native.read_file(&plus_uri, cb)).unwrap(),
        b"plus"
    );
    assert_eq!(
        await_async(|cb| native.read_file(&plus_uri.replace('+', "%2B"), cb)).unwrap(),
        b"plus"
    );
    assert_eq!(
        await_async(|cb| native.read_file("https://example.com/file.txt", cb)),
        Err(NvModStatus::Unsupported)
    );
    // Raw path containing `://` must not be misclassified as an unsupported URI scheme.
    let weird_path = root.join("raw://missing.txt");
    assert_eq!(
        await_async(|cb| native.read_file(&weird_path.to_string_lossy(), cb)),
        Err(NvModStatus::NotFound)
    );

    // Finding 3: delete_file rejects directories with IoError and leaves them intact.
    let dir_str = root.to_string_lossy().into_owned();
    assert_eq!(
        await_async(|cb| native.delete_file(&dir_str, cb)),
        Err(NvModStatus::IoError)
    );
    assert!(root.exists());

    // Finding 7: Directory ReadWrite grant check uses POSIX access() on Unix.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let ro_dir = root.join("ro_dir");
        std::fs::create_dir(&ro_dir).unwrap();
        std::fs::set_permissions(&ro_dir, std::fs::Permissions::from_mode(0o555)).unwrap();
        let ro_str = ro_dir.to_string_lossy().into_owned();
        assert_eq!(
            await_async(|cb| native.check_grant(&ro_str, AccessMode::Read, cb)).unwrap(),
            GrantState::Granted
        );
        // Note: skip ReadWrite-denied assertion only if running as root (uid 0 bypasses DAC).
        // SAFETY: `geteuid` is a thread-safe POSIX query with no preconditions.
        if unsafe { libc::geteuid() } != 0 {
            assert_eq!(
                await_async(|cb| native.check_grant(&ro_str, AccessMode::ReadWrite, cb)).unwrap(),
                GrantState::Denied
            );
        }
        std::fs::set_permissions(&ro_dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    // Finding 9: NativeFilesystem dispatches I/O off the calling thread.
    let caller_tid = std::thread::current().id();
    let (tx, rx) = std::sync::mpsc::channel();
    let _ = native.read_file(
        &file_str,
        Box::new(move |res| {
            let _ = tx.send((std::thread::current().id(), res));
        }),
    );
    let (worker_tid, res) = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
    assert_ne!(worker_tid, caller_tid, "NativeFilesystem I/O must run off calling thread");
    assert_eq!(res.unwrap(), b"rfc8089");

    std::fs::remove_dir_all(&root).unwrap();
}
