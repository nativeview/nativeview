use std::sync::Arc;

use nve_abi::SurfaceToken;
use nve_filesystem::generated::FilesystemBackend as GeneratedFilesystemBackend;
use nve_filesystem::{
    box_filesystem_backend_host_ops, dispatch_host_service, DirectFilesystemClient, FileFilter,
    FilePickerOptions, FilesystemBackend, FilesystemClient, MemoryFilesystem, NativeFilesystem,
    SaveFileOptions, StandardPathKind, METHOD_PICK_FILES, METHOD_SAVE_FILE, METHOD_STANDARD_PATH,
};
use nve_host_services::{
    FfiHostServices, HostCallbackBridge, HostServiceRegistry, MemoryHostServices, ServiceError,
    ServiceSlotsBuilder,
};

#[test]
fn filesystem_memory_native_direct_c_abi_and_truncation_fuzz() {
    let fs_mem = Arc::new(MemoryFilesystem::new());
    let host = MemoryHostServices::new().with_handler_arc(fs_mem.clone());
    let client = FilesystemClient::new(&host);

    for (kind, expected) in [
        (StandardPathKind::Data, "/mem/data"),
        (StandardPathKind::Cache, "/mem/cache"),
        (StandardPathKind::Config, "/mem/config"),
        (StandardPathKind::Temp, "/mem/tmp"),
        (StandardPathKind::Documents, "/mem/documents"),
        (StandardPathKind::Downloads, "/mem/downloads"),
    ] {
        assert_eq!(client.standard_path(kind).unwrap(), expected);
    }

    let pick_opts = FilePickerOptions {
        title: Some("Select Assets".into()),
        initial_dir: Some("/mem/documents".into()),
        filters: vec![FileFilter::new("Images", ["png", "webp"])],
        allow_multiple: true,
        pick_directories: false,
    };
    assert_eq!(
        client.pick_files(&pick_opts).unwrap(),
        vec!["/mem/documents/sample.txt".to_string()]
    );
    fs_mem.set_pick_files_result(Err(ServiceError::Cancelled));
    assert_eq!(client.pick_files(&pick_opts), Err(ServiceError::Cancelled));
    fs_mem.set_pick_files_result(Ok(vec!["/mem/documents/sample.txt".into()]));

    let save_opts = SaveFileOptions {
        title: Some("Export Scene".into()),
        default_name: Some("scene.nve".into()),
        initial_dir: None,
        filters: vec![FileFilter::new("NVE Binary", ["nve"])],
    };
    assert_eq!(
        client.save_file(&save_opts).unwrap().as_deref(),
        Some("/mem/documents/output.bin")
    );

    // Wire roundtrip across HostCallbackBridge + FfiHostServices.
    let bridge = HostCallbackBridge::new(host);
    let ffi = FfiHostServices::with_callbacks(bridge.callbacks());
    let ffi_client = FilesystemClient::new(&ffi);
    assert_eq!(
        ffi_client.standard_path(StandardPathKind::Cache).unwrap(),
        "/mem/cache"
    );
    assert_eq!(
        ffi_client.pick_files(&pick_opts).unwrap(),
        vec!["/mem/documents/sample.txt".to_string()]
    );
    assert_eq!(
        ffi_client.save_file(&save_opts).unwrap().as_deref(),
        Some("/mem/documents/output.bin")
    );

    // ServiceSlots + Direct C-ABI host ops.
    let slots = ServiceSlotsBuilder::new()
        .set::<dyn FilesystemBackend>(fs_mem.clone())
        .build();
    let handle = slots.get::<dyn FilesystemBackend>().expect("fs slot");
    assert_eq!(
        handle.standard_path(StandardPathKind::Temp).unwrap(),
        "/mem/tmp"
    );
    let owned_ops = box_filesystem_backend_host_ops(fs_mem.clone());
    let direct = DirectFilesystemClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");
    assert_eq!(
        direct.standard_path(StandardPathKind::Config).unwrap(),
        "/mem/config"
    );
    assert_eq!(
        direct.pick_files(pick_opts.clone()).unwrap(),
        vec!["/mem/documents/sample.txt".to_string()]
    );
    assert_eq!(
        direct.save_file(save_opts.clone()).unwrap().as_deref(),
        Some("/mem/documents/output.bin")
    );

    // Safe non-modal native standard paths.
    let native = HostServiceRegistry::new().with_handler(NativeFilesystem::new());
    let native_client = FilesystemClient::new(&native);
    for kind in [
        StandardPathKind::Data,
        StandardPathKind::Cache,
        StandardPathKind::Config,
        StandardPathKind::Temp,
        StandardPathKind::Documents,
        StandardPathKind::Downloads,
    ] {
        assert!(!native_client.standard_path(kind).unwrap().is_empty());
    }

    // Prefix truncation + PRNG fuzz on generated wire codecs and dispatcher.
    let valid_picker =
        nve_abi::codec::with_stack_writer::<512, _>(|w| pick_opts.encode_wire(w), |b| b.to_vec())
            .unwrap();
    for len in 0..valid_picker.len() {
        let mut r = nve_abi::codec::ByteReader::new(&valid_picker[..len]);
        assert!(FilePickerOptions::decode_wire(&mut r).is_err());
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
        for method in [
            METHOD_STANDARD_PATH,
            METHOD_PICK_FILES,
            METHOD_SAVE_FILE,
            99,
        ] {
            let _ = dispatch_host_service(fs_mem.as_ref(), method, &buf);
        }
    }
}
